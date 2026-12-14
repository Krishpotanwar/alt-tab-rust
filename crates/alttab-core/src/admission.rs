use crate::types::{Pid, Rect, WindowId};
use crate::ws::{WsRawWindow, WsWindowState};

/// WindowServer-owned facts about a painted surface.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicalSurface {
    pub wid: WindowId,
    pub pid: Pid,
    pub bounds: Rect,
    pub level: i32,
    pub parent_wid: WindowId,
    pub is_visible: bool,
    pub is_minimized: bool,
    pub is_fullscreen: bool,
    pub alpha: f32,
}

impl PhysicalSurface {
    pub fn from_raw(raw: &WsRawWindow) -> Self {
        Self {
            wid: raw.wid,
            pid: raw.pid,
            bounds: raw.bounds,
            level: raw.level,
            parent_wid: raw.parent_wid,
            is_visible: WsWindowState::is_visible(raw),
            is_minimized: WsWindowState::is_minimized(raw),
            is_fullscreen: WsWindowState::is_fullscreen(raw),
            alpha: raw.alpha,
        }
    }

    pub fn is_substantial(&self) -> bool {
        self.bounds.size.width >= WindowAdmissionResolver::MINIMUM_WIDTH
            && self.bounds.size.height >= WindowAdmissionResolver::MINIMUM_HEIGHT
    }
}

/// Accessibility-owned meaning for a physical surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticSurface {
    pub title: Option<String>,
    pub subrole: Option<String>,
    pub role: Option<String>,
    pub is_main: Option<bool>,
}

impl SemanticSurface {
    pub fn has_title(&self) -> bool {
        !self.title.as_deref().unwrap_or("").is_empty()
    }

