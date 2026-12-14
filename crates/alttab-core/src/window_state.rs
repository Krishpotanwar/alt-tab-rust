use crate::tab_groups::{TabGroupResolver, TabWindow};
use crate::types::{
    AttentionWriteSource, Pid, Point, Size, SpaceId, TabGroupToken, Timestamp, WindowId,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowTrackingSource {
    Accessibility,
    Native,
    AttentionCandidate,
}

/// Canonical test-constructible data record of a window consumed by pure kernels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowState {
    pub id: String,
    pub is_phantom: bool,
    pub is_windowless_app: bool,
    pub is_fullscreen: bool,
    pub is_minimized: bool,
    pub is_tabbed: bool,
    pub is_held_visible_for_tab: bool,
    pub is_on_all_spaces: bool,
    pub space_ids: Vec<SpaceId>,
    pub space_indexes: Vec<usize>,
    pub last_focus_order: usize,
    pub creation_order: usize,
    pub title: String,
    pub is_main_window: bool,
    pub tracking_source: WindowTrackingSource,
}

impl WindowState {
    pub fn test_default(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            is_phantom: false,
            is_windowless_app: false,
            is_fullscreen: false,
            is_minimized: false,
            is_tabbed: false,
            is_held_visible_for_tab: false,
            is_on_all_spaces: false,
            space_ids: vec![1],
            space_indexes: vec![1],
            last_focus_order: 0,
            creation_order: 0,
            title: String::new(),
            is_main_window: false,
            tracking_source: WindowTrackingSource::Accessibility,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationState {
    pub pid: Pid,
    pub bundle_identifier: Option<String>,
    pub localized_name: Option<String>,
    pub is_hidden: bool,
}

impl ApplicationState {
    pub fn test_default(pid: Pid) -> Self {
        Self {
            pid,
            bundle_identifier: Some("com.example.App".to_string()),
            localized_name: Some("Example".to_string()),
            is_hidden: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowLifecycleState {
    Unverified,
    Alive,
    AxElementEnded,
    ReplacementPending,
    SurfaceEnded,
    ConfirmedClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxElementEndAvailability {
    FoundReplacement,
    Absent,
    NoAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxElementEndVerdict {
    ReplacementFound,
    Inconclusive,
    ConfirmedClosed,
}

pub enum AxElementEndPolicy {}

impl AxElementEndPolicy {
    pub fn decide(
        ax: AxElementEndAvailability,
        surface_present: bool,
        is_tabbed: bool,
        group_shrank: bool,
        group_gone: bool,
        ax_query_covers_window: bool,
        app_hidden: bool,
    ) -> AxElementEndVerdict {
        if ax == AxElementEndAvailability::FoundReplacement {
            return AxElementEndVerdict::ReplacementFound;
        }
        if !surface_present {
            return AxElementEndVerdict::ConfirmedClosed;
        }
        if ax == AxElementEndAvailability::NoAnswer || app_hidden {
            return AxElementEndVerdict::Inconclusive;
        }
        if is_tabbed {
            return if group_shrank || group_gone {
                AxElementEndVerdict::ConfirmedClosed
            } else {
                AxElementEndVerdict::Inconclusive
            };
        }
        if !ax_query_covers_window {
            return AxElementEndVerdict::Inconclusive;
        }
        AxElementEndVerdict::ConfirmedClosed
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TabGroupObservation {
    #[default]
    Unknown,
    Standalone,
    Group {
        titles: Vec<String>,
        token: Option<TabGroupToken>,
    },
}

impl TabGroupObservation {
    pub fn titles(&self) -> Option<&[String]> {
        match self {
            Self::Group { titles, .. } => Some(titles),
            _ => None,
        }
    }

    pub fn token(&self) -> Option<TabGroupToken> {
        match self {
            Self::Group { token, .. } => *token,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SpaceMembershipObservation {
    #[default]
    Unavailable,
    Known(Vec<SpaceId>),
}

impl SpaceMembershipObservation {
    pub fn space_ids(&self) -> Option<&[SpaceId]> {
        match self {
            Self::Known(ids) => Some(ids),
            Self::Unavailable => None,
        }
    }
}

/// Pure reducer record for a tracked window.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedWindow {
    pub id: String,
    pub wid: Option<WindowId>,
    pub pid: Pid,
    pub title: String,
    pub size: Option<Size>,
    pub position: Option<Point>,
    pub space_ids: Vec<SpaceId>,
    pub space_indexes: Vec<usize>,
    pub is_on_all_spaces: bool,
    pub space_is_borrowed: bool,
    pub is_fullscreen: bool,
    pub is_fullscreen_mirrored: bool,
    pub is_minimized: bool,
    pub is_main_window: bool,
    pub is_windowless_app: bool,
    pub cgs_phantom_latch: bool,
    pub is_ordered_in: bool,
    pub alpha: f32,
    pub last_left_space_id: Option<SpaceId>,
    pub replaced_by_wid: Option<WindowId>,
    pub replaced_wid: Option<WindowId>,
    pub tab_count: usize,
    pub tab_group_observation: TabGroupObservation,
    pub untracked_tab_titles: Vec<String>,
    pub space_membership_observation: SpaceMembershipObservation,
    pub focused_at: Timestamp,
    pub last_focus_order: usize,
    pub creation_order: usize,
    pub has_thumbnail: bool,
    pub lifecycle: WindowLifecycleState,
}

impl TrackedWindow {
    pub fn new(wid: Option<WindowId>, pid: Pid) -> Self {
        let id = wid
            .map(|w| format!("wid-{w}"))
            .unwrap_or_else(|| format!("pid-{pid}"));
        Self {
            id,
            wid,
            pid,
            title: String::new(),
            size: None,
            position: None,
            space_ids: vec![],
            space_indexes: vec![],
            is_on_all_spaces: false,
            space_is_borrowed: false,
            is_fullscreen: false,
            is_fullscreen_mirrored: false,
            is_minimized: false,
            is_main_window: false,
            is_windowless_app: wid.is_none(),
            cgs_phantom_latch: false,
            is_ordered_in: false,
            alpha: 1.0,
            last_left_space_id: None,
            replaced_by_wid: None,
            replaced_wid: None,
            tab_count: 0,
            tab_group_observation: TabGroupObservation::Unknown,
            untracked_tab_titles: vec![],
            space_membership_observation: SpaceMembershipObservation::Unavailable,
            focused_at: 0.0,
            last_focus_order: 0,
            creation_order: 0,
            has_thumbnail: false,
            lifecycle: WindowLifecycleState::Alive,
        }
    }

    pub fn stored_window_state(&self) -> WindowState {
        WindowState {
            id: self.id.clone(),
            is_phantom: self.cgs_phantom_latch,
            is_windowless_app: self.is_windowless_app,
            is_fullscreen: self.is_fullscreen,
            is_minimized: self.is_minimized,
            is_tabbed: false,
            is_held_visible_for_tab: false,
            is_on_all_spaces: self.is_on_all_spaces,
            space_ids: self.space_ids.clone(),
            space_indexes: self.space_indexes.clone(),
            last_focus_order: self.last_focus_order,
            creation_order: self.creation_order,
            title: self.title.clone(),
            is_main_window: self.is_main_window,
            tracking_source: WindowTrackingSource::Accessibility,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedApp {
    pub state: ApplicationState,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabGroupMutation {
    pub changed: bool,
    pub ungrouped_wids: Vec<WindowId>,
    pub logs: Vec<String>,
}

/// Pure tab-group registry: each wid belongs to at most one group, a group has >= 2 members
/// and exactly one representative, and `is_tabbed = member && !representative`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabGroupsTable {
    pub members_by_group: HashMap<usize, Vec<WindowId>>,
    pub group_by_wid: HashMap<WindowId, usize>,
    pub representative_by_group: HashMap<usize, WindowId>,
    pub next_group_id: usize,
    pub token_by_wid: HashMap<WindowId, TabGroupToken>,
}

impl Default for TabGroupsTable {
    fn default() -> Self {
        Self {
            members_by_group: HashMap::new(),
            group_by_wid: HashMap::new(),
            representative_by_group: HashMap::new(),
            next_group_id: 1,
            token_by_wid: HashMap::new(),
        }
    }
}

impl TabGroupsTable {
    pub fn group_id(&self, wid: WindowId) -> Option<usize> {
        self.group_by_wid.get(&wid).copied()
    }

    pub fn record_token(&mut self, token: Option<TabGroupToken>, wid: WindowId) {
        if let Some(t) = token {
            self.token_by_wid.insert(wid, t);
        }
    }

    pub fn sibling_wids(&self, wid: WindowId) -> Option<&[WindowId]> {
        let gid = self.group_by_wid.get(&wid)?;
        let members = self.members_by_group.get(gid)?;
        if members.len() > 1 {
            Some(members.as_slice())
        } else {
            None
        }
    }

    pub fn is_tabbed(&self, wid: WindowId) -> bool {
        match self.group_by_wid.get(&wid) {
            Some(gid) => self.representative_by_group.get(gid) != Some(&wid),
            None => false,
        }
    }

    pub fn has_screen_claim<F>(&self, gid: usize, mut member_has_claim: F) -> bool
    where
        F: FnMut(WindowId) -> bool,
    {
        self.members_by_group
            .get(&gid)
            .is_some_and(|m| m.iter().any(|&wid| member_has_claim(wid)))
    }

    pub fn form<F>(
        &mut self,
        wids: &[WindowId],
        representative: WindowId,
        reason: &str,
        rep_picker: &F,
    ) -> TabGroupMutation
    where
        F: Fn(&[WindowId], &TabGroupsTable) -> Option<WindowId>,
    {
        let mut members = Vec::new();
        for &w in wids {
            if !members.contains(&w) {
                members.push(w);
            }
        }
        if members.len() <= 1 || !members.contains(&representative) {
            return TabGroupMutation::default();
        }
        if let Some(&gid) = self.group_by_wid.get(&representative)
            && let Some(existing) = self.members_by_group.get(&gid)
        {
            let sa: HashSet<WindowId> = existing.iter().copied().collect();
            let sb: HashSet<WindowId> = members.iter().copied().collect();
            if sa == sb {
                self.members_by_group.insert(gid, members);
                return self.set_representative(representative, reason);
            }
        }
        let mut result = TabGroupMutation {
            changed: true,
            ..Default::default()
        };
        let mut old_gids: Vec<usize> = members
            .iter()
            .filter_map(|w| self.group_by_wid.get(w).copied())
            .collect();
        old_gids.sort_unstable();
        old_gids.dedup();
        let gid = self.next_group_id;
        self.next_group_id += 1;
        for &w in &members {
            self.group_by_wid.insert(w, gid);
        }
        self.members_by_group.insert(gid, members.clone());
        self.representative_by_group.insert(gid, representative);
        for old in old_gids {
            self.shrink_after_detach(
                old,
                &format!("{reason}->g{gid}"),
                rep_picker,
                &mut result,
            );
        }
        result.logs.push(format!(
            "group form g{gid} rep=#{representative} members={members:?} reason={reason}"
        ));
        result
    }

    pub fn remove<F>(
        &mut self,
        wid: WindowId,
        reason: &str,
        rep_picker: &F,
    ) -> TabGroupMutation
    where
        F: Fn(&[WindowId], &TabGroupsTable) -> Option<WindowId>,
    {
        let Some(gid) = self.group_by_wid.remove(&wid) else {
            return TabGroupMutation::default();
        };
        self.token_by_wid.remove(&wid);
        let mut result = TabGroupMutation {
            changed: true,
            ungrouped_wids: vec![wid],
            logs: Vec::new(),
        };
        self.shrink_after_detach(gid, &format!("{reason} -#{wid}"), rep_picker, &mut result);
        result
    }

    pub fn set_representative(&mut self, wid: WindowId, reason: &str) -> TabGroupMutation {
        let Some(&gid) = self.group_by_wid.get(&wid) else {
            return TabGroupMutation::default();
        };
        if self.representative_by_group.get(&gid) == Some(&wid) {
            return TabGroupMutation::default();
        }
        self.representative_by_group.insert(gid, wid);
        TabGroupMutation {
            changed: true,
            ungrouped_wids: Vec::new(),
            logs: vec![format!("group rep g{gid} rep=#{wid} reason={reason}")],
        }
    }

    fn shrink_after_detach<F>(
        &mut self,
        gid: usize,
        reason: &str,
        rep_picker: &F,
        result: &mut TabGroupMutation,
    ) where
        F: Fn(&[WindowId], &TabGroupsTable) -> Option<WindowId>,
    {
        let remaining: Vec<WindowId> = self
            .members_by_group
            .get(&gid)
            .map(|m| {
                m.iter()
                    .copied()
                    .filter(|w| self.group_by_wid.get(w) == Some(&gid))
                    .collect()
            })
            .unwrap_or_default();
        if remaining.len() <= 1 {
            for w in remaining {
                self.group_by_wid.remove(&w);
                self.token_by_wid.remove(&w);
                result.ungrouped_wids.push(w);
            }
            self.members_by_group.remove(&gid);
            self.representative_by_group.remove(&gid);
            result
                .logs
                .push(format!("group dissolve g{gid} reason={reason}"));
        } else {
            self.members_by_group.insert(gid, remaining.clone());
            let current_rep = self.representative_by_group.get(&gid).copied().unwrap_or(0);
            if !remaining.contains(&current_rep) {
                let picked = rep_picker(&remaining, self).unwrap_or(remaining[0]);
                self.representative_by_group.insert(gid, picked);
            }
            let rep = self.representative_by_group.get(&gid).copied().unwrap_or(0);
            result.logs.push(format!(
                "group shrink g{gid} members={remaining:?} rep=#{rep} reason={reason}"
            ));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusPromotion {
    Asserted,
    Circumstantial { at: Timestamp, frontmost_pid: Pid },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceHandoverHalf {
    pub wid: WindowId,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingHandoverEdge {
    pub partner_wid: WindowId,
    pub pending_side_joined: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CarriedState {
    pub move_discovery_at: HashMap<WindowId, Timestamp>,
    pub off_screen: HashSet<WindowId>,
    pub transparent_rereads: HashMap<WindowId, usize>,
    pub last_window_created_at: Timestamp,
    pub last_window_created_wid: Option<WindowId>,
    pub last_untracked_space_join_wid: Option<WindowId>,
    pub last_untracked_space_join_at: Timestamp,
    pub last_untracked_visible_space_join_at: Timestamp,
    pub last_untracked_visible_space_join_wid: Option<WindowId>,
    pub pending_group_inheritance: HashMap<WindowId, Vec<WindowId>>,
    pub untracked_joined_space: HashMap<WindowId, SpaceId>,
    pub last_space_join: HashMap<SpaceId, SpaceHandoverHalf>,
    pub last_space_leave: HashMap<SpaceId, SpaceHandoverHalf>,
    pub pending_handover_edge: HashMap<WindowId, PendingHandoverEdge>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackedWindowState {
    pub windows: Vec<TrackedWindow>,
    pub apps: HashMap<Pid, TrackedApp>,
    pub groups: TabGroupsTable,
    pub held: HashSet<WindowId>,
    pub recently_created: HashSet<WindowId>,
    pub pending_space_removal: HashMap<WindowId, SpaceId>,
    pub pending_focus_promotion: HashMap<WindowId, FocusPromotion>,
    pub now: Timestamp,
    pub carried: CarriedState,
    pub visible_spaces: Vec<SpaceId>,
    pub current_space_id: SpaceId,
    pub space_index_by_id: HashMap<SpaceId, usize>,
    pub frontmost_pid: Option<Pid>,
}

impl TrackedWindowState {
    pub fn window(&self, wid: WindowId) -> Option<&TrackedWindow> {
        self.windows.iter().find(|w| w.wid == Some(wid))
    }

    pub fn window_index(&self, wid: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.wid == Some(wid))
    }

    pub fn app_state(&self, pid: Pid) -> ApplicationState {
        self.apps
            .get(&pid)
            .map(|a| a.state.clone())
            .unwrap_or_else(|| ApplicationState {
                pid,
                bundle_identifier: None,
                localized_name: None,
                is_hidden: false,
            })
    }

    pub fn is_tabbed(&self, w: &TrackedWindow) -> bool {
        w.wid.is_some_and(|wid| self.groups.is_tabbed(wid))
    }

    pub fn is_phantom(&self, w: &TrackedWindow) -> bool {
        if let Some(wid) = w.wid {
            if self.held.contains(&wid) {
                return false;
            }
            if let Some(gid) = self.groups.group_id(wid)
                && self.groups.has_screen_claim(gid, |m| {
                    self.window(m).is_some_and(|mw| !mw.space_ids.is_empty())
                        || self.held.contains(&m)
                })
            {
                return false;
            }
        }
        crate::phantom::PhantomWindowDetector::sync_verdict(
            &w.stored_window_state(),
            &self.app_state(w.pid),
            w.is_ordered_in,
            w.alpha,
        )
    }

    pub fn tab_window(&self, w: &TrackedWindow) -> TabWindow {
        self.tab_window_in(w, &self.groups)
    }

    pub fn tab_window_in(&self, w: &TrackedWindow, table: &TabGroupsTable) -> TabWindow {
        let wid = w.wid.unwrap_or(0);
        TabWindow {
            pid: w.pid,
            wid,
            size: w.size,
            position: w.position,
            space_ids: w.space_ids.clone(),
            title: w.title.clone(),
            is_tabbed: table.is_tabbed(wid),
            is_fullscreen: w.is_fullscreen && !w.is_fullscreen_mirrored,
            is_minimized: w.is_minimized,
            tabbed_sibling_wids: table.sibling_wids(wid).map(|s| s.to_vec()),
            is_held: self.held.contains(&wid),
            space_is_borrowed: w.space_is_borrowed,
            is_ordered_in: w.is_ordered_in,
            last_focus_order: w.last_focus_order,
            last_left_space_id: w.last_left_space_id,
            replaced_by_wid: w.replaced_by_wid,
            replaced_wid: w.replaced_wid,
            tab_count: w.tab_count,
            tab_group_token: table.token_by_wid.get(&wid).copied(),
        }
    }

    pub fn window_state(&self, w: &TrackedWindow) -> WindowState {
        let mut s = w.stored_window_state();
        s.is_tabbed = self.is_tabbed(w);
        s.is_phantom = self.is_phantom(w);
        s
    }

    pub fn form_group(
        &mut self,
        wids: &[WindowId],
        representative: WindowId,
        reason: &str,
    ) -> (bool, Vec<String>) {
        let mut table = self.groups.clone();
        let windows_snap = &self.windows;
        let held_snap = &self.held;
        let rep_picker = |remaining: &[WindowId], tbl: &TabGroupsTable| -> Option<WindowId> {
            let snaps: Vec<TabWindow> = remaining
                .iter()
                .filter_map(|&wid| windows_snap.iter().find(|w| w.wid == Some(wid)))
                .map(|w| {
                    let wid = w.wid.unwrap_or(0);
                    TabWindow {
                        pid: w.pid,
                        wid,
                        size: w.size,
                        position: w.position,
                        space_ids: w.space_ids.clone(),
                        title: w.title.clone(),
                        is_tabbed: tbl.is_tabbed(wid),
                        is_fullscreen: w.is_fullscreen && !w.is_fullscreen_mirrored,
                        is_minimized: w.is_minimized,
                        tabbed_sibling_wids: tbl.sibling_wids(wid).map(|s| s.to_vec()),
                        is_held: held_snap.contains(&wid),
                        space_is_borrowed: w.space_is_borrowed,
                        is_ordered_in: w.is_ordered_in,
                        last_focus_order: w.last_focus_order,
                        last_left_space_id: w.last_left_space_id,
                        replaced_by_wid: w.replaced_by_wid,
                        replaced_wid: w.replaced_wid,
                        tab_count: w.tab_count,
                        tab_group_token: tbl.token_by_wid.get(&wid).copied(),
                    }
                })
                .collect();
            TabGroupResolver::group_representative(&snaps)
        };
        let m = table.form(wids, representative, reason, &rep_picker);
        self.groups = table;
        (m.changed, m.logs)
    }

    pub fn remove_from_group(&mut self, wid: WindowId, reason: &str) -> Vec<String> {
        let mut table = self.groups.clone();
        let windows_snap = &self.windows;
        let held_snap = &self.held;
        let rep_picker = |remaining: &[WindowId], tbl: &TabGroupsTable| -> Option<WindowId> {
            let snaps: Vec<TabWindow> = remaining
                .iter()
                .filter_map(|&wid| windows_snap.iter().find(|w| w.wid == Some(wid)))
                .map(|w| {
                    let wid = w.wid.unwrap_or(0);
                    TabWindow {
                        pid: w.pid,
                        wid,
                        size: w.size,
                        position: w.position,
                        space_ids: w.space_ids.clone(),
                        title: w.title.clone(),
                        is_tabbed: tbl.is_tabbed(wid),
                        is_fullscreen: w.is_fullscreen && !w.is_fullscreen_mirrored,
                        is_minimized: w.is_minimized,
                        tabbed_sibling_wids: tbl.sibling_wids(wid).map(|s| s.to_vec()),
                        is_held: held_snap.contains(&wid),
                        space_is_borrowed: w.space_is_borrowed,
                        is_ordered_in: w.is_ordered_in,
                        last_focus_order: w.last_focus_order,
                        last_left_space_id: w.last_left_space_id,
                        replaced_by_wid: w.replaced_by_wid,
                        replaced_wid: w.replaced_wid,
                        tab_count: w.tab_count,
                        tab_group_token: tbl.token_by_wid.get(&wid).copied(),
                    }
                })
                .collect();
            TabGroupResolver::group_representative(&snaps)
        };
        let m = table.remove(wid, reason, &rep_picker);
        self.groups = table;
        m.logs
    }

    pub fn set_group_representative(
        &mut self,
        wid: WindowId,
        reason: &str,
    ) -> (bool, Vec<String>) {
        let m = self.groups.set_representative(wid, reason);
        (m.changed, m.logs)
    }

    pub fn mru_front_wid(&self) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|w| w.last_focus_order == 0)
            .and_then(|w| w.wid)
    }

    pub fn note_windowless_focus(&mut self, pid: Pid, at: Timestamp) -> Option<Vec<WindowId>> {
        let i = self
            .windows
            .iter()
            .position(|w| w.pid == pid && w.is_windowless_app)?;
        if self
            .windows
            .iter()
            .any(|w| w.pid == pid && !w.is_windowless_app && !self.is_phantom(w))
        {
            return None;
        }
        self.windows[i].focused_at = self.windows[i].focused_at.max(at);
        Some(self.recompute_focus_ranks(None))
    }

    pub fn note_focus(&mut self, wid: WindowId, at: Timestamp) -> Vec<WindowId> {
        let Some(fi) = self.window_index(wid) else {
            return vec![wid];
        };
        if at < self.windows[fi].focused_at {
            return vec![wid];
        }
        self.windows[fi].focused_at = at;
        let mut out = vec![wid];
        out.extend(
            self.recompute_focus_ranks(Some(wid))
                .into_iter()
                .filter(|&w| w != wid),
        );
        out
    }

    pub fn recompute_focus_ranks(&mut self, preferring: Option<WindowId>) -> Vec<WindowId> {
        let mut indices: Vec<usize> = (0..self.windows.len()).collect();
        indices.sort_by(|&a, &b| {
            let wa = &self.windows[a];
            let wb = &self.windows[b];
            if (wa.focused_at - wb.focused_at).abs() > f64::EPSILON {
                return wb
                    .focused_at
                    .partial_cmp(&wa.focused_at)
                    .unwrap_or(std::cmp::Ordering::Equal);
            }
            if let Some(pref) = preferring
                && (wa.wid == Some(pref) || wb.wid == Some(pref))
            {
                return if wa.wid == Some(pref) {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            wa.last_focus_order.cmp(&wb.last_focus_order)
        });
        let mut changed = Vec::new();
        for (rank, idx) in indices.into_iter().enumerate() {
            if self.windows[idx].last_focus_order != rank {
                self.windows[idx].last_focus_order = rank;
                if let Some(wid) = self.windows[idx].wid {
                    changed.push(wid);
                }
            }
        }
        changed
    }

    pub fn seed_focus_order_from_z_order(&mut self, wids_top_first: &[WindowId]) -> Vec<WindowId> {
        let before: Vec<usize> = self.windows.iter().map(|w| w.last_focus_order).collect();
        let mut z_order: HashMap<WindowId, usize> = HashMap::new();
        for (i, &wid) in wids_top_first.iter().enumerate() {
            z_order.insert(wid, i);
        }
        let mut ordered: Vec<usize> = (0..self.windows.len()).collect();
        ordered.sort_by(|&i, &j| {
            let si = self.windows[i]
                .wid
                .and_then(|w| z_order.get(&w).copied())
                .unwrap_or(usize::MAX);
            let sj = self.windows[j]
                .wid
                .and_then(|w| z_order.get(&w).copied())
                .unwrap_or(usize::MAX);
            si.cmp(&sj)
                .then_with(|| self.windows[i].last_focus_order.cmp(&self.windows[j].last_focus_order))
        });
        for (i, idx) in ordered.into_iter().enumerate() {
            self.windows[idx].last_focus_order = i;
        }
        let _ = self.recompute_focus_ranks(None);
        (0..self.windows.len())
            .filter(|&i| before[i] != self.windows[i].last_focus_order)
            .filter_map(|i| self.windows[i].wid)
            .collect()
    }

    pub fn mru_bump_log(&self, wid: WindowId, source: AttentionWriteSource) -> String {
        let w = self.window(wid);
        let by = match source {
            AttentionWriteSource::AttentionReducer => "attention",
            AttentionWriteSource::StructuralRepair => "repair",
        };
        let app_name = w
            .and_then(|win| self.apps.get(&win.pid))
            .and_then(|a| a.state.localized_name.as_deref())
            .unwrap_or("?");
        format!(
            "mru bump #{wid} {app_name} by={by} from={} sp{:?}",
            w.map(|win| win.last_focus_order).unwrap_or(0),
            w.map(|win| win.space_ids.as_slice()).unwrap_or(&[])
        )
    }

    pub fn removal_log(&self, wid: WindowId, reason: &str) -> String {
        let w = self.window(wid);
        let app_name = w
            .and_then(|win| self.apps.get(&win.pid))
            .and_then(|a| a.state.localized_name.as_deref())
            .unwrap_or("?");
        format!(
            "remove #{wid} {app_name} reason={reason} mru={} sp{:?} tabbed={} held={} title='{}'",
            w.map(|win| win.last_focus_order as isize).unwrap_or(-1),
            w.map(|win| win.space_ids.as_slice()).unwrap_or(&[]),
            w.is_some_and(|win| self.is_tabbed(win)),
            self.held.contains(&wid),
            w.map(|win| win.title.as_str()).unwrap_or("")
        )
    }

    pub fn active_tab_sibling(&self, w: &TrackedWindow) -> Option<&TrackedWindow> {
        let wid = w.wid?;
        let sibling_wids = self.groups.sibling_wids(wid)?;
        self.windows.iter().find(|s| {
            s.id != w.id
                && !self.is_tabbed(s)
                && s.wid.is_some_and(|sw| sibling_wids.contains(&sw))
        })
    }

    pub fn apply_window_spaces(&mut self, wid: WindowId, queried: &[SpaceId]) -> (bool, bool) {
        let Some(i) = self.window_index(wid) else {
            return (false, false);
        };
        let before = self.windows[i].space_ids.clone();
        let was_empty = before.is_empty();
        let was_phantom = self.is_phantom(&self.windows[i]);
        self.windows[i].space_membership_observation =
            SpaceMembershipObservation::Known(queried.to_vec());
        let mut ids = queried.to_vec();
        let mut borrowed = false;
        if ids.is_empty()
            && let Some(active) = self.active_tab_sibling(&self.windows[i])
        {
            ids = active.space_ids.clone();
            borrowed = !ids.is_empty();
        }
        self.windows[i].space_is_borrowed = borrowed;
        self.windows[i].space_ids = ids.clone();
        self.windows[i].space_indexes = ids
            .iter()
            .filter_map(|sid| self.space_index_by_id.get(sid).copied())
            .collect();
        self.windows[i].is_on_all_spaces = ids.len() > 1;
        if was_empty && !ids.is_empty() {
            self.windows[i].cgs_phantom_latch = false;
        }
        let unphantomed = was_phantom
            && !self.is_phantom(&self.windows[i])
            && !self.windows[i].is_windowless_app;
        (self.windows[i].space_ids != before, unphantomed)
    }

    pub fn apply_space_membership_delta(
        &mut self,
        wid: WindowId,
        space_id: SpaceId,
        added: bool,
    ) -> (bool, bool) {
        let Some(i) = self.window_index(wid) else {
            return (false, false);
        };
        let was_empty = self.windows[i].space_ids.is_empty();
        let was_phantom = self.is_phantom(&self.windows[i]);
        let mut ids = if self.windows[i].space_is_borrowed {
            Vec::new()
        } else {
            self.windows[i].space_ids.clone()
        };
        if added {
            if ids.contains(&space_id) {
                return (false, false);
            }
            ids.push(space_id);
        } else {
            let Some(pos) = ids.iter().position(|&s| s == space_id) else {
                return (false, false);
            };
            ids.remove(pos);
        }
        self.windows[i].space_ids = ids.clone();
        self.windows[i].space_membership_observation =
            SpaceMembershipObservation::Known(ids.clone());
        self.windows[i].space_indexes = ids
            .iter()
            .filter_map(|sid| self.space_index_by_id.get(sid).copied())
            .collect();
        self.windows[i].is_on_all_spaces = ids.len() > 1;
        self.windows[i].space_is_borrowed = false;
        if ids.is_empty() {
            self.windows[i].is_ordered_in = false;
        }
        if was_empty && !ids.is_empty() {
            self.windows[i].cgs_phantom_latch = false;
        }
        let unphantomed = was_phantom
            && !self.is_phantom(&self.windows[i])
            && !self.windows[i].is_windowless_app;
        (true, unphantomed)
    }

    pub fn clear_phantom_on_focus(&mut self, wid: WindowId) -> bool {
        let Some(i) = self.window_index(wid) else {
            return false;
        };
        let was_phantom = self.is_phantom(&self.windows[i]);
        self.windows[i].cgs_phantom_latch = false;
        was_phantom
            && !self.is_phantom(&self.windows[i])
            && !self.windows[i].is_windowless_app
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsWindowSnapshot {
    pub wid: WindowId,
    pub position: Point,
    pub size: Size,
    pub is_fullscreen: bool,
    pub is_visible: bool,
    pub is_minimized: bool,
    pub alpha: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReducerInput {
    WindowCreated {
        wid: WindowId,
        now: Timestamp,
        in_space_transition: bool,
    },
    WindowDestroyed {
        wid: WindowId,
    },
    WindowMovedOrResized {
        wid: WindowId,
        resized: bool,
        in_space_transition: bool,
    },
    WindowOrderedIn {
        wid: WindowId,
        now: Timestamp,
        in_space_transition: bool,
    },
    WindowOrderedOut {
        wid: WindowId,
        in_space_transition: bool,
    },
    WindowFocused {
        wid: WindowId,
        now: Timestamp,
    },
    SpaceMembershipChanged {
        wid: WindowId,
        space_id: SpaceId,
        added: bool,
        now: Timestamp,
        in_space_transition: bool,
    },
    SpaceTransitionStarted,
    SpaceChangeSettled,
    AppActivated {
        pid: Pid,
        now: Timestamp,
    },
    DiscoveryLanded {
        wid: WindowId,
        accepted: bool,
        newly_tracked: bool,
        adopted_as_inactive_tab: bool,
        space_membership: SpaceMembershipObservation,
        is_ordered_in: bool,
        tab_group: TabGroupObservation,
    },
    TitleAndTabsRead {
        wid: WindowId,
        tab_group: TabGroupObservation,
        reconcile_tabs: bool,
        changed_so_far: bool,
    },
    WindowServerStateRead {
        snapshots: Vec<WsWindowSnapshot>,
    },
    SpacesSynced {
        window_to_spaces: HashMap<WindowId, Vec<SpaceId>>,
        queried: HashSet<WindowId>,
        answered: HashSet<WindowId>,
        placed_by_window_server: HashSet<WindowId>,
        topology_changed: bool,
    },
    AxFocusedWindowRead {
        pid: Pid,
        wid: WindowId,
        via_activation_read: bool,
    },
    AxFocusedWindowReadFailed {
        pid: Pid,
    },
    LivenessConfirmedDead {
        wid: WindowId,
    },
    AxElementEnded {
        wid: WindowId,
    },
    AxElementReconciled {
        wid: WindowId,
        verdict: AxElementEndVerdict,
    },
    CgsWindowListsRead {
        visible: HashSet<WindowId>,
        all: HashSet<WindowId>,
        queried: HashSet<WindowId>,
    },
    ZOrderRead {
        wids_top_first: Vec<WindowId>,
    },
    AttentionCommitted {
        wid: WindowId,
        observed: WindowId,
        at: Timestamp,
    },
    HoldReleaseCheck {
        wid: WindowId,
        attempt: usize,
    },
    DragOutCheck {
        wid: WindowId,
        previous_rep_wid: WindowId,
        attempt: usize,
    },
    StandaloneTabCheck {
        wid: WindowId,
        sibling_wid: WindowId,
        attempt: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReducerEffect {
    DiscoverWindow { wid: WindowId },
    ProbeWindowLiveness(WindowId),
    ReadTitleAndTabs { wid: WindowId, read_tabs: bool },
    QueryWindowServerState { wids: Vec<WindowId> },
    QueryWindowServerStateLater { wids: Vec<WindowId> },
    DiscoverInactiveTabs { requester_wid: WindowId },
    ApplyFocus(WindowId),
    RefreshUi { wids: Vec<WindowId>, only_while_switcher_open: bool },
    RefreshUiImmediately { wids: Vec<WindowId> },
    RemoveWindow(WindowId),
    ReconcileAxElementEnd(WindowId),
    RetireSurface(WindowId),
    CopyThumbnail { from: WindowId, to: WindowId },
    DeferCaptureUntilRestoreEnds { wid: WindowId },
    ScheduleHoldReleaseCheck { wid: WindowId, attempt: usize },
    ScheduleDragOutCheck { wid: WindowId, previous_rep_wid: WindowId, attempt: usize },
    ScheduleStandaloneTabCheck { wid: WindowId, sibling_wid: WindowId, attempt: usize },
    RefreshSpacesTopology,
    RefreshSpacesTopologyAndSync,
    UpdateScreenId(WindowId),
    RemoveWindowlessPlaceholder { pid: Pid },
    AddWindowlessPlaceholder { pid: Pid },
    ReadFocusedWindowOnActivation { pid: Pid },
    CheckShortcutsForFocusedWindow,
    Log(String),
}

pub enum BruteForceWindowMatch {}

impl BruteForceWindowMatch {
    pub fn is_target_window_root(
        candidate_wid: Option<WindowId>,
        candidate_role: Option<&str>,
        target_wid: WindowId,
    ) -> bool {
        candidate_wid == Some(target_wid) && candidate_role == Some("AXWindow")
    }

    pub fn is_plausible_inactive_tab(
        candidate_wid: WindowId,
        candidate: crate::types::Rect,
        requester: Option<crate::types::Rect>,
        other_windows_of_app: &[(WindowId, crate::types::Rect)],
    ) -> bool {
        let Some(req) = requester else {
            return true;
        };
        if Self::same_position(candidate.origin, req.origin) {
            return true;
        }
        !other_windows_of_app
            .iter()
            .any(|&(wid, frame)| wid != candidate_wid && Self::same_position(candidate.origin, frame.origin))
    }

    fn same_position(a: Point, b: Point) -> bool {
        a.x.round() as i64 == b.x.round() as i64 && a.y.round() as i64 == b.y.round() as i64
    }
}
