use crate::types::{Pid, Rect, Size, SpaceId, Timestamp, WindowId};
use std::collections::{HashMap, HashSet};

/// WindowServer connection-notification IDs confirmed live on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum WsNotification {
    WindowCreated = 811,
    WindowDestroyed = 804,
    WindowMoved = 806,
    WindowResized = 807,
    WindowOrderedIn = 815,
    WindowOrderedOut = 816,
    WindowFocused = 808,
    WindowAddedToSpace = 1325,
    WindowRemovedFromSpace = 1326,
    SpaceCurrentChanged = 1329,
    ActiveSpaceChanged = 1401,
}

impl WsNotification {
    pub const ALL: [Self; 11] = [
        Self::WindowCreated,
        Self::WindowDestroyed,
        Self::WindowMoved,
        Self::WindowResized,
        Self::WindowOrderedIn,
        Self::WindowOrderedOut,
        Self::WindowFocused,
        Self::WindowAddedToSpace,
        Self::WindowRemovedFromSpace,
        Self::SpaceCurrentChanged,
        Self::ActiveSpaceChanged,
    ];

    pub fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            811 => Some(Self::WindowCreated),
            804 => Some(Self::WindowDestroyed),
            806 => Some(Self::WindowMoved),
            807 => Some(Self::WindowResized),
            815 => Some(Self::WindowOrderedIn),
            816 => Some(Self::WindowOrderedOut),
            808 => Some(Self::WindowFocused),
            1325 => Some(Self::WindowAddedToSpace),
            1326 => Some(Self::WindowRemovedFromSpace),
            1329 => Some(Self::SpaceCurrentChanged),
            1401 => Some(Self::ActiveSpaceChanged),
            _ => None,
        }
    }

    pub fn action(self) -> WsAction {
        match self {
            Self::WindowCreated => WsAction::AcquireAndDiscriminate,
            Self::WindowDestroyed => WsAction::Remove,
            Self::WindowMoved | Self::WindowResized => WsAction::UpdateGeometry,
            Self::WindowFocused => WsAction::NoteFocusEvent,
            Self::WindowOrderedIn | Self::WindowOrderedOut => WsAction::RefreshVisibility,
            Self::WindowAddedToSpace | Self::WindowRemovedFromSpace => {
                WsAction::UpdateSpaceMembership
            }
            Self::SpaceCurrentChanged | Self::ActiveSpaceChanged => WsAction::SpaceTransition,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WsAction {
    AcquireAndDiscriminate,
    Remove,
    UpdateGeometry,
    NoteFocusEvent,
    RefreshVisibility,
    UpdateSpaceMembership,
    SpaceTransition,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WsIngressEvent {
    pub notification: WsNotification,
    pub w0: WindowId,
    pub space: SpaceId,
    pub wid_in_space: WindowId,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsIngressDrain {
    pub events: Vec<WsIngressEvent>,
    pub coalesced_geometry_events: usize,
}

/// Ordered ingress buffer for WindowServer notify-proc callbacks; coalesces consecutive
/// move/resize reports per window inside each segment without reordering across semantic edges.
#[derive(Debug, Default)]
pub struct WsEventIngress {
    events: Vec<WsIngressEvent>,
    geometry_indexes: HashMap<(u64, WindowId), usize>,
    segment: u64,
    coalesced_geometry_events: usize,
}

impl WsEventIngress {
    pub fn append(&mut self, event: WsIngressEvent) {
        if !matches!(
            event.notification,
            WsNotification::WindowMoved | WsNotification::WindowResized
        ) {
            self.events.push(event);
            self.segment = self.segment.wrapping_add(1);
            return;
        }
        let key = (self.segment, event.w0);
        if let Some(&idx) = self.geometry_indexes.get(&key) {
            let resized = self.events[idx].notification == WsNotification::WindowResized
                || event.notification == WsNotification::WindowResized;
            self.events[idx] = WsIngressEvent {
                notification: if resized {
                    WsNotification::WindowResized
                } else {
                    WsNotification::WindowMoved
                },
                w0: event.w0,
                space: event.space,
                wid_in_space: event.wid_in_space,
                at: event.at,
            };
            self.coalesced_geometry_events += 1;
        } else {
            self.geometry_indexes.insert(key, self.events.len());
            self.events.push(event);
        }
    }

    pub fn drain(&mut self) -> WsIngressDrain {
        let out = WsIngressDrain {
            events: std::mem::take(&mut self.events),
            coalesced_geometry_events: self.coalesced_geometry_events,
        };
        self.geometry_indexes.clear();
        self.segment = 0;
        self.coalesced_geometry_events = 0;
        out
    }
}

/// Raw WindowServer snapshot row from `SLSWindowQueryWindows`.
#[derive(Debug, Clone, PartialEq)]
pub struct WsRawWindow {
    pub wid: WindowId,
    pub pid: Pid,
    pub attributes: u64,
    pub level: i32,
    pub space_type_mask: u64,
    pub title: String,
    pub parent_wid: WindowId,
    pub alpha: f32,
    pub bounds: Rect,
    pub tags: u64,
}

impl WsRawWindow {
    pub fn new(wid: WindowId, pid: Pid) -> Self {
        Self {
            wid,
            pid,
            attributes: WsWindowState::VISIBLE_ATTRIBUTE,
            level: 0,
            space_type_mask: 0,
            title: String::new(),
            parent_wid: 0,
            alpha: 1.0,
            bounds: Rect::ZERO,
            tags: 0,
        }
    }
}

/// Pure decoder for SkyLight raw attributes/tags/spaceTypeMask bitfields.
pub enum WsWindowState {}

impl WsWindowState {
    pub const VISIBLE_ATTRIBUTE: u64 = 0x2;
    pub const MINIMIZED_TAG: u64 = 1 << 60;
    pub const HIDDEN_TAG: u64 = 1 << 39;
    pub const FULLSCREEN_SPACE_MASK: u64 = 0x20;
    pub const ALL_SPACES_SPACE_MASK: u64 = 0x4;

    pub fn is_visible(w: &WsRawWindow) -> bool {
        (w.attributes & Self::VISIBLE_ATTRIBUTE) != 0
    }

    pub fn is_minimized(w: &WsRawWindow) -> bool {
        (w.tags & Self::MINIMIZED_TAG) != 0
    }

    pub fn is_app_hidden(w: &WsRawWindow) -> bool {
        (w.tags & Self::HIDDEN_TAG) != 0
    }

    pub fn is_fullscreen(w: &WsRawWindow) -> bool {
        (w.space_type_mask & Self::FULLSCREEN_SPACE_MASK) != 0
    }

    pub fn is_on_all_spaces(w: &WsRawWindow) -> bool {
        (w.space_type_mask & Self::ALL_SPACES_SPACE_MASK) != 0
    }
}

/// Route to obtain an `AXUIElement` for a WindowServer-discovered wid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAcquisitionRoute {
    CurrentSpaceViaApplicationWindows,
    OtherSpaceViaBruteForce,
}

pub fn match_published_elements<E, F>(
    elements: Vec<E>,
    requested: &HashSet<WindowId>,
    mut read_id: F,
) -> HashMap<WindowId, E>
where
    F: FnMut(&E) -> Option<WindowId>,
{
    let mut found = HashMap::new();
    for element in elements {
        if found.len() >= requested.len() {
            break;
        }
        if let Some(id) = read_id(&element)
            && requested.contains(&id)
            && !found.contains_key(&id)
        {
            found.insert(id, element);
        }
    }
    found
}

/// Overlay gesture detection using WindowManager owner/level/bounds (works without Screen Recording).
pub mod mission_control {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    pub struct OverlaySurface {
        pub owner_name: Option<String>,
        pub layer: Option<i64>,
        pub bounds: Option<Rect>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MissionControlGesture {
        None,
        MissionControl,
        AppExpose,
        ShowDesktop,
    }

    pub const WINDOW_MANAGER_PROCESS_NAME: &str = "WindowManager";
    pub const EXPOSE_SHIELD_LEVEL: i64 = 19;
    pub const SHOW_DESKTOP_OVERLAY_LEVEL: i64 = 18;
    pub const SPACES_BAR_LEVEL: i64 = 14;

    pub fn detect_gesture(surfaces: &[OverlaySurface], screen_sizes: &[Size]) -> MissionControlGesture {
        let mut has_shield = false;
        let mut has_spaces_bar = false;
        let mut has_show_desktop = false;
        for surface in surfaces {
            if surface.owner_name.as_deref() != Some(WINDOW_MANAGER_PROCESS_NAME) {
                continue;
            }
            match surface.layer {
                Some(EXPOSE_SHIELD_LEVEL) => {
                    has_shield = has_shield || covers_a_screen(surface.bounds, screen_sizes);
                }
                Some(SHOW_DESKTOP_OVERLAY_LEVEL) => has_show_desktop = true,
                Some(SPACES_BAR_LEVEL) => has_spaces_bar = true,
                _ => {}
            }
        }
        if has_shield {
            if has_spaces_bar {
                MissionControlGesture::MissionControl
            } else {
                MissionControlGesture::AppExpose
            }
        } else if has_show_desktop {
            MissionControlGesture::ShowDesktop
        } else {
            MissionControlGesture::None
        }
    }

    fn covers_a_screen(bounds: Option<Rect>, screen_sizes: &[Size]) -> bool {
        let Some(b) = bounds else { return false };
        screen_sizes
            .iter()
            .any(|s| b.size.width >= s.width && b.size.height >= s.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ingress_coalesces_geometry_per_segment() {
        let mut ingress = WsEventIngress::default();
        ingress.append(WsIngressEvent {
            notification: WsNotification::WindowMoved,
            w0: 10,
            space: 0,
            wid_in_space: 0,
            at: 1.0,
        });
        ingress.append(WsIngressEvent {
            notification: WsNotification::WindowResized,
            w0: 10,
            space: 0,
            wid_in_space: 0,
            at: 1.1,
        });
        ingress.append(WsIngressEvent {
            notification: WsNotification::WindowFocused,
            w0: 10,
            space: 0,
            wid_in_space: 0,
            at: 1.2,
        });
        ingress.append(WsIngressEvent {
            notification: WsNotification::WindowMoved,
            w0: 10,
            space: 0,
            wid_in_space: 0,
            at: 1.3,
        });
        let drain = ingress.drain();
        assert_eq!(drain.coalesced_geometry_events, 1);
        assert_eq!(drain.events.len(), 3);
        assert_eq!(drain.events[0].notification, WsNotification::WindowResized);
        assert_eq!(drain.events[1].notification, WsNotification::WindowFocused);
        assert_eq!(drain.events[2].notification, WsNotification::WindowMoved);
    }

    #[test]
    fn small_stage_manager_surface_does_not_trigger_expose() {
        let surfaces = vec![mission_control::OverlaySurface {
            owner_name: Some("WindowManager".into()),
            layer: Some(mission_control::EXPOSE_SHIELD_LEVEL),
            bounds: Some(Rect::new(0.0, 0.0, 66.0, 82.0)),
        }];
        assert_eq!(
            mission_control::detect_gesture(&surfaces, &[Size::new(1512.0, 982.0)]),
            mission_control::MissionControlGesture::None
        );
    }
}
