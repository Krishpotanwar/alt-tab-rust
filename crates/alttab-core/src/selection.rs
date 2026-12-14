//! Pure selection resolution, focus intent generation tracking, and focus outcome verification.

use std::collections::{BTreeMap, HashSet};

use crate::types::{Pid, Rect, WindowId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionWindow {
    pub id: String,
    pub cg_window_id: Option<WindowId>,
    pub visible: bool,
    pub row_index: Option<usize>,
    pub last_focus_order: usize,
    pub is_minimized: bool,
    pub is_windowless_app: bool,
    pub appeared_after_summon: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionRemovalFallback {
    pub target: String,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontmostAppWindow {
    pub visible: bool,
    pub is_windowless_app: bool,
    pub is_phantom: bool,
    pub is_minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrentWindowDrawEvidence {
    ExactWindow { is_drawn: bool },
    Application(Vec<FrontmostAppWindow>),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionInputs<'a> {
    pub list: &'a [SelectionWindow],
    pub selected_index: usize,
    pub selected_target: Option<&'a str>,
    pub use_last_focused_rule: bool,
    pub visible_count_at_summon: usize,
    pub user_picked_selection: bool,
    pub restore_default_on_search_clear: bool,
    pub best_match_on_search_change: bool,
    pub current_window_is_drawn: bool,
    pub previous_window_while_confirming: Option<&'a str>,
    pub removal_fallback: Option<&'a SelectionRemovalFallback>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionDecision {
    ClearTargetAndHover,
    ResetThenSelect(usize),
    ResetWithoutSelection,
    SelectAt(usize),
}

pub struct SelectionResolver;

impl SelectionResolver {
    pub fn selected_window<'a, T, F>(
        windows: &'a [T],
        index: usize,
        target: Option<&str>,
        id_of: F,
    ) -> Option<&'a T>
    where
        F: Fn(&T) -> &str,
    {
        if let Some(win) = windows.get(index)
            && target.is_none_or(|t| id_of(win) == t) {
                return Some(win);
            }
        let target = target?;
        windows.iter().find(|w| id_of(w) == target)
    }

    pub fn decide(inputs: &SelectionInputs<'_>) -> SelectionDecision {
        if inputs.restore_default_on_search_clear {
            return Self::reset_initial_pick(inputs);
        }
        let visible_indexes: Vec<usize> = inputs
            .list
            .iter()
            .enumerate()
            .filter_map(|(i, w)| w.visible.then_some(i))
            .collect();
        let Some(&first_visible_index) = visible_indexes.first() else {
            return SelectionDecision::ClearTargetAndHover;
        };
        if inputs.best_match_on_search_change {
            return SelectionDecision::SelectAt(first_visible_index);
        }
        if inputs.selected_target.is_none() || !inputs.user_picked_selection {
            return Self::reset_initial_pick(inputs);
        }
        if let Some(target_idx) = Self::find_target(inputs.list, inputs.selected_target) {
            return SelectionDecision::SelectAt(target_idx);
        }
        if let Some(heir_idx) = Self::removal_heir(inputs) {
            return SelectionDecision::SelectAt(heir_idx);
        }
        let last_visible = *visible_indexes.last().expect("non-empty visible_indexes");
        Self::adapt(inputs, &visible_indexes, last_visible)
    }

    pub fn initial_pick_index(inputs: &SelectionInputs<'_>) -> Option<usize> {
        if inputs.use_last_focused_rule
            && let Some(idx) = Self::get_last_focused_order_window_index(inputs.list) {
                return Some(idx);
            }
        if inputs.list.len() >= 2
            && inputs.list[0].is_minimized
            && inputs.list[1].is_minimized
        {
            return inputs.list[0].visible.then_some(0);
        }
        if let Some(previous) = inputs.previous_window_while_confirming
            && let Some(first) = inputs.list.iter().position(|w| w.visible)
                && inputs.list[first].id == previous {
                    return Some(first);
                }
        Self::default_pick_index_as_of_summon(
            inputs.list,
            inputs.visible_count_at_summon,
            inputs.current_window_is_drawn,
        )
    }

    pub fn default_pick_index_as_of_summon(
        list: &[SelectionWindow],
        visible_count_at_summon: usize,
        current_window_is_drawn: bool,
    ) -> Option<usize> {
        let visible: Vec<usize> = list
            .iter()
            .enumerate()
            .filter_map(|(i, w)| w.visible.then_some(i))
            .collect();
        let mut arrivals = visible.len().saturating_sub(visible_count_at_summon);
        let mut as_of_summon = Vec::with_capacity(visible.len());
        for &index in &visible {
            if arrivals > 0 && list[index].appeared_after_summon {
                arrivals -= 1;
            } else {
                as_of_summon.push(index);
            }
        }
        let Some(&front) = as_of_summon.first() else {
            return if current_window_is_drawn {
                Self::second_visible_index(list)
            } else {
                visible.first().copied()
            };
        };
        if !current_window_is_drawn {
            return Some(front);
        }
        Some(as_of_summon.get(1).copied().unwrap_or(front))
    }

    pub fn second_visible_index(list: &[SelectionWindow]) -> Option<usize> {
        let visible: Vec<usize> = list
            .iter()
            .enumerate()
            .filter_map(|(i, w)| w.visible.then_some(i))
            .collect();
        let &current = visible.first()?;
        Some(visible.get(1).copied().unwrap_or(current))
    }

    pub fn get_last_focused_order_window_index(list: &[SelectionWindow]) -> Option<usize> {
        let mut best_index = None;
        let mut best_order = usize::MAX;
        for (idx, w) in list.iter().enumerate() {
            if !w.is_windowless_app && w.visible && w.last_focus_order < best_order {
                best_order = w.last_focus_order;
                best_index = Some(idx);
            }
        }
        best_index
    }

    pub fn current_window_is_drawn_for_app(frontmost_app_windows: &[FrontmostAppWindow]) -> bool {
        let candidates: Vec<&FrontmostAppWindow> = frontmost_app_windows
            .iter()
            .filter(|w| !w.is_windowless_app && !w.is_phantom && !w.is_minimized)
            .collect();
        if candidates.is_empty() {
            return true;
        }
        candidates.iter().any(|w| w.visible)
    }

    pub fn current_window_is_drawn(evidence: &CurrentWindowDrawEvidence) -> bool {
        match evidence {
            CurrentWindowDrawEvidence::ExactWindow { is_drawn } => *is_drawn,
            CurrentWindowDrawEvidence::Application(windows) => {
                Self::current_window_is_drawn_for_app(windows)
            }
            CurrentWindowDrawEvidence::Unknown => true,
        }
    }

    pub fn removal_fallback(
        list: &[SelectionWindow],
        target: &str,
        tab_siblings: &[String],
    ) -> Option<SelectionRemovalFallback> {
        let index = list.iter().position(|w| w.id == target)?;
        let after = list[index + 1..]
            .iter()
            .filter(|w| w.visible)
            .map(|w| w.id.clone());
        let before = list[..index]
            .iter()
            .rev()
            .filter(|w| w.visible)
            .map(|w| w.id.clone());
        let hidden_siblings = tab_siblings.iter().filter(|&id| list.iter()
                .any(|w| w.id == *id && !w.visible)).cloned();
        let candidates = hidden_siblings.chain(after).chain(before).collect();
        Some(SelectionRemovalFallback {
            target: target.to_string(),
            candidates,
        })
    }

    pub fn find_target(list: &[SelectionWindow], target_id: Option<&str>) -> Option<usize> {
        let target_id = target_id?;
        list.iter().position(|w| w.id == target_id && w.visible)
    }

    pub fn reanchor_hover(target: Option<&str>, ids: &[String]) -> Option<usize> {
        let target = target?;
        ids.iter().position(|id| id == target)
    }

    /// Cycle left/right (`step` != 0) across visible windows, honoring key-repeat wrap suppression
    /// and optional same-row constraint (`!allow_wrap`).
    pub fn cycle_selected_window_index(
        list: &[SelectionWindow],
        selected_index: usize,
        step: isize,
        allow_wrap: bool,
        is_key_repeat_or_timer_active: bool,
    ) -> Option<usize> {
        if list.is_empty() || !list.iter().any(|w| w.visible) || step == 0 {
            return None;
        }
        let current = selected_index.min(list.len() - 1);
        let len = list.len() as isize;
        let mut target = current;
        for _ in 0..=list.len() {
            let next = ((target as isize + step).rem_euclid(len)) as usize;
            target = next;
            if list[target].visible {
                break;
            }
        }
        let wrapped = (step > 0 && target < current) || (step < 0 && target > current);
        if wrapped && (!allow_wrap || is_key_repeat_or_timer_active) {
            return None;
        }
        if !allow_wrap && list[target].row_index != list[current].row_index {
            return None;
        }
        Some(target)
    }

    /// Selected window plus up to `radius` displayed neighbors in each cycling direction.
    pub fn selected_neighborhood_ids(
        list: &[SelectionWindow],
        selected_index: usize,
        radius: usize,
    ) -> HashSet<WindowId> {
        let mut ids = HashSet::new();
        let Some(selected) = list.get(selected_index) else {
            return ids;
        };
        if let Some(wid) = selected.cg_window_id {
            ids.insert(wid);
        }
        if list.is_empty() || radius == 0 {
            return ids;
        }
        let len = list.len() as isize;
        for step in [1isize, -1isize] {
            let mut idx = selected_index;
            let mut found = 0usize;
            let mut iterations = 0usize;
            while found < radius && iterations < list.len() {
                idx = ((idx as isize + step).rem_euclid(len)) as usize;
                iterations += 1;
                if list[idx].visible {
                    found += 1;
                    if let Some(wid) = list[idx].cg_window_id {
                        ids.insert(wid);
                    }
                }
            }
        }
        ids
    }

    fn removal_heir(inputs: &SelectionInputs<'_>) -> Option<usize> {
        let fallback = inputs.removal_fallback?;
        if Some(fallback.target.as_str()) != inputs.selected_target {
            return None;
        }
        fallback
            .candidates
            .iter()
            .find_map(|id| Self::find_target(inputs.list, Some(id.as_str())))
    }

    fn reset_initial_pick(inputs: &SelectionInputs<'_>) -> SelectionDecision {
        match Self::initial_pick_index(inputs) {
            Some(idx) => SelectionDecision::ResetThenSelect(idx),
            None => SelectionDecision::ResetWithoutSelection,
        }
    }

    fn adapt(
        inputs: &SelectionInputs<'_>,
        visible_indexes: &[usize],
        last_visible: usize,
    ) -> SelectionDecision {
        if !visible_indexes.contains(&inputs.selected_index) {
            let closest = visible_indexes
                .iter()
                .copied()
                .rfind(|&idx| idx < inputs.selected_index)
                .unwrap_or(last_visible);
            return SelectionDecision::SelectAt(closest);
        }
        SelectionDecision::SelectAt(inputs.selected_index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FocusGeneration(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub struct WindowSurface {
    pub wid: WindowId,
    pub pid: Pid,
    pub layer: i32,
    pub bounds: Rect,
    pub alpha: f64,
}

pub struct FocusOutcomePolicy;

impl FocusOutcomePolicy {
    pub fn may_raise(
        target_wid: WindowId,
        target_pid: Pid,
        front_pid: Option<Pid>,
        focused_wid: Option<WindowId>,
        current: bool,
        now_secs: f64,
        deadline_secs: f64,
    ) -> bool {
        current
            && now_secs <= deadline_secs
            && front_pid == Some(target_pid)
            && focused_wid == Some(target_wid)
    }

    pub fn needs_raise(
        target_wid: WindowId,
        target_pid: Pid,
        front_pid: Option<Pid>,
        current: bool,
        surfaces: &[WindowSurface],
    ) -> bool {
        if !current || front_pid != Some(target_pid) {
            return false;
        }
        let Some(target_index) = surfaces.iter().position(|s| s.wid == target_wid) else {
            return false;
        };
        let target = &surfaces[target_index];
        surfaces[..target_index].iter().any(|s| {
            s.layer == 0
                && s.alpha > 0.0
                && s.pid != target_pid
                && s.bounds.intersects(&target.bounds)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusIntent {
    pub generation: FocusGeneration,
    pub wid: WindowId,
    pub pid: Pid,
    pub at_secs: f64,
}

#[derive(Debug, Default)]
pub struct FocusIntentPolicy {
    next_generation: u64,
    current: Option<FocusIntent>,
    awaited: Option<FocusIntent>,
    reordered_at: BTreeMap<FocusGeneration, f64>,
    repaired_at: Option<f64>,
}

impl FocusIntentPolicy {
    pub const REPAIR_HORIZON_SECS: f64 = 1.0;
    pub const EARLY_ANSWER_REREADS: usize = 3;
    pub const EARLY_ANSWER_REREAD_DELAY_SECS: f64 = 0.1;

    pub fn new() -> Self {
        Self {
            next_generation: 1,
            ..Self::default()
        }
    }

    pub fn current(&self) -> Option<FocusIntent> {
        self.current
    }

    pub fn request(&mut self, wid: WindowId, pid: Pid, now_secs: f64) -> FocusGeneration {
        if self.next_generation == 0 {
            self.next_generation = 1;
        }
        let generation = FocusGeneration(self.next_generation);
        self.next_generation += 1;
        let intent = FocusIntent {
            generation,
            wid,
            pid,
            at_secs: now_secs,
        };
        self.current = Some(intent);
        self.awaited = Some(intent);
        self.repaired_at = None;
        generation
    }

    pub fn heard_back(&mut self, pid: Pid) {
        if self.awaited.is_some_and(|intent| intent.pid == pid) {
            self.awaited = None;
        }
    }

    pub fn awaited_answer(&self, now_secs: f64) -> Option<FocusIntent> {
        let awaited = self.awaited?;
        if now_secs - awaited.at_secs <= Self::REPAIR_HORIZON_SECS {
            Some(awaited)
        } else {
            None
        }
    }

    pub fn answered_too_early(
        &self,
        pid: Pid,
        wid: Option<WindowId>,
        attempt: usize,
        now_secs: f64,
    ) -> bool {
        let Some(wid) = wid else {
            return false;
        };
        if attempt >= Self::EARLY_ANSWER_REREADS {
            return false;
        }
        let Some(awaited) = self.awaited_answer(now_secs) else {
            return false;
        };
        awaited.pid == pid && awaited.wid != wid
    }

    pub fn supersede(&mut self) {
        self.current = None;
        self.awaited = None;
        self.repaired_at = None;
    }

    pub fn may_proceed(&self, generation: FocusGeneration) -> bool {
        self.current.is_some_and(|c| c.generation == generation)
    }

    pub fn note_reordered(&mut self, generation: FocusGeneration, now_secs: f64) {
        self.reordered_at.insert(generation, now_secs);
    }

    pub fn finish(
        &mut self,
        generation: FocusGeneration,
        wid: WindowId,
        now_secs: f64,
    ) -> Option<FocusIntent> {
        let touched_at = self.reordered_at.remove(&generation)?;
        let current = self.current?;
        if current.generation == generation || current.wid == wid {
            return None;
        }
        if now_secs - current.at_secs > Self::REPAIR_HORIZON_SECS {
            return None;
        }
        if touched_at <= self.repaired_at.unwrap_or(f64::NEG_INFINITY) {
            return None;
        }
        self.repaired_at = Some(now_secs);
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: &str, visible: bool) -> SelectionWindow {
        SelectionWindow {
            id: id.to_string(),
            cg_window_id: None,
            visible,
            row_index: Some(0),
            last_focus_order: 0,
            is_minimized: false,
            is_windowless_app: false,
            appeared_after_summon: false,
        }
    }

    #[test]
    fn default_pick_skips_current_window_and_newcomers_that_lengthened_list() {
        let mut a = win("new", true);
        a.appeared_after_summon = true;
        let list = vec![a, win("cur", true), win("prev", true)];
        let idx = SelectionResolver::default_pick_index_as_of_summon(&list, 2, true);
        assert_eq!(idx, Some(2));
    }

    #[test]
    fn default_pick_does_not_step_over_front_when_current_window_is_filtered_out() {
        let list = vec![win("prev", true), win("older", true)];
        let idx = SelectionResolver::default_pick_index_as_of_summon(&list, 2, false);
        assert_eq!(idx, Some(0));
    }

    #[test]
    fn removal_fallback_prefers_hidden_tab_sibling_then_neighbors() {
        let list = vec![win("before", true), win("target", true), win("tab2", false), win("after", true)];
        let fb = SelectionResolver::removal_fallback(&list, "target", &["tab2".to_string()]).unwrap();
        assert_eq!(fb.candidates, vec!["tab2", "after", "before"]);
        let next_list = vec![win("before", true), win("tab2", true), win("after", true)];
        let decision = SelectionResolver::decide(&SelectionInputs {
            list: &next_list,
            selected_index: 1,
            selected_target: Some("target"),
            use_last_focused_rule: false,
            visible_count_at_summon: 3,
            user_picked_selection: true,
            restore_default_on_search_clear: false,
            best_match_on_search_change: false,
            current_window_is_drawn: true,
            previous_window_while_confirming: None,
            removal_fallback: Some(&fb),
        });
        assert_eq!(decision, SelectionDecision::SelectAt(1));
    }

    #[test]
    fn focus_intent_policy_repairs_stale_reorder_once_within_horizon() {
        let mut p = FocusIntentPolicy::new();
        let g1 = p.request(10, 100, 1.0);
        p.note_reordered(g1, 1.1);
        let g2 = p.request(20, 200, 1.2);
        assert!(!p.may_proceed(g1));
        assert!(p.may_proceed(g2));
        let repair = p.finish(g1, 10, 1.3).unwrap();
        assert_eq!(repair.generation, g2);
        assert_eq!(p.finish(g2, 20, 1.4), None);
    }

    #[test]
    fn cycle_wraps_unless_key_repeat_disallows_it() {
        let list = vec![win("a", true), win("b", true)];
        assert_eq!(
            SelectionResolver::cycle_selected_window_index(&list, 1, 1, true, false),
            Some(0)
        );
        assert_eq!(
            SelectionResolver::cycle_selected_window_index(&list, 1, 1, true, true),
            None
        );
    }
}