    pub fn is_window_role(&self) -> bool {
        self.role.as_deref() == Some("AXWindow")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAdmissionEvidence {
    Discovery,
    Attention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAdmissionReason {
    InvalidWindowId,
    AttachedSurface,
    FullscreenChrome,
    ExactAttention,
    AwaitingAccessibility,
    ConventionalWindow,
    MainWindow,
    CustomWindowRoot,
    AuxiliarySurface,
    UntitledDialog,
    UndersizedCustomSurface,
    NonWindowRole,
    UnsupportedSemantics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchDestinationDecision {
    Destination(WindowAdmissionReason),
    Represent {
        parent_wid: WindowId,
        reason: WindowAdmissionReason,
    },
    Latent(WindowAdmissionReason),
    Reject(WindowAdmissionReason),
}

impl SwitchDestinationDecision {
    pub fn is_destination(&self) -> bool {
        matches!(self, Self::Destination(_))
    }
}

pub enum WindowAdmissionResolver {}

impl WindowAdmissionResolver {
    pub const MINIMUM_WIDTH: f64 = 100.0;
    pub const MINIMUM_HEIGHT: f64 = 50.0;
    pub const NORMAL_LEVEL: i32 = 0;

    pub fn should_acquire_semantics(physical: &PhysicalSurface) -> bool {
        physical.wid != 0
            && physical.parent_wid == 0
            && (physical.level == Self::NORMAL_LEVEL || physical.is_substantial())
    }

    pub fn resolve(
        physical: &PhysicalSurface,
        semantic: Option<&SemanticSurface>,
        evidence: WindowAdmissionEvidence,
        described_siblings: &[PhysicalSurface],
    ) -> SwitchDestinationDecision {
        if physical.wid == 0 {
            return SwitchDestinationDecision::Reject(WindowAdmissionReason::InvalidWindowId);
        }
        if physical.parent_wid != 0 {
            return SwitchDestinationDecision::Represent {
                parent_wid: physical.parent_wid,
                reason: WindowAdmissionReason::AttachedSurface,
            };
        }
        if let Some(sem) = semantic
            && Self::is_auxiliary(sem.subrole.as_deref())
        {
            return SwitchDestinationDecision::Reject(WindowAdmissionReason::AuxiliarySurface);
        }
        if evidence == WindowAdmissionEvidence::Attention {
            return Self::attention_decision(physical, semantic, described_siblings);
        }
        let Some(sem) = semantic else {
            return SwitchDestinationDecision::Latent(WindowAdmissionReason::AwaitingAccessibility);
        };
        if !Self::admissible_placement(physical, Some(sem)) {
            return SwitchDestinationDecision::Reject(WindowAdmissionReason::AuxiliarySurface);
        }
        if sem.is_window_role() && sem.is_main == Some(true) {
            return SwitchDestinationDecision::Destination(WindowAdmissionReason::MainWindow);
        }
        if sem.subrole.as_deref() == Some("AXStandardWindow") {
            return SwitchDestinationDecision::Destination(
                WindowAdmissionReason::ConventionalWindow,
            );
        }
        if sem.subrole.as_deref() == Some("AXDialog") {
            return if sem.has_title() {
                SwitchDestinationDecision::Destination(WindowAdmissionReason::ConventionalWindow)
            } else {
                SwitchDestinationDecision::Latent(WindowAdmissionReason::UntitledDialog)
            };
        }
        if sem.is_window_role() && sem.has_title() && physical.is_substantial() {
            return SwitchDestinationDecision::Destination(
                WindowAdmissionReason::CustomWindowRoot,
            );
        }
        if !sem.is_window_role() {
            return SwitchDestinationDecision::Reject(WindowAdmissionReason::NonWindowRole);
        }
        if !physical.is_substantial() {
            return SwitchDestinationDecision::Latent(
                WindowAdmissionReason::UndersizedCustomSurface,
            );
        }
        SwitchDestinationDecision::Latent(WindowAdmissionReason::UnsupportedSemantics)
    }

    fn is_auxiliary(subrole: Option<&str>) -> bool {
        matches!(subrole, Some("AXFloatingWindow") | Some("AXSystemDialog"))
    }

    fn admissible_placement(
        physical: &PhysicalSurface,
        semantic: Option<&SemanticSurface>,
    ) -> bool {
        if physical.level < Self::NORMAL_LEVEL {
            return false;
        }
        physical.level == Self::NORMAL_LEVEL
            || physical.is_fullscreen
            || semantic.and_then(|s| s.is_main) == Some(true)
    }

    fn attention_decision(
        physical: &PhysicalSurface,
        semantic: Option<&SemanticSurface>,
        described_siblings: &[PhysicalSurface],
    ) -> SwitchDestinationDecision {
        if !Self::admissible_placement(physical, semantic) {
            return SwitchDestinationDecision::Reject(WindowAdmissionReason::AuxiliarySurface);
        }
        if semantic.is_none()
            && let Some(owner) = Self::fullscreen_chrome_owner(physical, described_siblings)
        {
            return SwitchDestinationDecision::Represent {
                parent_wid: owner,
                reason: WindowAdmissionReason::FullscreenChrome,
            };
        }
        match semantic {
            Some(sem) if sem.role.is_some() && !sem.is_window_role() => {
                let discovery = Self::resolve(
                    physical,
                    Some(sem),
                    WindowAdmissionEvidence::Discovery,
                    &[],
                );
                if discovery.is_destination() {
                    discovery
                } else {
                    SwitchDestinationDecision::Reject(WindowAdmissionReason::NonWindowRole)
                }
            }
            _ => SwitchDestinationDecision::Destination(WindowAdmissionReason::ExactAttention),
        }
    }

    fn fullscreen_chrome_owner(
        physical: &PhysicalSurface,
        described_siblings: &[PhysicalSurface],
    ) -> Option<WindowId> {
        if !physical.is_visible {
            return None;
        }
        described_siblings
            .iter()
            .find(|s| {
                s.wid != physical.wid
                    && s.is_fullscreen
                    && s.is_visible
                    && s.bounds != physical.bounds
                    && s.bounds.intersects(&physical.bounds)
            })
            .map(|s| s.wid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phys(wid: WindowId) -> PhysicalSurface {
        PhysicalSurface {
            wid,
            pid: 10,
            bounds: Rect::new(0.0, 0.0, 800.0, 600.0),
            level: 0,
            parent_wid: 0,
            is_visible: true,
            is_minimized: false,
            is_fullscreen: false,
            alpha: 1.0,
        }
    }

    #[test]
    fn exact_attention_keeps_standard_window_with_textfield_role() {
        let sem = SemanticSurface {
            title: Some("Emacs".into()),
            subrole: Some("AXStandardWindow".into()),
            role: Some("AXTextField".into()),
            is_main: Some(true),
        };
        let dec = WindowAdmissionResolver::resolve(
            &phys(42),
            Some(&sem),
            WindowAdmissionEvidence::Attention,
            &[],
        );
        assert!(dec.is_destination());
    }

    #[test]
    fn desktop_layer_even_when_marked_main_is_rejected() {
        let mut p = phys(99);
        p.level = -20;
        let sem = SemanticSurface {
            title: None,
            subrole: Some("AXUnknown".into()),
            role: Some("AXWindow".into()),
            is_main: Some(true),
        };
        assert_eq!(
            WindowAdmissionResolver::resolve(
                &p,
                Some(&sem),
                WindowAdmissionEvidence::Discovery,
                &[]
            ),
            SwitchDestinationDecision::Reject(WindowAdmissionReason::AuxiliarySurface)
        );
    }

    #[test]
    fn floating_hud_above_normal_level_rejected_without_main() {
        let mut p = phys(77);
        p.level = 3;
        let sem = SemanticSurface {
            title: Some("Dictation".into()),
            subrole: Some("AXDialog".into()),
            role: Some("AXWindow".into()),
            is_main: Some(false),
        };
        assert_eq!(
            WindowAdmissionResolver::resolve(
                &p,
                Some(&sem),
                WindowAdmissionEvidence::Attention,
                &[]
            ),
            SwitchDestinationDecision::Reject(WindowAdmissionReason::AuxiliarySurface)
        );
    }
}
