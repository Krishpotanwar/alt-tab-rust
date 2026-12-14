use crate::types::SpaceId;
use crate::window_state::{ApplicationState, WindowState};

/// Detects phantom windows (alpha == 0 reminders or ordered-out Electron hidden windows).
pub enum PhantomWindowDetector {}

impl PhantomWindowDetector {
    pub fn sync_verdict(
        s: &WindowState,
        app: &ApplicationState,
        is_ordered_in: bool,
        alpha: f32,
    ) -> bool {
        if s.is_tabbed {
            return false;
        }
        if alpha == 0.0 {
            return true;
        }
        if is_ordered_in {
            return false;
        }
        s.is_phantom || (s.space_ids.is_empty() && !s.is_minimized && !app.is_hidden)
    }

    pub fn cgs_verdict(
        s: &WindowState,
        app: &ApplicationState,
        in_visible_list: bool,
        in_all_list: bool,
        is_ordered_in: bool,
        alpha: f32,
        visible_space_ids: &[SpaceId],
    ) -> bool {
        if s.is_tabbed || s.is_minimized || app.is_hidden {
            return false;
        }
        if !in_all_list {
            return true;
        }
        if alpha == 0.0 {
            return true;
        }
        if is_ordered_in || in_visible_list {
            return false;
        }
        if !s.space_ids.is_empty()
            && !s
                .space_ids
                .iter()
                .any(|sid| visible_space_ids.contains(sid))
        {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_zero_is_phantom_even_when_ordered_in() {
        let s = WindowState::test_default("wid-1");
        let app = ApplicationState::test_default(1);
        assert!(PhantomWindowDetector::sync_verdict(&s, &app, true, 0.0));
        assert!(PhantomWindowDetector::cgs_verdict(
            &s, &app, true, true, true, 0.0, &[1]
        ));
    }

    #[test]
    fn sync_verdict_never_clears_existing_phantom_latch_but_tabbed_clears() {
        let mut s = WindowState::test_default("wid-2");
        s.is_phantom = true;
        s.space_ids = vec![1];
        let app = ApplicationState::test_default(1);
        assert!(PhantomWindowDetector::sync_verdict(&s, &app, false, 1.0));
        s.is_tabbed = true;
        assert!(!PhantomWindowDetector::sync_verdict(&s, &app, false, 1.0));
    }
}
