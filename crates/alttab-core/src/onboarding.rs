//! Pure onboarding state machine and menubar Screen Recording permission callout resolver.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    NotGranted,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStep {
    Accessibility,
    ScreenRecording,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStepState {
    Done,
    Live,
    Upcoming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionPrimaryAction {
    Grant,
    Close,
}

pub struct PermissionFlow;

impl PermissionFlow {
    pub fn live_step(
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> Option<PermissionStep> {
        if accessibility != PermissionStatus::Granted {
            return Some(PermissionStep::Accessibility);
        }
        if screen_recording == PermissionStatus::NotGranted {
            return Some(PermissionStep::ScreenRecording);
        }
        None
    }

    pub fn state(
        step: PermissionStep,
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> PermissionStepState {
        if Some(step) == Self::live_step(accessibility, screen_recording) {
            return PermissionStepState::Live;
        }
        match step {
            PermissionStep::Accessibility => {
                if accessibility == PermissionStatus::Granted {
                    PermissionStepState::Done
                } else {
                    PermissionStepState::Upcoming
                }
            }
            PermissionStep::ScreenRecording => {
                if screen_recording == PermissionStatus::NotGranted {
                    PermissionStepState::Upcoming
                } else {
                    PermissionStepState::Done
                }
            }
        }
    }

    pub fn shows_waive_option(
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> bool {
        Self::live_step(accessibility, screen_recording) == Some(PermissionStep::ScreenRecording)
    }

    pub fn is_complete(
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> bool {
        Self::live_step(accessibility, screen_recording).is_none()
    }

    pub fn offers_grant_after_skip(
        step: PermissionStep,
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> bool {
        step == PermissionStep::ScreenRecording
            && screen_recording == PermissionStatus::Skipped
            && accessibility == PermissionStatus::Granted
    }

    pub fn primary_action(
        accessibility: PermissionStatus,
        screen_recording: PermissionStatus,
    ) -> PermissionPrimaryAction {
        if Self::is_complete(accessibility, screen_recording) {
            PermissionPrimaryAction::Close
        } else {
            PermissionPrimaryAction::Grant
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependentFeatures {
    None,
    Thumbnails,
    Previews,
    Both,
}

pub struct PermissionCalloutResolver;

impl PermissionCalloutResolver {
    pub fn dependent_features(
        uses_thumbnails: bool,
        uses_previews: bool,
    ) -> DependentFeatures {
        match (uses_thumbnails, uses_previews) {
            (true, true) => DependentFeatures::Both,
            (true, false) => DependentFeatures::Thumbnails,
            (false, true) => DependentFeatures::Previews,
            (false, false) => DependentFeatures::None,
        }
    }

    pub fn should_show_callout(
        screen_recording_granted: bool,
        dependent_features: DependentFeatures,
    ) -> bool {
        !screen_recording_granted && dependent_features != DependentFeatures::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_flow_walks_accessibility_then_screen_recording() {
        assert_eq!(
            PermissionFlow::live_step(PermissionStatus::NotGranted, PermissionStatus::NotGranted),
            Some(PermissionStep::Accessibility)
        );
        assert_eq!(
            PermissionFlow::live_step(PermissionStatus::Granted, PermissionStatus::NotGranted),
            Some(PermissionStep::ScreenRecording)
        );
        assert!(PermissionFlow::shows_waive_option(
            PermissionStatus::Granted,
            PermissionStatus::NotGranted
        ));
        assert!(PermissionFlow::is_complete(
            PermissionStatus::Granted,
            PermissionStatus::Skipped
        ));
        assert!(PermissionFlow::offers_grant_after_skip(
            PermissionStep::ScreenRecording,
            PermissionStatus::Granted,
            PermissionStatus::Skipped
        ));
    }
}
