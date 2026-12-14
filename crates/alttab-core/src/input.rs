//! Pure input & gesture decision kernels:
//! - Shortcut modifier & native hotkey conflict resolution
//! - Search-mode key routing & state transitions
//! - Trackpad trigger & navigation swipe detection
//! - Hover movement deadzone + Drag-and-drop policy
//! - Carbon / CGEvent passive-tap modifier-release & command ordering log

use std::collections::{HashMap, HashSet, VecDeque};

use crate::types::{carbon_mods, Direction, Point, SymbolicHotKey};

pub struct ShortcutModifierResolver;

impl ShortcutModifierResolver {
    #[allow(clippy::too_many_arguments)]
    pub fn matches(
        event_modifiers: u32,
        shortcut_modifiers: u32,
        hold_modifiers: u32,
        is_hold_shortcut: bool,
        is_next_window_shortcut: bool,
        session_active: bool,
        is_modifier_only: bool,
        is_search_editing: bool,
        shortcut_has_command_modifier: bool,
    ) -> bool {
        if is_hold_shortcut {
            return event_modifiers == (event_modifiers | shortcut_modifiers);
        }
        if session_active && is_next_window_shortcut {
            let base_modifiers = shortcut_modifiers & !hold_modifiers;
            if event_modifiers == base_modifiers {
                return true;
            }
        }
        if is_modifier_only && is_search_editing {
            return SearchModeResolver::editing_shortcut_match(
                event_modifiers,
                shortcut_modifiers,
                hold_modifiers,
                true,
                shortcut_has_command_modifier,
            );
        }
        event_modifiers == shortcut_modifiers
            || event_modifiers == (shortcut_modifiers | hold_modifiers)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Off,
    Editing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEntryStyle {
    StartedInSearch,
    ToggledMidSession,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleDirection {
    Left,
    Right,
    Up,
    Down,
}

impl From<CycleDirection> for Direction {
    fn from(d: CycleDirection) -> Self {
        match d {
            CycleDirection::Left => Direction::Left,
            CycleDirection::Right => Direction::Right,
            CycleDirection::Up => Direction::Up,
            CycleDirection::Down => Direction::Down,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchToggleRoute {
    EnterEditing,
    Disable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchModeDecision {
    NoOp,
    EnterEditing,
    ExitToOff,
    PlaceCaretOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEscapeDecision {
    ExitSearch,
    CloseSwitcher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKeyDecision {
    CycleSelection(CycleDirection),
    Handled,
    PassToShortcuts,
    PassToField,
}

pub struct SearchModeResolver;

impl SearchModeResolver {
    pub fn start_mode(start_in_search: bool) -> SearchMode {
        if start_in_search {
            SearchMode::Editing
        } else {
            SearchMode::Off
        }
    }

    pub fn toggle(mode: SearchMode) -> SearchToggleRoute {
        match mode {
            SearchMode::Editing => SearchToggleRoute::Disable,
            SearchMode::Off => SearchToggleRoute::EnterEditing,
        }
    }

    /// Notice AltTab Rust unlocks 100% of features without Pro gating, so entering edit mode
    /// succeeds unconditionally when not already editing.
    pub fn enable_editing(mode: SearchMode) -> SearchModeDecision {
        if mode == SearchMode::Editing {
            SearchModeDecision::PlaceCaretOnly
        } else {
            SearchModeDecision::EnterEditing
        }
    }

    pub fn disable(mode: SearchMode) -> SearchModeDecision {
        if mode == SearchMode::Off {
            SearchModeDecision::NoOp
        } else {
            SearchModeDecision::ExitToOff
        }
    }

    pub fn escape(mode: SearchMode, entry: SearchEntryStyle) -> SearchEscapeDecision {
        if mode != SearchMode::Off && entry == SearchEntryStyle::ToggledMidSession {
            SearchEscapeDecision::ExitSearch
        } else {
            SearchEscapeDecision::CloseSwitcher
        }
    }

    pub fn route_key(
        has_marked_text: bool,
        is_menu_open: bool,
        arrow: Option<CycleDirection>,
        is_tab: bool,
        matches_shortcut: bool,
    ) -> SearchKeyDecision {
        if has_marked_text || is_menu_open {
            return SearchKeyDecision::PassToField;
        }
        if let Some(dir) = arrow {
            return SearchKeyDecision::CycleSelection(dir);
        }
        if is_tab {
            return SearchKeyDecision::Handled;
        }
        if matches_shortcut {
            return SearchKeyDecision::PassToShortcuts;
        }
        SearchKeyDecision::PassToField
    }

    pub fn is_field_editable(mode: SearchMode) -> bool {
        mode == SearchMode::Editing
    }

    pub fn editing_shortcut_match(
        event_modifiers: u32,
        shortcut_modifiers: u32,
        hold_modifiers: u32,
        is_printable: bool,
        shortcut_has_command_modifier: bool,
    ) -> bool {
        let matches_bare = event_modifiers == shortcut_modifiers;
        let matches_with_hold = event_modifiers == (shortcut_modifiers | hold_modifiers);
        let bare_would_steal_typed_text =
            is_printable && !shortcut_has_command_modifier && hold_modifiers != 0;
        (!bare_would_steal_typed_text && matches_bare) || matches_with_hold
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutSnapshot {
    pub modifiers: u32,
    pub key_code: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeHotkeyResolution {
    pub disable: HashSet<SymbolicHotKey>,
    pub enable: HashSet<SymbolicHotKey>,
}

pub struct NativeHotkeyResolver;

impl NativeHotkeyResolver {
    pub fn resolve(
        shortcuts: &[ShortcutSnapshot],
        hold_shortcut_modifiers: &[u32],
    ) -> NativeHotkeyResolution {
        let mut disable = HashSet::new();
        for &s in shortcuts {
            if Self::matches_command_tab(s) {
                disable.insert(SymbolicHotKey::CommandTab);
            }
            if Self::matches_command_shift_tab(s, hold_shortcut_modifiers) {
                disable.insert(SymbolicHotKey::CommandShiftTab);
            }
        }
        if disable.contains(&SymbolicHotKey::CommandTab) {
            disable.insert(SymbolicHotKey::CommandShiftTab);
        }
        let enable: HashSet<SymbolicHotKey> = SymbolicHotKey::ALL
            .into_iter()
            .filter(|k| !disable.contains(k))
            .collect();
        NativeHotkeyResolution { disable, enable }
    }

    fn matches_command_tab(s: ShortcutSnapshot) -> bool {
        s.modifiers == carbon_mods::CMD_KEY && s.key_code == crate::types::key_codes::TAB
    }

    fn matches_command_shift_tab(s: ShortcutSnapshot, hold_shortcut_modifiers: &[u32]) -> bool {
        s.key_code == crate::types::key_codes::TAB
            && hold_shortcut_modifiers.iter().any(|&hold| {
                (hold | s.modifiers)
                    == (hold | carbon_mods::CMD_KEY | carbon_mods::SHIFT_KEY)
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GestureTouch {
    pub id: String,
    pub position: Option<Point>,
    pub is_began: bool,
}

#[derive(Debug, Default, Clone)]
pub struct GestureTracker {
    start_positions: HashMap<String, Point>,
}

impl GestureTracker {
    pub fn is_empty(&self) -> bool {
        self.start_positions.is_empty()
    }

    pub fn prune(&mut self, touches_down_ids: &HashSet<String>) {
        self.start_positions
            .retain(|k, _| touches_down_ids.contains(k));
    }

    pub fn is_new_gesture(&mut self, touches: &[GestureTouch]) -> bool {
        let has_new = touches
            .iter()
            .any(|t| t.is_began || !self.start_positions.contains_key(&t.id));
        if !has_new {
            return false;
        }
        for touch in touches {
            if let Some(pos) = touch.position {
                self.start_positions.insert(touch.id.clone(), pos);
            }
        }
        true
    }

    pub fn distances(&self, touches: &[GestureTouch]) -> Vec<Point> {
        touches
            .iter()
            .filter_map(|t| {
                let pos = t.position?;
                let start = self.start_positions.get(&t.id)?;
                Some(Point::new(pos.x - start.x, pos.y - start.y))
            })
            .collect()
    }

    pub fn average_distance(&self, touches: &[GestureTouch]) -> Point {
        let deltas = self.distances(touches);
        if deltas.is_empty() {
            return Point::ZERO;
        }
        let (sx, sy) = deltas
            .iter()
            .fold((0.0, 0.0), |acc, d| (acc.0 + d.x, acc.1 + d.y));
        let n = deltas.len() as f64;
        Point::new(sx / n, sy / n)
    }

    pub fn reset(&mut self) {
        self.start_positions.clear();
    }

    pub fn rebase(&mut self, touches: &[GestureTouch], horizontally: bool) {
        for touch in touches {
            let Some(pos) = touch.position else {
                continue;
            };
            if let Some(start) = self.start_positions.get_mut(&touch.id) {
                if horizontally {
                    start.x = pos.x;
                } else {
                    start.y = pos.y;
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct GestureFrame {
    pub fingers_down: usize,
    pub active_touches: Vec<GestureTouch>,
    pub touches_down_ids: HashSet<String>,
    pub required_fingers: usize,
    pub horizontal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureTriggerOutcome {
    Ignore,
    Trigger,
}

#[derive(Debug, Clone)]
pub struct GestureTriggerKernel {
    pub max_fingers_down_during_trigger: usize,
    trigger_tracker: GestureTracker,
    non_fresh_tracker: GestureTracker,
    user_has_done_another_gesture: bool,
    swipe_still_possible: bool,
}

impl Default for GestureTriggerKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureTriggerKernel {
    pub const MIN_SWIPE_DISTANCE: f64 = 0.015;
    pub const MAX_SWIPE_DISTANCE_WRONG_DIRECTION: f64 = 0.1;

    pub fn new() -> Self {
        Self {
            max_fingers_down_during_trigger: 0,
            trigger_tracker: GestureTracker::default(),
            non_fresh_tracker: GestureTracker::default(),
            user_has_done_another_gesture: false,
            swipe_still_possible: true,
        }
    }

    pub fn handle(&mut self, frame: &GestureFrame) -> GestureTriggerOutcome {
        self.trigger_tracker.prune(&frame.touches_down_ids);
        self.non_fresh_tracker.prune(&frame.touches_down_ids);
        if frame.fingers_down <= 1 {
            self.end_gesture();
            return GestureTriggerOutcome::Ignore;
        }
        if self.has_done_another_gesture(frame) {
            return GestureTriggerOutcome::Ignore;
        }
        if frame.active_touches.len() != frame.required_fingers {
            self.trigger_tracker.reset();
            return GestureTriggerOutcome::Ignore;
        }
        if self.swipe_completed(frame) {
            GestureTriggerOutcome::Trigger
        } else {
            GestureTriggerOutcome::Ignore
        }
    }

    pub fn reset(&mut self) {
        self.trigger_tracker.reset();
        self.swipe_still_possible = true;
        self.non_fresh_tracker.reset();
        self.user_has_done_another_gesture = false;
        self.max_fingers_down_during_trigger = 0;
    }

    fn end_gesture(&mut self) {
        if self.trigger_tracker.is_empty()
            && self.non_fresh_tracker.is_empty()
            && !self.user_has_done_another_gesture
            && self.swipe_still_possible
            && self.max_fingers_down_during_trigger == 0
        {
            return;
        }
        self.reset();
    }

    fn has_done_another_gesture(&mut self, frame: &GestureFrame) -> bool {
        if self.user_has_done_another_gesture {
            return true;
        }
        let count = frame.active_touches.len();
        let is_new = self.non_fresh_tracker.is_new_gesture(&frame.active_touches);
        if count <= frame.required_fingers || is_new {
            return false;
        }
        let distances = self.non_fresh_tracker.distances(&frame.active_touches);
        self.user_has_done_another_gesture = distances.iter().any(|d| {
            d.x.abs() >= Self::MIN_SWIPE_DISTANCE || d.y.abs() >= Self::MIN_SWIPE_DISTANCE
        });
        self.user_has_done_another_gesture
    }

    fn swipe_completed(&mut self, frame: &GestureFrame) -> bool {
        if !self.swipe_still_possible || self.trigger_tracker.is_new_gesture(&frame.active_touches) {
            return false;
        }
        self.max_fingers_down_during_trigger =
            self.max_fingers_down_during_trigger.max(frame.fingers_down);
        let distances = self.trigger_tracker.distances(&frame.active_touches);
        if distances.is_empty() {
            return false;
        }
        for d in distances {
            let (ax, ay) = (d.x.abs(), d.y.abs());
            let (on_axis, off_axis) = if frame.horizontal { (ax, ay) } else { (ay, ax) };
            if off_axis >= Self::MAX_SWIPE_DISTANCE_WRONG_DIRECTION {
                self.swipe_still_possible = false;
                return false;
            }
            if on_axis < Self::MIN_SWIPE_DISTANCE {
                return false;
            }
        }
        self.trigger_tracker.reset();
        self.swipe_still_possible = true;
        true
    }
}

#[derive(Debug, Default)]
pub struct NavigationSwipeDetector {
    tracker: GestureTracker,
}

impl NavigationSwipeDetector {
    pub const MIN_SWIPE_DISTANCE: f64 = 0.03;

    pub fn detect(
        &mut self,
        active_touches: &[GestureTouch],
        touches_down_ids: &HashSet<String>,
    ) -> Option<Direction> {
        self.tracker.prune(touches_down_ids);
        if self.tracker.is_new_gesture(active_touches) {
            return None;
        }
        let avg = self.tracker.average_distance(active_touches);
        let (ax, ay) = (avg.x.abs(), avg.y.abs());
        let max_is_x = ax >= ay;
        if (if max_is_x { ax } else { ay }) <= Self::MIN_SWIPE_DISTANCE {
            return None;
        }
        self.tracker.rebase(active_touches, max_is_x);
        Some(if max_is_x {
            if avg.x < 0.0 {
                Direction::Left
            } else {
                Direction::Right
            }
        } else if avg.y < 0.0 {
            Direction::Down
        } else {
            Direction::Up
        })
    }

    pub fn reset(&mut self) {
        self.tracker.reset();
    }
}

#[derive(Debug, Default)]
pub struct HoverMovement {
    enabled_since: Option<u64>,
    origin: Option<Point>,
    past_threshold: bool,
    pending: Option<Point>,
}

impl HoverMovement {
    pub const DEADZONE_PX: f64 = 25.0;

    pub fn reset(&mut self, enabled_since: Option<u64>) {
        self.enabled_since = enabled_since;
        self.origin = None;
        self.past_threshold = false;
        self.pending = None;
    }

    pub fn record(&mut self, point: Point, timestamp_ns: u64) -> bool {
        let Some(since) = self.enabled_since else {
            return false;
        };
        if timestamp_ns < since || !self.allows_movement(point) {
            return false;
        }
        let needs_wake = self.pending.is_none();
        self.pending = Some(point);
        needs_wake
    }

    pub fn take_pending(&mut self) -> Option<Point> {
        self.pending.take()
    }

    pub fn allows_drag(&mut self, point: Point) -> bool {
        self.enabled_since.is_some() && self.allows_movement(point)
    }

    fn allows_movement(&mut self, point: Point) -> bool {
        if self.past_threshold {
            return true;
        }
        let Some(origin) = self.origin else {
            self.origin = Some(point);
            return false;
        };
        self.past_threshold = (point.x - origin.x).hypot(point.y - origin.y) > Self::DEADZONE_PX;
        self.past_threshold
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOverDecision {
    NoTarget,
    InDeadzone,
    Track { restart_timer: bool },
}

pub struct DragAndDropResolver;

impl DragAndDropResolver {
    pub fn drag_over(
        has_target: bool,
        past_deadzone: bool,
        target_changed: bool,
        moved_beyond_reset_radius: bool,
    ) -> DragOverDecision {
        if !has_target {
            return DragOverDecision::NoTarget;
        }
        if !past_deadzone {
            return DragOverDecision::InDeadzone;
        }
        DragOverDecision::Track {
            restart_timer: target_changed || moved_beyond_reset_radius,
        }
    }

    pub fn moved_beyond_reset_radius(
        anchor: Option<Point>,
        location: Point,
        reset_radius: f64,
    ) -> bool {
        let Some(anchor) = anchor else {
            return true;
        };
        (location.x - anchor.x).hypot(location.y - anchor.y) >= reset_radius
    }

    pub fn passes_through_mouse_up(mouse_down_was_seen: bool) -> bool {
        !mouse_down_was_seen
    }

    pub fn can_drop(
        has_target: bool,
        has_window: bool,
        has_app_bundle_url: bool,
        url_count: usize,
    ) -> bool {
        has_target && has_window && has_app_bundle_url && url_count > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key_code: u32,
    pub modifiers: u32,
}

impl Chord {
    pub fn new(key_code: u32, modifiers: u32) -> Self {
        Self {
            key_code,
            modifiers: carbon_mods::clean(modifiers) & !carbon_mods::ALPHA_LOCK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchPress {
    pub pressed_at_ns: u64,
    pub hold_released: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModifierChange {
    pub sequence: u64,
    pub timestamp_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalDelivery {
    Ordinary,
    Stale,
    AwaitingSwitch,
    Command {
        target: Option<String>,
        released: bool,
    },
}

#[derive(Debug, Clone)]
enum InputEntry {
    Flags {
        sequence: u64,
        modifiers: u32,
    },
    KeyDown {
        sequence: u64,
        chord: Chord,
        timestamp_ns: u64,
        claimed: bool,
    },
}

impl InputEntry {
    fn sequence(&self) -> u64 {
        match *self {
            InputEntry::Flags { sequence, .. } => sequence,
            InputEntry::KeyDown { sequence, .. } => sequence,
        }
    }
}

#[derive(Debug, Clone)]
struct WindowCommand {
    sequence: u64,
    timestamp_ns: u64,
    chord: Chord,
    target: Option<String>,
    preceding_modifier_sequence: u64,
    ambiguous: bool,
    received: bool,
}

#[derive(Debug)]
struct WindowCommandsConfig {
    chords: HashSet<Chord>,
    hold: u32,
    opened_ns: u64,
    target: Option<String>,
    released_at_ns: Option<u64>,
    delivered_through_ns: u64,
    observed_modifier_sequence: u64,
    handled_modifier: ModifierChange,
    pending: Vec<WindowCommand>,
}

impl WindowCommandsConfig {
    fn released(&self) -> bool {
        self.released_at_ns.is_some()
    }
}

/// Passive-tap event sequence log reconciling Carbon hotkey dequeue latency with modifier release edges and local close/quit commands.
#[derive(Debug, Default)]
pub struct ModifierReleaseLog {
    commands: Option<WindowCommandsConfig>,
    claimed_switch_sequence: Option<u64>,
    inputs: VecDeque<InputEntry>,
    sequence: u64,
    expired_through: u64,
    claims_awaiting_key_down: HashMap<Chord, usize>,
    latest_modifiers: u32,
    switching_chords: HashSet<Chord>,
}

impl ModifierReleaseLog {
    pub const CAPACITY: usize = 64;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_switching_chords(&mut self, chords: HashSet<Chord>) {
        self.switching_chords = chords;
        self.reset_inputs();
    }

    pub fn track_window_commands(
        &mut self,
        chords: Option<(HashSet<Chord>, u32, Option<String>)>,
        since_ns: u64,
    ) {
        self.commands = chords.and_then(|(set, hold, target)| {
            let cleaned_hold = carbon_mods::clean(hold);
            if cleaned_hold == 0 {
                return None;
            }
            Some(WindowCommandsConfig {
                chords: set,
                hold: cleaned_hold,
                opened_ns: since_ns,
                target,
                released_at_ns: None,
                delivered_through_ns: 0,
                observed_modifier_sequence: 0,
                handled_modifier: ModifierChange {
                    sequence: 0,
                    timestamp_ns: 0,
                },
                pending: Vec::new(),
            })
        });
    }

    pub fn update_window_command_target(&mut self, target: Option<String>) {
        if let Some(cfg) = &mut self.commands {
            cfg.target = target;
        }
    }

    pub fn did_navigate(
        &mut self,
        target: Option<&str>,
        timestamp_ns: Option<u64>,
        modifier: Option<ModifierChange>,
    ) {
        let Some(cfg) = &mut self.commands else {
            return;
        };
        let sequence = modifier
            .map(|m| m.sequence)
            .or_else(|| timestamp_ns.is_none().then_some(self.claimed_switch_sequence).flatten());
        for press in &mut cfg.pending {
            let later = match (sequence, timestamp_ns) {
                (Some(seq), _) => press.sequence > seq,
                (None, Some(ts)) => press.timestamp_ns > ts,
                (None, None) => false,
            };
            if later {
                press.target = target.map(str::to_string);
            }
        }
    }

    pub fn record_flags(&mut self, modifiers_carbon: u32, timestamp_ns: u64) -> ModifierChange {
        let modifiers = carbon_mods::clean(modifiers_carbon);
        let seq = self.next_sequence();
        let change = ModifierChange {
            sequence: seq,
            timestamp_ns,
        };
        self.latest_modifiers = modifiers;
        if let Some(cfg) = &mut self.commands
            && !cfg.released() && timestamp_ns >= cfg.opened_ns {
                if (modifiers & cfg.hold) == cfg.hold {
                    cfg.observed_modifier_sequence = seq;
                } else {
                    cfg.released_at_ns = Some(timestamp_ns);
                }
            }
        self.append(InputEntry::Flags {
            sequence: seq,
            modifiers,
        });
        if modifiers == 0 {
            self.claims_awaiting_key_down.clear();
        }
        change
    }

    pub fn handled(&mut self, change: ModifierChange) {
        let Some(cfg) = &mut self.commands else {
            return;
        };
        if change.timestamp_ns >= cfg.opened_ns && change.sequence > cfg.handled_modifier.sequence {
            cfg.handled_modifier = change;
        }
    }

    pub fn record_key_down(
        &mut self,
        key_code: u32,
        modifiers_carbon: u32,
        is_repeat: bool,
        timestamp_ns: u64,
    ) -> Option<u64> {
        if is_repeat {
            return None;
        }
        let chord = Chord::new(key_code, modifiers_carbon);
        if !self.switching_chords.contains(&chord) {
            self.record_window_command(chord, timestamp_ns);
            return None;
        }
        let count = self.claims_awaiting_key_down.get(&chord).copied().unwrap_or(0);
        if count == 1 {
            self.claims_awaiting_key_down.remove(&chord);
        } else if count > 1 {
            self.claims_awaiting_key_down.insert(chord, count - 1);
        }
        let key_seq = self.next_sequence();
        self.append(InputEntry::KeyDown {
            sequence: key_seq,
            chord,
            timestamp_ns,
            claimed: count > 0,
        });
        Some(key_seq)
    }

    pub fn record_absorbed_command(
        &mut self,
        key_code: u32,
        modifiers_carbon: u32,
        timestamp_ns: u64,
    ) {
        self.record_window_command(Chord::new(key_code, modifiers_carbon), timestamp_ns);
    }

    pub fn forget_unreported(&mut self, key_sequence: u64) -> bool {
        self.expired_through = self.expired_through.max(key_sequence);
        let before = self.inputs.len();
        self.inputs.retain(|e| {
            !matches!(
                e,
                InputEntry::KeyDown {
                    sequence,
                    claimed: false,
                    ..
                } if *sequence == key_sequence
            )
        });
        self.inputs.len() != before
    }

    pub fn press_awaited_by_release(&self, required: u32, confirmed: bool) -> Option<u64> {
        if required == 0 {
            return None;
        }
        let last_idx = self.inputs.iter().rposition(|e| {
            matches!(
                e,
                InputEntry::KeyDown {
                    claimed: true,
                    ..
                }
            )
        })?;
        let InputEntry::KeyDown {
            sequence: seq,
            chord: last_chord,
            ..
        } = self.inputs[last_idx]
        else {
            return None;
        };
        if (last_chord.modifiers & required) != required {
            return None;
        }
        for input in self.inputs.iter().skip(last_idx + 1) {
            match *input {
                InputEntry::KeyDown {
                    sequence, chord, ..
                } => {
                    return ((chord.modifiers & required) == required).then_some(sequence);
                }
                InputEntry::Flags { modifiers, .. } if (modifiers & required) != required => {
                    return None;
                }
                _ => {}
            }
        }
        (!confirmed && seq > self.expired_through).then_some(seq)
    }

    pub fn claim_press(&mut self, chord: Chord, hold_modifiers: u32) -> Option<SwitchPress> {
        let Some(index) = self.inputs.iter().position(|e| {
            matches!(
                e,
                InputEntry::KeyDown {
                    chord: c,
                    claimed: false,
                    ..
                } if *c == chord
            )
        }) else {
            self.claimed_switch_sequence = None;
            if self.latest_modifiers == (self.latest_modifiers | chord.modifiers) {
                *self.claims_awaiting_key_down.entry(chord).or_insert(0) += 1;
            }
            return None;
        };

        let InputEntry::KeyDown {
            sequence: key_sequence,
            timestamp_ns,
            ..
        } = self.inputs[index]
        else {
            return None;
        };

        if let Some(cfg) = &mut self.commands
            && !cfg.pending.is_empty()
                && let Some(last_seq) = self.inputs.iter().rev().find_map(|e| {
                    matches!(
                        e,
                        InputEntry::KeyDown {
                            chord: c,
                            claimed: false,
                            ..
                        } if *c == chord
                    )
                    .then(|| e.sequence())
                }) {
                    for cmd in &mut cfg.pending {
                        if key_sequence < cmd.sequence && cmd.sequence < last_seq {
                            cmd.ambiguous = true;
                        }
                    }
                }

        self.claimed_switch_sequence = Some(key_sequence);
        self.inputs[index] = InputEntry::KeyDown {
            sequence: key_sequence,
            chord,
            timestamp_ns,
            claimed: true,
        };

        let next_key_sequence = self
            .inputs
            .iter()
            .skip(index + 1)
            .find_map(|e| matches!(e, InputEntry::KeyDown { .. }).then(|| e.sequence()))
            .unwrap_or(u64::MAX);

        let required = carbon_mods::clean(hold_modifiers);
        let hold_released = self.inputs.iter().skip(index + 1).any(|e| {
            let InputEntry::Flags {
                sequence,
                modifiers,
            } = *e
            else {
                return false;
            };
            sequence < next_key_sequence && modifiers != (modifiers | required)
        });

        Some(SwitchPress {
            pressed_at_ns: timestamp_ns,
            hold_released,
        })
    }

    pub fn take_window_command(
        &mut self,
        chord: Chord,
        timestamp_ns: u64,
        is_repeat: bool,
    ) -> LocalDelivery {
        if timestamp_ns == 0 || self.commands.is_none() {
            return LocalDelivery::Ordinary;
        }
        {
            let cfg = self.commands.as_ref().expect("checked");
            if is_repeat || !cfg.chords.contains(&chord) {
                if cfg
                    .released_at_ns
                    .is_some_and(|release| timestamp_ns >= release)
                {
                    return LocalDelivery::Stale;
                }
                if !cfg.pending.is_empty() && (chord.modifiers & cfg.hold) != cfg.hold {
                    return LocalDelivery::Stale;
                }
                return LocalDelivery::Ordinary;
            }
            if let Some(i) = cfg
                .pending
                .iter()
                .position(|p| p.timestamp_ns == timestamp_ns && p.chord == chord)
            {
                let precedes = Self::switch_precedes(&self.inputs, &cfg.pending[i], cfg);
                let cfg_mut = self.commands.as_mut().expect("checked");
                if precedes {
                    cfg_mut.pending[i].received = true;
                    return LocalDelivery::AwaitingSwitch;
                }
                let press = cfg_mut.pending.remove(i);
                cfg_mut.delivered_through_ns = cfg_mut.delivered_through_ns.max(timestamp_ns);
                return LocalDelivery::Command {
                    target: if press.ambiguous { None } else { press.target },
                    released: cfg_mut.released(),
                };
            }
            if timestamp_ns < cfg.opened_ns
                || cfg.released()
                || timestamp_ns <= cfg.delivered_through_ns
            {
                return LocalDelivery::Stale;
            }
        }

        let seq = self.next_sequence();
        let cfg = self.commands.as_mut().expect("checked");
        cfg.delivered_through_ns = timestamp_ns;
        let press = WindowCommand {
            sequence: seq,
            timestamp_ns,
            chord,
            target: cfg.target.clone(),
            preceding_modifier_sequence: cfg.observed_modifier_sequence,
            ambiguous: false,
            received: false,
        };
        if cfg.handled_modifier.timestamp_ns > timestamp_ns
            || Self::switch_precedes(&self.inputs, &press, cfg)
        {
            return LocalDelivery::Stale;
        }
        LocalDelivery::Command {
            target: cfg.target.clone(),
            released: false,
        }
    }

    pub fn switch_precedes_window_command(&self, chord: Chord, timestamp_ns: u64) -> bool {
        let Some(cfg) = &self.commands else {
            return false;
        };
        let Some(press) = cfg
            .pending
            .iter()
            .find(|p| p.timestamp_ns == timestamp_ns && p.chord == chord)
        else {
            return false;
        };
        Self::switch_precedes(&self.inputs, press, cfg)
    }

    pub fn window_command_awaited(&self, before_hotkey: Option<Chord>) -> Option<u64> {
        let first = self.commands.as_ref()?.pending.first()?;
        if let Some(hotkey) = before_hotkey {
            let earlier = self.inputs.iter().find(|e| {
                matches!(
                    e,
                    InputEntry::KeyDown {
                        chord,
                        claimed: false,
                        ..
                    } if *chord == hotkey
                )
            });
            if earlier.is_some_and(|e| e.sequence() < first.sequence) {
                return None;
            }
        }
        Some(first.sequence)
    }

    pub fn window_hold_was_released(&self) -> bool {
        self.commands.as_ref().is_some_and(|c| c.released())
    }

    pub fn forget_window_command(&mut self, sequence: u64) -> bool {
        let Some(cfg) = &mut self.commands else {
            return false;
        };
        let Some(i) = cfg.pending.iter().position(|p| p.sequence == sequence) else {
            return false;
        };
        if cfg.released() {
            cfg.pending.retain(|p| p.received);
        } else {
            if cfg.pending[i].received {
                return false;
            }
            let press = cfg.pending.remove(i);
            cfg.delivered_through_ns = cfg.delivered_through_ns.max(press.timestamp_ns);
        }
        true
    }

    pub fn reset(&mut self) {
        self.reset_inputs();
    }

    fn record_window_command(&mut self, chord: Chord, timestamp_ns: u64) {
        let can_record = self.commands.as_ref().is_some_and(|cfg| {
            !cfg.released()
                && timestamp_ns >= cfg.opened_ns
                && timestamp_ns > cfg.delivered_through_ns
                && cfg.chords.contains(&chord)
        });
        if !can_record {
            return;
        }
        let seq = self.next_sequence();
        let cfg = self.commands.as_mut().expect("checked");
        if cfg.pending.len() >= Self::CAPACITY {
            cfg.delivered_through_ns = timestamp_ns;
            return;
        }
        cfg.pending.push(WindowCommand {
            sequence: seq,
            timestamp_ns,
            chord,
            target: cfg.target.clone(),
            preceding_modifier_sequence: cfg.observed_modifier_sequence,
            ambiguous: false,
            received: false,
        });
    }

    fn switch_precedes(
        inputs: &VecDeque<InputEntry>,
        press: &WindowCommand,
        cfg: &WindowCommandsConfig,
    ) -> bool {
        if press.preceding_modifier_sequence > cfg.handled_modifier.sequence {
            return true;
        }
        for input in inputs.iter().rev() {
            if input.sequence() >= press.sequence {
                continue;
            }
            match *input {
                InputEntry::Flags { modifiers, .. } if (modifiers & cfg.hold) != cfg.hold => {
                    return false;
                }
                InputEntry::KeyDown { claimed, .. } => return !claimed,
                _ => {}
            }
        }
        false
    }

    fn next_sequence(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }

    fn append(&mut self, entry: InputEntry) {
        let last_pending_seq = self
            .commands
            .as_ref()
            .and_then(|c| c.pending.last())
            .map_or(0, |p| p.sequence);
        if let InputEntry::Flags { modifiers, .. } = entry
            && let Some(InputEntry::Flags {
                sequence,
                modifiers: prev,
            }) = self.inputs.back_mut()
                && last_pending_seq <= *sequence {
                    *prev &= modifiers;
                    return;
                }
        self.inputs.push_back(entry);
        while self.inputs.len() > Self::CAPACITY {
            self.inputs.pop_front();
        }
    }

    fn reset_inputs(&mut self) {
        self.inputs.clear();
        self.claims_awaiting_key_down.clear();
        self.latest_modifiers = 0;
        self.claimed_switch_sequence = None;
        if let Some(cfg) = &mut self.commands
            && let Some(last) = cfg.pending.last() {
                cfg.delivered_through_ns = cfg.delivered_through_ns.max(last.timestamp_ns);
                cfg.pending.clear();
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::key_codes;

    #[test]
    fn native_hotkey_resolver_suppresses_command_shift_tab_whenever_command_tab_disabled() {
        let res = NativeHotkeyResolver::resolve(
            &[ShortcutSnapshot {
                modifiers: carbon_mods::CMD_KEY,
                key_code: key_codes::TAB,
            }],
            &[carbon_mods::CMD_KEY],
        );
        assert!(res.disable.contains(&SymbolicHotKey::CommandTab));
        assert!(res.disable.contains(&SymbolicHotKey::CommandShiftTab));
        assert!(res.enable.is_empty());
    }

    #[test]
    fn gesture_trigger_recovers_after_off_axis_wander_when_fingers_lift() {
        let mut kernel = GestureTriggerKernel::new();
        let down: HashSet<String> = ["1".into(), "2".into(), "3".into()].into_iter().collect();
        let start = vec![
            GestureTouch { id: "1".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
            GestureTouch { id: "2".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
            GestureTouch { id: "3".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
        ];
        assert_eq!(
            kernel.handle(&GestureFrame {
                fingers_down: 3,
                active_touches: start,
                touches_down_ids: down.clone(),
                required_fingers: 3,
                horizontal: true,
            }),
            GestureTriggerOutcome::Ignore
        );
        // Off-axis wander latches swipe_still_possible = false.
        let off_axis = vec![
            GestureTouch { id: "1".into(), position: Some(Point::new(0.5, 0.65)), is_began: false },
            GestureTouch { id: "2".into(), position: Some(Point::new(0.5, 0.65)), is_began: false },
            GestureTouch { id: "3".into(), position: Some(Point::new(0.5, 0.65)), is_began: false },
        ];
        assert_eq!(
            kernel.handle(&GestureFrame {
                fingers_down: 3,
                active_touches: off_axis,
                touches_down_ids: down,
                required_fingers: 3,
                horizontal: true,
            }),
            GestureTriggerOutcome::Ignore
        );
        // Lift fingers -> resets latch cleanly (#5137).
        assert_eq!(
            kernel.handle(&GestureFrame {
                fingers_down: 1,
                active_touches: vec![],
                touches_down_ids: HashSet::new(),
                required_fingers: 3,
                horizontal: true,
            }),
            GestureTriggerOutcome::Ignore
        );
        let down2: HashSet<String> = ["4".into(), "5".into(), "6".into()].into_iter().collect();
        let start2 = vec![
            GestureTouch { id: "4".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
            GestureTouch { id: "5".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
            GestureTouch { id: "6".into(), position: Some(Point::new(0.5, 0.5)), is_began: true },
        ];
        kernel.handle(&GestureFrame {
            fingers_down: 3,
            active_touches: start2,
            touches_down_ids: down2.clone(),
            required_fingers: 3,
            horizontal: true,
        });
        let move2 = vec![
            GestureTouch { id: "4".into(), position: Some(Point::new(0.55, 0.5)), is_began: false },
            GestureTouch { id: "5".into(), position: Some(Point::new(0.55, 0.5)), is_began: false },
            GestureTouch { id: "6".into(), position: Some(Point::new(0.55, 0.5)), is_began: false },
        ];
        assert_eq!(
            kernel.handle(&GestureFrame {
                fingers_down: 3,
                active_touches: move2,
                touches_down_ids: down2,
                required_fingers: 3,
                horizontal: true,
            }),
            GestureTriggerOutcome::Trigger
        );
    }

    #[test]
    fn modifier_release_log_distinguishes_hold_release_before_carbon_claim() {
        let mut log = ModifierReleaseLog::new();
        let chord = Chord::new(key_codes::TAB, carbon_mods::OPTION_KEY);
        log.set_switching_chords([chord].into_iter().collect());
        log.record_key_down(key_codes::TAB, carbon_mods::OPTION_KEY, false, 100);
        log.record_flags(0, 200);
        let press = log.claim_press(chord, carbon_mods::OPTION_KEY).unwrap();
        assert_eq!(press.pressed_at_ns, 100);
        assert!(press.hold_released);
    }
}
