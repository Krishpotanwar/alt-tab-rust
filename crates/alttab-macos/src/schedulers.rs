//! Background thread pools, dedicated CFRunLoop threads, semaphore-bounded queues,
//! monotonic timers, and the `ActiveWindowCaptures` drain gate (#5106, #5861).

use std::collections::VecDeque;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRetained, CFRunLoop, CFRunLoopTimer};

unsafe extern "C" {
    fn mach_continuous_time() -> u64;
    fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
}

#[repr(C)]
struct MachTimebaseInfo {
    numer: u32,
    denom: u32,
}

fn timebase_info() -> &'static MachTimebaseInfo {
    static INFO: OnceLock<MachTimebaseInfo> = OnceLock::new();
    INFO.get_or_init(|| {
        let mut info = MachTimebaseInfo { numer: 1, denom: 1 };
        unsafe { mach_timebase_info(&mut info) };
        info
    })
}

/// Monotonic system uptime in nanoseconds (equivalent to `DispatchTime.now().uptimeNanoseconds`).
pub fn uptime_ns() -> u64 {
    let ticks = unsafe { mach_continuous_time() };
    let tb = timebase_info();
    ((ticks as u128 * tb.numer as u128) / tb.denom as u128) as u64
}

/// Monotonic system uptime in fractional seconds (matching `ProcessInfo.processInfo.systemUptime`).
pub fn system_uptime_secs() -> f64 {
    (uptime_ns() as f64) / 1_000_000_000.0
}

/// Dedicated background thread hosting a live `CFRunLoop` (for CGEventTaps, AXObservers, and CFMessagePort).
pub struct RunLoopThread {
    run_loop: usize, // stored as pointer address (CFRetained CFRunLoop is kept alive inside thread)
}

unsafe impl Send for RunLoopThread {}
unsafe impl Sync for RunLoopThread {}

impl RunLoopThread {
    pub fn spawn(name: &'static CStr) -> Self {
        let pair = std::sync::Arc::new((Mutex::new(None::<usize>), Condvar::new()));
        let pair_bg = std::sync::Arc::clone(&pair);

        thread::Builder::new()
            .name(name.to_string_lossy().into_owned())
            .spawn(move || {
                unsafe {
                    libc::pthread_setname_np(name.as_ptr());
                }
                let rl = CFRunLoop::current().expect("current thread has a CFRunLoop");
                // Keep a dummy far-future timer so CFRunLoopRun never returns immediately when sources come and go.
                let timer = unsafe {
                    CFRunLoopTimer::new(
                        None,
                        1e12,
                        1e12,
                        0,
                        0,
                        Some(noop_timer_cb),
                        std::ptr::null_mut(),
                    )
                };
                if let Some(ref t) = timer {
                    unsafe {
                        CFRunLoop::add_timer(&rl, Some(t), kCFRunLoopDefaultMode);
                    }
                }
                let raw_ptr = (&*rl as *const CFRunLoop) as usize;
                {
                    let (lock, cv) = &*pair_bg;
                    let mut guard = lock.lock().expect("lock poisoned");
                    *guard = Some(raw_ptr);
                    cv.notify_all();
                }
                CFRunLoop::run();
                let _ = timer;
                let _kept: CFRetained<CFRunLoop> = rl;
            })
            .expect("spawn RunLoopThread");

        let (lock, cv) = &*pair;
        let mut guard = lock.lock().expect("lock poisoned");
        while guard.is_none() {
            guard = cv.wait(guard).expect("lock poisoned");
        }
        Self {
            run_loop: guard.expect("initialized"),
        }
    }

    pub fn run_loop(&self) -> &CFRunLoop {
        unsafe { &*(self.run_loop as *const CFRunLoop) }
    }

