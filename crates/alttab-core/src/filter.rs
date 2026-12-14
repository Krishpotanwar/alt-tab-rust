use crate::preferences::{ExceptionEntry, ExceptionMatcher};
use crate::types::{Pid, Point, Rect, SpaceId};
use crate::window_state::{ApplicationState, WindowState};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnScreenWindow {
    pub pid: Pid,
    pub layer: i64,
    pub alpha: f64,
    pub bounds: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct WindowFilterFlags<'a> {
    pub only_frontmost_app: bool,
    pub exclude_frontmost_app: bool,
    pub only_under_cursor: bool,
    pub only_app_under_cursor: bool,
    pub hide_hidden: bool,
    pub hide_windowless: bool,
    pub hide_fullscreen: bool,
    pub hide_minimized: bool,
    pub only_visible_spaces: bool,
    pub only_non_visible_spaces: bool,
    pub only_preferred_screen: bool,
    pub separate_tabs: bool,
    pub frontmost_pid: Option<Pid>,
    pub pid_under_cursor: Option<Pid>,
    pub visible_space_ids: &'a [SpaceId],
    pub exceptions: &'a [ExceptionEntry],
}

pub enum WindowFilterResolver {}

impl WindowFilterResolver {
    pub fn should_show<F1, F2>(
        s: &WindowState,
        app: &ApplicationState,
        f: &WindowFilterFlags<'_>,
        mut is_on_preferred_screen: F1,
        mut is_under_cursor: F2,
    ) -> bool
    where
        F1: FnMut() -> bool,
        F2: FnMut() -> bool,
    {
        let active_override = (f.only_frontmost_app && f.frontmost_pid == Some(app.pid))
            || (f.only_app_under_cursor && f.pid_under_cursor == Some(app.pid));
        !s.is_phantom
            && !ExceptionMatcher::hides_window(s, app, f.exceptions, active_override)
            && !(f.only_frontmost_app && f.frontmost_pid != Some(app.pid))
            && !(f.only_app_under_cursor && f.pid_under_cursor != Some(app.pid))
            && !(f.exclude_frontmost_app && f.frontmost_pid == Some(app.pid))
            && !(f.hide_hidden && app.is_hidden)
            && ((!f.hide_windowless && !f.only_under_cursor && s.is_windowless_app)
                || (!s.is_windowless_app
                    && !(f.hide_fullscreen && s.is_fullscreen)
                    && !(f.hide_minimized && s.is_minimized)
                    && !(f.only_visible_spaces
                        && !Self::is_spaceless_hold(s)
                        && !Self::in_any_visible_space(s, f.visible_space_ids))
                    && !(f.only_non_visible_spaces
                        && (Self::is_spaceless_hold(s)
                            || Self::in_any_visible_space(s, f.visible_space_ids)))
                    && !(f.only_preferred_screen
                        && !Self::is_spaceless_hold(s)
                        && !is_on_preferred_screen())
                    && (f.separate_tabs || !s.is_tabbed)
                    && !(f.only_under_cursor
                        && (!Self::can_be_under_cursor(s, app, f.visible_space_ids)
                            || !is_under_cursor()))))
    }

    pub fn pid_under_cursor(point: Point, front_to_back: &[OnScreenWindow]) -> Option<Pid> {
        front_to_back
            .iter()
            .find(|w| w.layer == 0 && w.alpha > 0.0 && w.bounds.contains(point))
            .map(|w| w.pid)
    }

    fn can_be_under_cursor(
        s: &WindowState,
        app: &ApplicationState,
        visible_space_ids: &[SpaceId],
    ) -> bool {
        !s.is_phantom
            && !s.is_windowless_app
            && !s.is_minimized
            && !app.is_hidden
            && (Self::is_spaceless_hold(s)
                || Self::in_any_visible_space(s, visible_space_ids))
    }

    fn is_spaceless_hold(s: &WindowState) -> bool {
        s.is_held_visible_for_tab && s.space_ids.is_empty()
    }

    fn in_any_visible_space(s: &WindowState, visible_space_ids: &[SpaceId]) -> bool {
        visible_space_ids
            .iter()
            .any(|vis| s.space_ids.contains(vis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaceless_held_tab_shows_on_visible_space_and_preferred_screen() {
        let mut s = WindowState::test_default("wid-1");
        s.space_ids = vec![];
        s.is_held_visible_for_tab = true;
        let app = ApplicationState::test_default(1);
        let flags = WindowFilterFlags {
            only_visible_spaces: true,
            only_preferred_screen: true,
            visible_space_ids: &[1],
            ..Default::default()
        };
        assert!(WindowFilterResolver::should_show(&s, &app, &flags, || false, || false));
        let non_vis = WindowFilterFlags {
            only_non_visible_spaces: true,
            visible_space_ids: &[1],
            ..Default::default()
        };
        assert!(!WindowFilterResolver::should_show(&s, &app, &non_vis, || true, || false));
    }

    #[test]
    fn pid_under_cursor_skips_transparent_and_non_normal_layers() {
        let windows = [
            OnScreenWindow {
                pid: 1,
                layer: 25,
                alpha: 1.0,
                bounds: Rect::new(0.0, 0.0, 500.0, 500.0),
            },
            OnScreenWindow {
                pid: 2,
                layer: 0,
                alpha: 0.0,
                bounds: Rect::new(0.0, 0.0, 500.0, 500.0),
            },
            OnScreenWindow {
                pid: 3,
                layer: 0,
                alpha: 1.0,
                bounds: Rect::new(0.0, 0.0, 500.0, 500.0),
            },
        ];
        assert_eq!(
            WindowFilterResolver::pid_under_cursor(Point::new(10.0, 10.0), &windows),
            Some(3)
        );
    }
}
