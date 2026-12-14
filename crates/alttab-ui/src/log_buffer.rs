//! In-memory tracing subscriber ring buffer powering the Debug Logs window.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

const MAX_LOG_LINES: usize = 2000;

pub struct LogBuffer {
    lines: Mutex<VecDeque<String>>,
}

impl LogBuffer {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<LogBuffer> = OnceLock::new();
        INST.get_or_init(|| Self {
            lines: Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)),
        })
    }

    pub fn install_global_subscriber() {
        let _ = tracing::subscriber::set_global_default(RingLogSubscriber {
            next_id: AtomicU64::new(1),
        });
    }

    pub fn push(&self, line: String) {
        let mut g = self.lines.lock().expect("log buffer lock");
        if g.len() >= MAX_LOG_LINES {
            g.pop_front();
        }
        g.push_back(line);
    }

    pub fn clear(&self) {
        self.lines.lock().expect("log buffer lock").clear();
    }

    pub fn snapshot_text(&self) -> String {
        let g = self.lines.lock().expect("log buffer lock");
        let mut out = String::new();
        for l in g.iter() {
            out.push_str(l);
            out.push('\n');
        }
        out
    }
}

struct RingLogSubscriber {
    next_id: AtomicU64,
}

impl Subscriber for RingLogSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= Level::DEBUG
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut msg = MessageVisitor::default();
        event.record(&mut msg);
        let meta = event.metadata();
        let line = format!("[{}] {}: {}", meta.level(), meta.target(), msg.text);
        if *meta.level() <= Level::WARN {
            eprintln!("{line}");
        }
        LogBuffer::shared().push(line);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[derive(Default)]
struct MessageVisitor {
    text: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        if field.name() == "message" {
            self.text.push_str(&format!("{value:?}"));
        } else {
            self.text.push_str(&format!("{}={value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        if field.name() == "message" {
            self.text.push_str(value);
        } else {
            self.text.push_str(&format!("{}={value}", field.name()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_evicts_oldest_lines_when_full_and_clears() {
        let buf = LogBuffer {
            lines: Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)),
        };
        for i in 0..(MAX_LOG_LINES + 15) {
            buf.push(format!("line-{i}"));
        }
        let text = buf.snapshot_text();
        assert!(!text.contains("line-0\n"));
        assert!(!text.contains("line-14\n"));
        assert!(text.contains("line-15\n"));
        assert!(text.contains(&format!("line-{}\n", MAX_LOG_LINES + 14)));
        assert_eq!(text.lines().count(), MAX_LOG_LINES);

        buf.clear();
        assert!(buf.snapshot_text().is_empty());
    }
}