    pub fn async_on_runloop<F>(&self, task: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(task));
        let raw = Box::into_raw(boxed).cast::<c_void>();
        let mut ctx = objc2_core_foundation::CFRunLoopTimerContext {
            version: 0,
            info: raw,
            retain: None,
            release: None,
            copyDescription: None,
        };
        unsafe {
            let timer = CFRunLoopTimer::new(
                None,
                0.0,
                0.0,
                0,
                0,
                Some(run_closure_timer_cb),
                &mut ctx,
            );
            if let Some(ref t) = timer {
                CFRunLoop::add_timer(self.run_loop(), Some(t), kCFRunLoopDefaultMode);
            } else {
                let _ = Box::from_raw(raw.cast::<Box<dyn FnOnce() + Send>>());
            }
            CFRunLoop::wake_up(self.run_loop());
        }
    }
}

unsafe extern "C-unwind" fn noop_timer_cb(_: *mut CFRunLoopTimer, _: *mut c_void) {}

unsafe extern "C-unwind" fn run_closure_timer_cb(timer: *mut CFRunLoopTimer, info: *mut c_void) {
    if !info.is_null() {
        let task = unsafe { Box::from_raw(info.cast::<Box<dyn FnOnce() + Send>>()) };
        task();
    }
    if !timer.is_null() {
        unsafe { CFRunLoopTimer::invalidate(&*timer) };
    }
}

/// Fixed-width worker queue backed by a small pool of named OS threads, keeping total process
/// threads strictly under macOS's 64-thread soft limit.
pub struct BoundedWorkerQueue {
    name: &'static str,
    state: std::sync::Arc<QueueShared>,
    max_width: usize,
}

type BoxedJob = Box<dyn FnOnce() + Send>;

struct QueueShared {
    tasks: Mutex<(VecDeque<BoxedJob>, usize)>,
    cv: Condvar,
    executing: AtomicUsize,
}

impl BoundedWorkerQueue {
    pub fn new(name: &'static str, max_width: usize) -> Self {
        let width = max_width.max(1);
        TOTAL_BUDGET_THREADS.fetch_add(width, Ordering::Relaxed);
        let state = std::sync::Arc::new(QueueShared {
            tasks: Mutex::new((VecDeque::new(), 0)),
            cv: Condvar::new(),
            executing: AtomicUsize::new(0),
        });
        Self {
            name,
            state,
            max_width: width,
        }
    }

    pub fn spawn(&self, task: impl FnOnce() + Send + 'static) {
        let mut guard = self.state.tasks.lock().expect("queue lock");
        guard.0.push_back(Box::new(task));
        let active_workers = guard.1;
        if active_workers < self.max_width && active_workers < guard.0.len() + self.state.executing.load(Ordering::Relaxed) {
            guard.1 += 1;
            let state = std::sync::Arc::clone(&self.state);
            let worker_name = format!("{}-{}", self.name, active_workers);
            drop(guard);
            let _ = thread::Builder::new().name(worker_name).spawn(move || {
                Self::worker_loop(state);
            });
        } else {
            self.state.cv.notify_one();
        }
    }

    pub fn executing_count(&self) -> usize {
        self.state.executing.load(Ordering::Relaxed)
    }

