use crate::types::{Pid, Point, Size, SpaceId, TabGroupToken, WindowId};
use std::collections::{BTreeSet, HashMap, HashSet};

pub type AxUiElementId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxChildrenTraversal {
    Complete,
    Stopped,
    ReadFailed,
    BudgetExceeded,
}

impl AxChildrenTraversal {
    pub const COMPLETE: Self = Self::Complete;
    pub const STOPPED: Self = Self::Stopped;
    pub const READ_FAILED: Self = Self::ReadFailed;
    pub const BUDGET_EXCEEDED: Self = Self::BudgetExceeded;
}

pub struct InactiveTabScanPolicy;

impl InactiveTabScanPolicy {
    pub const BUDGET_MS: f64 = 250.0;
}

/// Tracks missing tab titles while scanning inactive OS tabs by brute force so each duplicate title is adopted only once.
#[derive(Debug, Clone)]
pub struct MissingTabTitles {
    remaining: Vec<String>,
    pub adopted: usize,
}

impl MissingTabTitles {
    pub fn new(titles: Vec<String>) -> Self {
        Self {
            remaining: titles,
            adopted: 0,
        }
    }

    pub fn consider<F>(&mut self, title: &str, mut adopt_fn: F) -> bool
    where
        F: FnMut() -> bool,
    {
        let Some(pos) = self.remaining.iter().position(|t| t == title) else {
            return false;
        };
        if adopt_fn() {
            self.remaining.remove(pos);
            self.adopted += 1;
        }
        self.remaining.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabWindow {
    pub pid: Pid,
    pub wid: WindowId,
    pub size: Option<Size>,
    pub position: Option<Point>,
    pub space_ids: Vec<SpaceId>,
    pub title: String,
    pub is_tabbed: bool,
    pub is_fullscreen: bool,
    pub is_minimized: bool,
    pub tabbed_sibling_wids: Option<Vec<WindowId>>,
    pub is_held: bool,
    pub space_is_borrowed: bool,
    pub is_ordered_in: bool,
    pub last_focus_order: usize,
    pub last_left_space_id: Option<SpaceId>,
    pub replaced_by_wid: Option<WindowId>,
    pub replaced_wid: Option<WindowId>,
    pub tab_count: usize,
    pub tab_group_token: Option<TabGroupToken>,
}

impl TabWindow {
    pub fn test_default(pid: Pid, wid: WindowId) -> Self {
        Self {
            pid,
            wid,
            size: Some(Size::new(800.0, 600.0)),
            position: Some(Point::new(100.0, 100.0)),
            space_ids: vec![1],
            title: String::new(),
            is_tabbed: false,
            is_fullscreen: false,
            is_minimized: false,
            tabbed_sibling_wids: None,
            is_held: false,
            space_is_borrowed: false,
            is_ordered_in: false,
            last_focus_order: 0,
            last_left_space_id: None,
            replaced_by_wid: None,
            replaced_wid: None,
            tab_count: 0,
            tab_group_token: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryGroup {
    pub visible_wid: WindowId,
    pub background_wids: Vec<WindowId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiblingMatch {
    pub sibling_wids: Vec<WindowId>,
    pub matched_wids: Vec<WindowId>,
    pub untracked_titles: Vec<String>,
    pub to_untab_wids: Vec<WindowId>,
}

pub enum TabGroupResolver {}

impl TabGroupResolver {
    fn settled_space(window: &TabWindow) -> Option<SpaceId> {
        if window.space_ids.len() == 1 {
            window.space_ids.first().copied()
        } else {
            None
        }
    }

    fn spaces_spanned(windows: &[&TabWindow]) -> BTreeSet<SpaceId> {
        windows
            .iter()
            .filter_map(|w| Self::settled_space(w))
            .collect()
    }

    fn space_is_our_annotation(window: &TabWindow) -> bool {
        window.is_held || window.space_is_borrowed
    }

    fn has_genuine_space(window: &TabWindow) -> bool {
        !window.space_ids.is_empty() && !Self::space_is_our_annotation(window)
    }

    fn genuine_settled_space(window: &TabWindow) -> Option<SpaceId> {
        if Self::space_is_our_annotation(window) {
            None
        } else {
            Self::settled_space(window)
        }
    }

    pub fn geometry_groups(
        windows: &[TabWindow],
        newly_discovered: Option<WindowId>,
    ) -> Vec<GeometryGroup> {
        let candidates: Vec<&TabWindow> = windows
            .iter()
            .filter(|w| !w.is_minimized && w.size.is_some())
            .collect();
        if candidates.len() <= 1 {
            return Vec::new();
        }
        let mut by_size: HashMap<String, Vec<&TabWindow>> = HashMap::new();
        for w in candidates {
            by_size.entry(Self::size_key(w)).or_default().push(w);
        }
        let mut clusters: Vec<Vec<&TabWindow>> = Vec::new();
        for c in by_size.into_values() {
            clusters.extend(Self::frame_partitions(c));
        }
        let mut groups = Vec::new();
        for cluster in clusters {
            if cluster.len() <= 1 {
                continue;
            }
            let spaces = Self::spaces_spanned(&cluster);
            if cluster.iter().any(|w| w.is_fullscreen) && spaces.len() > 1 {
                for space in spaces {
                    let sub: Vec<&TabWindow> = cluster
                        .iter()
                        .copied()
                        .filter(|w| {
                            Self::settled_space(w) == Some(space)
                                || (w.space_ids.is_empty() && w.last_left_space_id == Some(space))
                        })
                        .collect();
                    if let Some(g) = Self::resolve_group(&sub, newly_discovered, true) {
                        groups.push(g);
                    }
                }
                continue;
            }
            let fold_every = cluster.iter().any(|w| w.is_fullscreen) && spaces.len() == 1;
            if let Some(g) = Self::resolve_group(&cluster, newly_discovered, fold_every) {
                groups.push(g);
            }
        }
        groups.sort_by_key(|g| g.visible_wid);
        groups
    }

    fn frame_partitions(cluster: Vec<&TabWindow>) -> Vec<Vec<&TabWindow>> {
        if cluster.iter().any(|w| w.is_fullscreen)
            || Self::tab_count_accounts_for_every_member(&cluster)
        {
            return vec![cluster];
        }
        let mut by_pos: HashMap<String, Vec<&TabWindow>> = HashMap::new();
        for w in cluster {
            let key = match w.position {
                Some(p) => format!("{},{}", p.x.round() as i64, p.y.round() as i64),
                None => "-".to_string(),
            };
            by_pos.entry(key).or_default().push(w);
        }
        by_pos.into_values().collect()
    }

    fn tab_count_accounts_for_every_member(cluster: &[&TabWindow]) -> bool {
        let on_screen: Vec<&&TabWindow> = cluster
            .iter()
            .filter(|w| Self::has_genuine_space(w))
            .collect();
        if on_screen.len() != 1 || on_screen[0].tab_count != cluster.len() {
            return false;
        }
        if cluster
            .iter()
            .any(|w| Self::is_another_windows_active_tab(w, on_screen[0]))
        {
            return false;
        }
        let wids: HashSet<WindowId> = cluster.iter().map(|w| w.wid).collect();
        let mut groups: HashSet<BTreeSet<WindowId>> = HashSet::new();
        for member in cluster {
            let Some(links) = member.tabbed_sibling_wids.as_ref() else {
                continue;
            };
            let set: BTreeSet<WindowId> = links.iter().copied().collect();
            if !set.iter().all(|w| wids.contains(w)) {
                return false;
            }
            groups.insert(set);
        }
        groups.len() <= 1
    }

    fn is_another_windows_active_tab(member: &TabWindow, on_screen: &TabWindow) -> bool {
        if member.wid == on_screen.wid
            || member.tab_count == 0
            || member.tabbed_sibling_wids.is_some()
        {
            return false;
        }
        let (Some(mine), Some(theirs)) = (member.position, on_screen.position) else {
            return false;
        };
        !Self::same_position(mine, theirs)
    }

    fn same_position(a: Point, b: Point) -> bool {
        a.x.round() as i64 == b.x.round() as i64 && a.y.round() as i64 == b.y.round() as i64
    }

    fn resolve_group(
        members: &[&TabWindow],
        newly_discovered: Option<WindowId>,
        fold_every_member: bool,
    ) -> Option<GeometryGroup> {
        if members.len() <= 1 {
            return None;
        }
        let on_screen: Vec<&TabWindow> = members
            .iter()
            .copied()
            .filter(|w| !w.is_tabbed && !w.space_ids.is_empty())
            .collect();
        let visible = newly_discovered
            .and_then(|nd| {
                members
                    .iter()
                    .copied()
                    .find(|w| w.wid == nd && !w.is_tabbed)
            })
            .or_else(|| {
                on_screen
                    .iter()
                    .copied()
                    .find(|w| w.tabbed_sibling_wids.is_none() && Self::has_genuine_space(w))
            })
            .or_else(|| {
                on_screen
                    .iter()
                    .copied()
                    .find(|w| Self::has_genuine_space(w))
            })
            .or_else(|| on_screen.first().copied())?;

        let mut background: Vec<&TabWindow> = members
            .iter()
            .copied()
            .filter(|w| !Self::has_genuine_space(w) && !w.is_ordered_in && w.wid != visible.wid)
            .collect();

        if fold_every_member && visible.space_ids.len() <= 1 {
            let fold_space = members.iter().find_map(|m| Self::settled_space(m));
            for &m in members {
                if m.wid != visible.wid
                    && !background.iter().any(|b| b.wid == m.wid)
                    && (m.space_ids.is_empty()
                        || (fold_space.is_some() && Self::settled_space(m) == fold_space))
                    && !m.is_ordered_in
                    && !Self::is_split_view_partner(m, visible)
                {
                    background.push(m);
                }
            }
        }

        background.retain(|b| !Self::settled_on_another_windows_space(b, members, visible));
        background.retain(|b| !Self::belongs_to_the_window_that_replaced_it(b, members, visible));
        if Self::has_twin_on_another_space(visible, members) {
            background.retain(|b| b.tabbed_sibling_wids.is_some());
        }

        let visible_just_focused = !members
            .iter()
            .any(|m| m.last_focus_order < visible.last_focus_order);
        if !visible_just_focused {
            background.retain(|m| {
                if m.last_focus_order < visible.last_focus_order
                    && let (Some(mp), Some(vp)) = (m.position, visible.position)
                    && !Self::same_position(mp, vp)
                {
                    return false;
                }
                match m.tabbed_sibling_wids.as_ref() {
                    Some(links) if links.len() > 1 => links.contains(&visible.wid),
                    _ => true,
                }
            });
        }
        if background.is_empty() {
            return None;
        }
        let confirmed_the_old_way = visible.tabbed_sibling_wids.is_some()
            || background
                .iter()
                .any(|b| Self::is_orphaned_tab(b, members, visible))
            || members.iter().any(|m| m.is_fullscreen);
        if !confirmed_the_old_way && visible.tab_count <= 1 {
            return None;
        }
        if !confirmed_the_old_way && background.len() > visible.tab_count.saturating_sub(1) {
            return None;
        }
        Some(GeometryGroup {
            visible_wid: visible.wid,
            background_wids: background.into_iter().map(|b| b.wid).collect(),
        })
    }

    fn is_split_view_partner(m: &TabWindow, visible: &TabWindow) -> bool {
        if !Self::has_genuine_space(m) {
            return false;
        }
        let (Some(pm), Some(pv)) = (m.position, visible.position) else {
            return false;
        };
        !Self::same_position(pm, pv)
    }

    fn belongs_to_a_window_on_another_space(candidate: &TabWindow, active: &TabWindow) -> bool {
        if !candidate.is_tabbed {
            return false;
        }
        let Some(active_space) = Self::settled_space(active) else {
            return false;
        };
        if let Some(own) = Self::genuine_settled_space(candidate) {
            return own != active_space;
        }
        candidate
            .last_left_space_id
            .is_some_and(|left| left != active_space)
    }

    fn settled_on_another_windows_space(
        candidate: &TabWindow,
        members: &[&TabWindow],
        visible: &TabWindow,
    ) -> bool {
        if visible.space_ids.is_empty() {
            return false;
        }
        if let Some(left) = candidate.last_left_space_id
            && !visible.space_ids.contains(&left)
        {
            return true;
        }
        let Some(links) = candidate.tabbed_sibling_wids.as_ref() else {
            return false;
        };
        if links.len() <= 1 {
            return false;
        }
        members.iter().any(|m| {
            m.wid != visible.wid
                && m.wid != candidate.wid
                && links.contains(&m.wid)
                && Self::genuine_settled_space(m).is_some_and(|sp| !visible.space_ids.contains(&sp))
        })
    }

    fn belongs_to_the_window_that_replaced_it(
        candidate: &TabWindow,
        members: &[&TabWindow],
        visible: &TabWindow,
    ) -> bool {
        let Some(successor) = candidate.replaced_by_wid else {
            return false;
        };
        if successor == visible.wid {
            return false;
        }
        members.iter().any(|m| m.wid == successor)
    }

    fn has_twin_on_another_space(visible: &TabWindow, members: &[&TabWindow]) -> bool {
        let Some(home) = Self::genuine_settled_space(visible) else {
            return false;
        };
        members.iter().any(|m| {
            m.wid != visible.wid
                && !m.is_tabbed
                && Self::genuine_settled_space(m).is_some_and(|sp| sp != home)
        })
    }

    fn is_orphaned_tab(
        candidate: &TabWindow,
        members: &[&TabWindow],
        visible: &TabWindow,
    ) -> bool {
        let Some(links) = candidate.tabbed_sibling_wids.as_ref() else {
            return false;
        };
        if links.len() <= 1 {
            return false;
        }
        !members.iter().any(|m| {
            m.wid != visible.wid && links.contains(&m.wid) && !m.space_ids.is_empty()
        })
    }

    fn size_key(window: &TabWindow) -> String {
        let s = window.size.unwrap_or(Size::ZERO);
        format!(
            "{}-{}x{}",
            window.pid,
            s.width.round() as i64,
            s.height.round() as i64
        )
    }

    fn sizes_match(a: &TabWindow, b: &TabWindow) -> bool {
        let (Some(sa), Some(sb)) = (a.size, b.size) else {
            return false;
        };
        sa.width.round() as i64 == sb.width.round() as i64
            && sa.height.round() as i64 == sb.height.round() as i64
    }

    pub fn match_siblings(
        active: &TabWindow,
        ax_titles: &[String],
        same_app_windows: &[TabWindow],
        active_is_newly_discovered: bool,
    ) -> SiblingMatch {
        let mut remaining_titles = ax_titles.to_vec();
        if let Some(i) = remaining_titles.iter().position(|t| t == &active.title) {
            remaining_titles.remove(i);
        }
        let zero_sized_merge_wids =
            Self::zero_sized_merge_claim(active, &remaining_titles, same_app_windows);
        let same_frame_windows: Vec<&TabWindow> = same_app_windows
            .iter()
            .filter(|w| Self::same_frame(w, active))
            .collect();
        let twin_elsewhere = Self::has_twin_on_another_space(active, &same_frame_windows);
        let ambiguous_titles: HashSet<String> = remaining_titles
            .iter()
            .filter(|title| {
                let win_count = same_app_windows
                    .iter()
                    .filter(|w| {
                        w.wid != active.wid
                            && &w.title == *title
                            && w.space_ids.is_empty()
                            && w.tabbed_sibling_wids.is_none()
                    })
                    .count();
                let title_count = remaining_titles.iter().filter(|t| t == title).count();
                win_count > title_count
            })
            .cloned()
            .collect();

        let mut matched_wids = Vec::new();
        let mut matched_titles = Vec::new();

        for title in &remaining_titles {
            let candidates: Vec<&TabWindow> = same_app_windows
                .iter()
                .filter(|s| {
                    s.wid != active.wid
                        && &s.title == title
                        && !matched_wids.contains(&s.wid)
                        && (s.is_tabbed
                            || s.space_ids.is_empty()
                            || (Self::space_is_our_annotation(s)
                                && (Self::sizes_match(active, s)
                                    || zero_sized_merge_wids.contains(&s.wid))))
                        && (s.is_tabbed || !s.is_ordered_in)
                        && !s.is_fullscreen
                        && !Self::belongs_to_a_window_on_another_space(s, active)
                        && !Self::belongs_to_another_visible_group(s, active, same_app_windows)
                        && (Self::positions_compatible(active, s)
                            || zero_sized_merge_wids.contains(&s.wid))
                        && !(twin_elsewhere
                            && s.tabbed_sibling_wids.is_none()
                            && ambiguous_titles.contains(title))
                })
                .collect();
            if let Some(sibling) = Self::preferred_existing_member(&candidates, active) {
                matched_wids.push(sibling.wid);
                matched_titles.push(sibling.title.clone());
            }
        }

        if active_is_newly_discovered {
            let mut unfilled = remaining_titles.clone();
            for t in &matched_titles {
                if let Some(i) = unfilled.iter().position(|u| u == t) {
                    unfilled.remove(i);
                }
            }
            for title in &unfilled {
                let candidates: Vec<&TabWindow> = same_app_windows
                    .iter()
                    .filter(|s| {
                        s.wid != active.wid
                            && &s.title == title
                            && !matched_wids.contains(&s.wid)
                            && !s.is_fullscreen
                            && !Self::belongs_to_another_visible_group(s, active, same_app_windows)
                            && Self::sizes_match(active, s)
                            && Self::positions_compatible(active, s)
                    })
                    .collect();
                if let Some(sibling) = Self::preferred_existing_member(&candidates, active) {
                    matched_wids.push(sibling.wid);
                    matched_titles.push(sibling.title.clone());
                }
            }
        }

        let token_wids: Vec<WindowId> = same_app_windows
            .iter()
            .filter(|s| {
                s.wid != active.wid
                    && !matched_wids.contains(&s.wid)
                    && active.tab_group_token.is_some()
                    && s.tab_group_token == active.tab_group_token
                    && !s.is_fullscreen
                    && (active_is_newly_discovered
                        || ((s.is_tabbed
                            || s.space_ids.is_empty()
                            || Self::space_is_our_annotation(s))
                            && (s.is_tabbed || !s.is_ordered_in)))
            })
            .map(|s| s.wid)
            .collect();
        matched_wids.extend_from_slice(&token_wids);

        let token_group_wids: Vec<WindowId> = same_app_windows
            .iter()
            .filter(|s| {
                s.wid != active.wid
                    && !matched_wids.contains(&s.wid)
                    && s.tabbed_sibling_wids
                        .as_ref()
                        .is_some_and(|sibs| sibs.iter().any(|w| token_wids.contains(w)))
                    && (active_is_newly_discovered || s.is_tabbed || !s.is_ordered_in)
            })
            .map(|s| s.wid)
            .collect();
        matched_wids.extend_from_slice(&token_group_wids);

        let kept_wids: Vec<WindowId> = same_app_windows
            .iter()
            .filter(|s| {
                s.wid != active.wid
                    && !matched_wids.contains(&s.wid)
                    && s.tabbed_sibling_wids
                        .as_ref()
                        .is_some_and(|sibs| sibs.contains(&active.wid))
                    && !Self::was_read_in_another_tab_group(s, active)
                    && (s.is_tabbed
                        || active_is_newly_discovered
                        || !Self::is_presentable(active)
                        || (!s.space_ids.is_empty() && s.last_focus_order < active.last_focus_order))
            })
            .map(|s| s.wid)
            .collect();
        matched_wids.extend_from_slice(&kept_wids);

        let mut untracked_titles = remaining_titles;
        for title in &matched_titles {
            if let Some(i) = untracked_titles.iter().position(|u| u == title) {
                untracked_titles.remove(i);
            }
        }
        let extra_matched = kept_wids.len() + token_wids.len() + token_group_wids.len();
        for _ in 0..extra_matched {
            if untracked_titles.is_empty() {
                break;
            }
            untracked_titles.remove(0);
        }

        let to_untab_wids = same_app_windows
            .iter()
            .filter(|s| {
                s.wid != active.wid
                    && !matched_wids.contains(&s.wid)
                    && s.tabbed_sibling_wids
                        .as_ref()
                        .is_some_and(|sibs| sibs.contains(&active.wid))
            })
            .map(|s| s.wid)
            .collect();

        let mut sibling_wids = vec![active.wid];
        sibling_wids.extend_from_slice(&matched_wids);
        SiblingMatch {
            sibling_wids,
            matched_wids,
            untracked_titles,
            to_untab_wids,
        }
    }

    fn was_read_in_another_tab_group(member: &TabWindow, active: &TabWindow) -> bool {
        let (Some(theirs), Some(mine)) = (member.tab_group_token, active.tab_group_token) else {
            return false;
        };
        theirs != mine
    }

    fn preferred_existing_member<'a>(
        candidates: &[&'a TabWindow],
        active: &TabWindow,
    ) -> Option<&'a TabWindow> {
        candidates
            .iter()
            .copied()
            .find(|c| {
                c.tabbed_sibling_wids
                    .as_ref()
                    .is_some_and(|sibs| sibs.contains(&active.wid))
            })
            .or_else(|| candidates.first().copied())
    }

    fn zero_sized_merge_claim(
        active: &TabWindow,
        titles: &[String],
        windows: &[TabWindow],
    ) -> HashSet<WindowId> {
        let Some(size) = active.size else {
            return HashSet::new();
        };
        if (size.width != 0.0 && size.height != 0.0)
            || active.tab_count != titles.len() + 1
            || active.tab_count <= 1
        {
            return HashSet::new();
        }
        let mut candidates: Vec<&TabWindow> = windows
            .iter()
            .filter(|w| {
                w.wid != active.wid
                    && !w.is_fullscreen
                    && (!w.is_ordered_in || Self::space_is_our_annotation(w))
                    && titles.contains(&w.title)
                    && !Self::belongs_to_another_visible_group(w, active, windows)
            })
            .collect();
        if candidates.len() != titles.len() {
            return HashSet::new();
        }
        let mut result = HashSet::new();
        for title in titles {
            let Some(i) = candidates.iter().position(|c| &c.title == title) else {
                return HashSet::new();
            };
            result.insert(candidates.remove(i).wid);
        }
        result
    }

    fn belongs_to_another_visible_group(
        candidate: &TabWindow,
        active: &TabWindow,
        windows: &[TabWindow],
    ) -> bool {
        let Some(members) = candidate.tabbed_sibling_wids.as_ref() else {
            return false;
        };
        if members.len() <= 1 || members.contains(&active.wid) {
            return false;
        }
        windows.iter().any(|w| {
            members.contains(&w.wid)
                && !w.is_tabbed
                && (w.is_ordered_in || Self::has_genuine_space(w))
        })
    }

    pub fn positions_compatible(a: &TabWindow, b: &TabWindow) -> bool {
        if b.tabbed_sibling_wids
            .as_ref()
            .is_some_and(|sibs| sibs.contains(&a.wid))
        {
            return true;
        }
        let (Some(pa), Some(pb)) = (a.position, b.position) else {
            return true;
        };
        if a.is_fullscreen || b.is_fullscreen {
            return true;
        }
        Self::same_position(pa, pb)
    }

    pub fn group_representative(members: &[TabWindow]) -> Option<WindowId> {
        let links: HashSet<BTreeSet<WindowId>> = members
            .iter()
            .map(|m| {
                m.tabbed_sibling_wids
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .copied()
                    .collect()
            })
            .collect();
        if links.len() != 1 {
            return None;
        }
        let presentable: Vec<&TabWindow> = members
            .iter()
            .filter(|m| Self::is_presentable(m))
            .collect();
        if presentable.is_empty() {
            members
                .iter()
                .min_by_key(|m| m.last_focus_order)
                .map(|m| m.wid)
        } else {
            presentable
                .into_iter()
                .min_by_key(|m| m.last_focus_order)
                .map(|m| m.wid)
        }
    }

    pub fn drag_out_verdict(
        joiner: &TabWindow,
        previous_representative: &TabWindow,
        group_members: &HashSet<WindowId>,
        pairing_window_elapsed: bool,
    ) -> Option<bool> {
        if joiner.is_fullscreen || previous_representative.is_fullscreen {
            return Some(false);
        }
        if let Some(replaced) = joiner.replaced_wid {
            return Some(
                replaced != previous_representative.wid && !group_members.contains(&replaced),
            );
        }
        if pairing_window_elapsed
            && !previous_representative.space_ids.is_empty()
            && joiner
                .space_ids
                .iter()
                .any(|s| previous_representative.space_ids.contains(s))
        {
            return Some(true);
        }
        if !Self::is_presentable(joiner)
            || joiner.position.is_none()
            || previous_representative.size.is_none()
            || previous_representative.position.is_none()
        {
            return None;
        }
        Some(!Self::same_frame(joiner, previous_representative))
    }

    fn is_presentable(window: &TabWindow) -> bool {
        window
            .size
            .is_some_and(|s| s.width > 0.0 && s.height > 0.0)
    }

    pub fn should_hold_visible_through_discovery(
        is_tabbed: bool,
        becomes_spaceless: bool,
        had_recent_window_create: bool,
        had_recent_untracked_space_join: bool,
    ) -> bool {
        !is_tabbed
            && becomes_spaceless
            && (had_recent_window_create || had_recent_untracked_space_join)
    }

    pub fn should_release_hold(
        is_tabbed: bool,
        has_presentable_replacement: bool,
        attempts_exhausted: bool,
    ) -> bool {
        is_tabbed || has_presentable_replacement || attempts_exhausted
    }

    pub fn has_presentable_replacement(held: &TabWindow, windows: &[TabWindow]) -> bool {
        windows.iter().any(|w| {
            w.wid != held.wid
                && w.pid == held.pid
                && !w.is_tabbed
                && !w.space_ids.is_empty()
                && Self::is_presentable(w)
                && Self::same_frame(w, held)
                && !Self::is_settled_elsewhere(w, held)
        })
    }

    fn is_settled_elsewhere(w: &TabWindow, held: &TabWindow) -> bool {
        let Some(space) = Self::settled_space(w) else {
            return false;
        };
        if !held.space_ids.is_empty() {
            return !held.space_ids.contains(&space);
        }
        held.last_left_space_id.is_some_and(|left| space != left)
    }

    fn same_frame(a: &TabWindow, b: &TabWindow) -> bool {
        if !Self::sizes_match(a, b) {
            return false;
        }
        let (Some(pa), Some(pb)) = (a.position, b.position) else {
            return false;
        };
        Self::same_position(pa, pb)
    }

    pub fn is_shown_elsewhere(member: &TabWindow, visible: &TabWindow) -> bool {
        if member.is_fullscreen
            || visible.is_fullscreen
            || !member.is_ordered_in
            || !Self::has_genuine_space(member)
            || member.position.is_none()
            || visible.position.is_none()
        {
            return false;
        }
        !Self::same_frame(member, visible)
    }

    pub fn members_that_left_group(visible: &TabWindow, members: &[TabWindow]) -> Vec<WindowId> {
        if !visible.is_fullscreen {
            return Vec::new();
        }
        let Some(home) = Self::settled_space(visible) else {
            return Vec::new();
        };
        members
            .iter()
            .filter(|m| {
                m.wid != visible.wid
                    && m.is_fullscreen
                    && Self::settled_space(m).is_some_and(|sp| sp != home)
            })
            .map(|m| m.wid)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_visible_same_size_windows_are_not_grouped() {
        let w1 = TabWindow::test_default(1, 10);
        let mut w2 = TabWindow::test_default(1, 11);
        w2.position = Some(Point::new(129.0, 129.0));
        assert!(TabGroupResolver::geometry_groups(&[w1, w2], None).is_empty());
    }

    #[test]
    fn fullscreen_split_view_partners_stay_ungrouped() {
        let mut w1 = TabWindow::test_default(1, 10);
        w1.is_fullscreen = true;
        w1.is_ordered_in = true;
        w1.position = Some(Point::new(0.0, 36.0));
        w1.size = Some(Size::new(1022.0, 1116.0));
        w1.space_ids = vec![2267];

        let mut w2 = TabWindow::test_default(1, 11);
        w2.is_fullscreen = true;
        w2.is_ordered_in = true;
        w2.position = Some(Point::new(1034.0, 36.0));
        w2.size = Some(Size::new(1022.0, 1116.0));
        w2.space_ids = vec![2267];

        assert!(TabGroupResolver::geometry_groups(&[w1, w2], None).is_empty());
    }
}
