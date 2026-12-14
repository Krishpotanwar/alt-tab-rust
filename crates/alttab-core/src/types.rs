use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub type WindowId = u32;
pub type SpaceId = u64;
pub type Pid = i32;
pub type TabGroupToken = u64;
pub type Timestamp = f64;

/// 2D point in top-left global Quartz or view-local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// 2D size in logical points or pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const ZERO: Self = Self { width: 0.0, height: 0.0 };

    pub fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// Axis-aligned rectangle with origin and size.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub const ZERO: Self = Self {
        origin: Point::ZERO,
        size: Size::ZERO,
    };

    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: Point::new(x, y),
            size: Size::new(width, height),
        }
    }

    pub fn max_x(&self) -> f64 {
        self.origin.x + self.size.width
    }

    pub fn max_y(&self) -> f64 {
        self.origin.y + self.size.height
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.origin.x
            && p.x < self.max_x()
            && p.y >= self.origin.y
            && p.y < self.max_y()
    }

    pub fn intersects(&self, other: &Self) -> bool {
        if self.size.width <= 0.0
            || self.size.height <= 0.0
            || other.size.width <= 0.0
            || other.size.height <= 0.0
        {
            return false;
        }
        self.origin.x < other.max_x()
            && other.origin.x < self.max_x()
            && self.origin.y < other.max_y()
            && other.origin.y < self.max_y()
    }

    pub fn inset_by(&self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.origin.x + dx,
            self.origin.y + dy,
            (self.size.width - 2.0 * dx).max(0.0),
            (self.size.height - 2.0 * dy).max(0.0),
        )
    }
}

/// Navigation direction across the switcher grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
    Leading,
    Trailing,
}

impl Direction {
    pub fn step(self) -> isize {
        match self {
            Self::Left | Self::Up | Self::Trailing => -1,
            Self::Right | Self::Down | Self::Leading => 1,
        }
    }
}

/// Process PID plus monotonic launch generation assigned by AltTab so recycled PIDs never collide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessGeneration {
    pub pid: Pid,
    pub generation: u64,
}

/// WindowServer window number paired with its owning process generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowIdentity {
    pub process: ProcessGeneration,
    pub wid: WindowId,
}

/// Arrival-order sequence number allocated when evidence enters the main-thread model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct IngressSequence(pub u64);

/// Monotonic timestamp (nanoseconds) for observer health retry cooldowns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct MonotonicTimestamp(pub u64);

/// Issue-order fence for asynchronous snapshot queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryIssueOrder {
    latest: u64,
}

impl QueryIssueOrder {
    pub fn issue(&mut self) -> u64 {
        self.latest = self.latest.wrapping_add(1);
        self.latest
    }

    pub fn accepts(&self, sequence: u64) -> bool {
        sequence == self.latest
    }
}

/// Signal provider identifier for diagnostics and telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackingProvider {
    WindowServer,
    Workspace,
    Accessibility,
    AnnotatedSession,
}

/// What entitles an attention write to move the MRU window order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttentionWriteSource {
    AttentionReducer,
    StructuralRepair,
}

/// Bounded queue lane selected for outgoing AX queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxPool {
    FirstTry,
    Scan,
    Retry,
}

/// Why an AX call returned no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxError {
    AppUnresponsive,
    NoAnswer,
}

/// Pure pool-selection rule for outgoing AX queries.
pub fn ax_query_pool(unresponsive: bool, scan: bool) -> AxPool {
    if unresponsive {
        AxPool::Retry
    } else if scan {
        AxPool::Scan
    } else {
        AxPool::FirstTry
    }
}

/// Native macOS symbolic hotkeys consumed by the Dock that AltTab toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum SymbolicHotKey {
    CommandTab = 1,
    CommandShiftTab = 2,
}

impl SymbolicHotKey {
    pub const ALL: [Self; 2] = [Self::CommandTab, Self::CommandShiftTab];
}

/// Carbon modifier mask bits (matching `Carbon.HIToolbox.Events`).
pub mod carbon_mods {
    pub const CMD_KEY: u32 = 1 << 8;
    pub const SHIFT_KEY: u32 = 1 << 9;
    pub const ALPHA_LOCK: u32 = 1 << 10;
    pub const OPTION_KEY: u32 = 1 << 11;
    pub const CONTROL_KEY: u32 = 1 << 12;

    pub fn clean(flags: u32) -> u32 {
        flags & (CMD_KEY | SHIFT_KEY | OPTION_KEY | CONTROL_KEY)
    }
}

/// Virtual keycodes (matching `Carbon.HIToolbox.Events`).
pub mod key_codes {
    pub const RETURN: u32 = 0x24;
    pub const TAB: u32 = 0x30;
    pub const SPACE: u32 = 0x31;
    pub const GRAVE: u32 = 0x32;
    pub const ESCAPE: u32 = 0x35;
    pub const LEFT_ARROW: u32 = 0x7B;
    pub const RIGHT_ARROW: u32 = 0x7C;
    pub const DOWN_ARROW: u32 = 0x7D;
    pub const UP_ARROW: u32 = 0x7E;
    pub const NONE: u32 = u32::MAX;
}

/// Helper to compare sets cleanly in deterministic logic.
pub fn set_eq<T: Eq + std::hash::Hash>(a: &[T], b: &[T]) -> bool {
    let sa: HashSet<&T> = a.iter().collect();
    let sb: HashSet<&T> = b.iter().collect();
    sa == sb
}