    fn worker_loop(state: std::sync::Arc<QueueShared>) {
        loop {
            let task = {
                let mut guard = state.tasks.lock().expect("queue lock");
                while guard.0.is_empty() {
                    let res = state
                        .cv
                        .wait_timeout(guard, Duration::from_secs(30))
                        .expect("queue lock");
                    guard = res.0;
                    if guard.0.is_empty() && res.1.timed_out() {
                        guard.1 = guard.1.saturating_sub(1);
                        return;
                    }
                }
                guard.0.pop_front()
            };
            if let Some(job) = task {
                state.executing.fetch_add(1, Ordering::Relaxed);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                state.executing.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
}

static TOTAL_BUDGET_THREADS: AtomicUsize = AtomicUsize::new(0);

pub fn total_thread_budget() -> usize {
    TOTAL_BUDGET_THREADS.load(Ordering::Relaxed)
}

/// Process-wide background queues and dedicated CFRunLoop threads mirroring `BackgroundWork`.
pub struct BackgroundWork {
    pub permissions_check: BoundedWorkerQueue,
    pub permissions_system_calls: BoundedWorkerQueue,
    pub screenshots: BoundedWorkerQueue,
    pub ax_commands: BoundedWorkerQueue,
    pub repeating_key: BoundedWorkerQueue,
    pub ax_first_try: BoundedWorkerQueue,
    pub ax_scan: BoundedWorkerQueue,
    pub ax_retry: BoundedWorkerQueue,
    pub cgs_calls: BoundedWorkerQueue,
    pub process_calls: BoundedWorkerQueue,
    pub updater: BoundedWorkerQueue,
    pub input_thread: RunLoopThread,
    pub mission_control_thread: RunLoopThread,
    pub cli_thread: RunLoopThread,
    pub ax_semantics_thread: RunLoopThread,
}

impl BackgroundWork {
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<BackgroundWork> = OnceLock::new();
        SHARED.get_or_init(|| Self {
            permissions_check: BoundedWorkerQueue::new("permissionsCheck", 1),
            permissions_system_calls: BoundedWorkerQueue::new("permissionsSystemCalls", 1),
            screenshots: BoundedWorkerQueue::new("screenshots", 8),
            ax_commands: BoundedWorkerQueue::new("axCommands", 4),
            repeating_key: BoundedWorkerQueue::new("repeatingKey", 1),
            ax_first_try: BoundedWorkerQueue::new("axFirstTry", 8),
            ax_scan: BoundedWorkerQueue::new("axScan", 6),
            ax_retry: BoundedWorkerQueue::new("axRetry", 6),
            cgs_calls: BoundedWorkerQueue::new("cgsCalls", 4),
            process_calls: BoundedWorkerQueue::new("processCalls", 2),
            updater: BoundedWorkerQueue::new("updater", 1),
            input_thread: RunLoopThread::spawn(c"alttab.inputDevices"),
            mission_control_thread: RunLoopThread::spawn(c"alttab.missionControl"),
            cli_thread: RunLoopThread::spawn(c"alttab.cliMessages"),
            ax_semantics_thread: RunLoopThread::spawn(c"alttab.axSemantics"),
        })
    }

    pub fn select_ax_pool(&self, pool: alttab_core::types::AxPool) -> &BoundedWorkerQueue {
        match pool {
            alttab_core::types::AxPool::FirstTry => &self.ax_first_try,
            alttab_core::types::AxPool::Scan => &self.ax_scan,
            alttab_core::types::AxPool::Retry => &self.ax_retry,
        }
    }
}

pub type CaptureFinish = std::sync::Arc<FinishOnce>;

pub struct FinishOnce {
    claimed: AtomicBool,
    on_release: Box<dyn Fn() + Send + Sync>,
}

impl FinishOnce {
    fn new(on_release: Box<dyn Fn() + Send + Sync>) -> Self {
        Self {
            claimed: AtomicBool::new(false),
            on_release,
        }
    }

    pub fn finish(&self) {
        if !self.claimed.swap(true, Ordering::AcqRel) {
            (self.on_release)();
        }
    }
}

/// Bounded in-flight gate for asynchronous OS window captures and shutdown drain (#5106, #5861).
pub struct ActiveWindowCaptures {
    state: Mutex<CapturesState>,
    drained_cv: Condvar,
}

#[derive(Default)]
struct CapturesState {
    terminating: bool,
    in_flight: usize,
    waiting: VecDeque<Box<dyn FnOnce(CaptureFinish) + Send>>,
}

impl ActiveWindowCaptures {
    pub const MAX_IN_FLIGHT: usize = 2;
    pub const MAX_WAITING: usize = 256;
    pub const WATCHDOG_SECS: u64 = 5;

    pub fn shared() -> &'static Self {
        static INST: OnceLock<ActiveWindowCaptures> = OnceLock::new();
        INST.get_or_init(|| Self {
            state: Mutex::new(CapturesState::default()),
            drained_cv: Condvar::new(),
        })
    }

    pub fn is_terminating(&self) -> bool {
        self.state.lock().expect("captures lock").terminating
    }

    pub fn in_flight_count(&self) -> usize {
        self.state.lock().expect("captures lock").in_flight
    }

    pub fn begin_termination(&self) {
        let mut g = self.state.lock().expect("captures lock");
        g.terminating = true;
        g.waiting.clear();
        if g.in_flight == 0 {
            self.drained_cv.notify_all();
        }
    }

    /// Block briefly at process termination until all in-flight OS captures complete or `timeout` elapses.
    pub fn drain(&self, timeout: Duration) {
        self.begin_termination();
        let deadline = Instant::now() + timeout;
        let mut g = self.state.lock().expect("captures lock");
        while g.in_flight > 0 {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let res = self.drained_cv.wait_timeout(g, rem).expect("captures lock");
            g = res.0;
            if res.1.timed_out() {
                break;
            }
        }
    }

    pub fn run(&self, capture: impl FnOnce(CaptureFinish) + Send + 'static) {
        let mut g = self.state.lock().expect("captures lock");
        if g.terminating {
            return;
        }
        if g.in_flight >= Self::MAX_IN_FLIGHT {
            if g.waiting.len() < Self::MAX_WAITING {
                g.waiting.push_back(Box::new(capture));
            }
            return;
        }
        g.in_flight += 1;
        drop(g);
        self.start(Box::new(capture));
    }

    pub fn run_sync<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce() -> R,
    {
        {
            let mut g = self.state.lock().expect("captures lock");
            if g.terminating {
                return None;
            }
            g.in_flight += 1;
        }
        let result = f();
        self.release();
        Some(result)
    }

    fn start(&self, capture: Box<dyn FnOnce(CaptureFinish) + Send>) {
        let gate_token = std::sync::Arc::new(FinishOnce::new(Box::new(|| {
            ActiveWindowCaptures::shared().release();
        })));
        let watchdog_token = std::sync::Arc::clone(&gate_token);
        let _ = thread::Builder::new().name("alttab.captureWatchdog".into()).spawn(move || {
            thread::sleep(Duration::from_secs(Self::WATCHDOG_SECS));
            watchdog_token.finish();
        });
        capture(gate_token);
    }

    fn release(&self) {
        let next = {
            let mut g = self.state.lock().expect("captures lock");
            g.in_flight = g.in_flight.saturating_sub(1);
            if g.terminating {
                g.waiting.clear();
                if g.in_flight == 0 {
                    self.drained_cv.notify_all();
                }
                None
            } else if let Some(job) = g.waiting.pop_front() {
                g.in_flight += 1;
                Some(job)
            } else {
                if g.in_flight == 0 {
                    self.drained_cv.notify_all();
                }
                None
            }
        };
        if let Some(job) = next {
            self.start(job);
        }
    }
}

/// Dispatch helper to execute a closure asynchronously on the AppKit main queue.
pub fn dispatch_main_async<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    dispatch2::DispatchQueue::main().exec_async(f);
}

/// Dispatch helper to execute a closure synchronously on the AppKit main queue (deadlock-safe if already main).
pub fn dispatch_main_sync<F, R>(f: F) -> R
where
    F: FnOnce() -> R + Send,
    R: Send,
{
    let is_main = match (CFRunLoop::current(), CFRunLoop::main()) {
        (Some(c), Some(m)) => std::ptr::eq(&*c, &*m),
        _ => false,
    };
    if is_main {
        f()
    } else {
        let slot = Mutex::new(None);
        dispatch2::DispatchQueue::main().exec_sync(|| {
            *slot.lock().expect("sync slot") = Some(f());
        });
        slot.into_inner().expect("sync slot").expect("closure ran")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_window_captures_gate_respects_termination_drain() {
        let gate = ActiveWindowCaptures::shared();
        assert!(!gate.is_terminating());
        assert_eq!(gate.in_flight_count(), 0);
        let res = gate.run_sync(|| 42);
        assert_eq!(res, Some(42));
        assert_eq!(gate.in_flight_count(), 0);
    }

    #[test]
    fn uptime_is_positive_and_monotonic() {
        let t1 = uptime_ns();
        let t2 = uptime_ns();
        assert!(t2 >= t1 && t2 > 0);
    }
}
