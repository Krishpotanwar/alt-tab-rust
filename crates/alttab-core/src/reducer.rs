use crate::phantom::PhantomWindowDetector;
use crate::tab_groups::{TabGroupResolver, TabWindow};
use crate::types::{
    AttentionWriteSource, Pid, SpaceId, TabGroupToken, Timestamp, WindowId,
};
use crate::window_state::{
    AxElementEndVerdict, FocusPromotion, ReducerEffect, ReducerInput, SpaceHandoverHalf,
    SpaceMembershipObservation, TabGroupObservation, TrackedWindow, TrackedWindowState,
    WindowLifecycleState, WsWindowSnapshot,
};
use std::collections::{HashMap, HashSet};

pub enum WindowEventReducer {}

impl WindowEventReducer {
    pub const RECENT_PAIRING_WINDOW: Timestamp = 0.5;
    pub const HOLD_RELEASE_MAX_ATTEMPTS: usize = 50;
    pub const DRAG_OUT_MAX_ATTEMPTS: usize = 8;
    pub const TRANSPARENT_REREAD_LIMIT: usize = 4;

    pub fn reduce(state: &mut TrackedWindowState, input: ReducerInput) -> Vec<ReducerEffect> {
        match input {
            ReducerInput::WindowCreated {
                wid,
                now,
                in_space_transition,
            } => {
                state.carried.move_discovery_at.remove(&wid);
                if in_space_transition {
                    return vec![];
                }
                state.recently_created.insert(wid);
                state.carried.last_window_created_at = now;
                state.carried.last_window_created_wid = Some(wid);
                vec![ReducerEffect::DiscoverWindow { wid }]
            }
            ReducerInput::WindowDestroyed { wid } => {
                state.carried.move_discovery_at.remove(&wid);
                state.pending_focus_promotion.remove(&wid);
                state.recently_created.remove(&wid);
                state.carried.pending_handover_edge.remove(&wid);
                state.pending_space_removal.remove(&wid);
                state.held.remove(&wid);
                state.carried.off_screen.remove(&wid);
                state.carried.pending_group_inheritance.remove(&wid);
                if let Some(i) = state.window_index(wid) {
                    state.windows[i].lifecycle = WindowLifecycleState::SurfaceEnded;
                    let mut effects = vec![
                        ReducerEffect::Log(state.removal_log(wid, "wsDestroyed")),
                        ReducerEffect::RetireSurface(wid),
                        ReducerEffect::RemoveWindow(wid),
                    ];
                    effects.extend(Self::refront_after_focused_window_unavailable(state, wid));
                    effects
                } else {
                    vec![]
                }
            }
            ReducerInput::WindowMovedOrResized {
                wid,
                resized,
                in_space_transition,
            } => {
                if !Self::should_discover_after_geometry(state, wid, resized, in_space_transition) {
                    return vec![];
                }
                Self::moved_resized_or_ordered_in(state, wid, false, 0.0, in_space_transition)
            }
            ReducerInput::WindowOrderedIn {
                wid,
                now,
                in_space_transition,
            } => {
                state.carried.move_discovery_at.remove(&wid);
                Self::moved_resized_or_ordered_in(state, wid, true, now, in_space_transition)
            }
            ReducerInput::WindowOrderedOut {
                wid,
                in_space_transition,
            } => {
                state.carried.off_screen.insert(wid);
                let mut ordered_out_effects = Vec::new();
                if state.window_index(wid).is_some() {
                    ordered_out_effects.extend(Self::ordered_in_phantom_edge(state, wid, |s, idx| {
                        s.windows[idx].is_ordered_in = false;
                    }));
                    ordered_out_effects.extend(Self::reconcile(state, None));
                }
                if state.window(wid).is_none() || in_space_transition {
                    return ordered_out_effects;
                }
                ordered_out_effects.push(ReducerEffect::ProbeWindowLiveness(wid));
                ordered_out_effects.push(ReducerEffect::QueryWindowServerState { wids: vec![wid] });
                ordered_out_effects.push(ReducerEffect::ReadTitleAndTabs {
                    wid,
                    read_tabs: false,
                });
                ordered_out_effects
            }
            ReducerInput::WindowFocused { wid, .. } => {
                state.carried.move_discovery_at.remove(&wid);
                if state.window(wid).is_some() {
                    state.recently_created.remove(&wid);
                    vec![]
                } else {
                    vec![ReducerEffect::DiscoverWindow { wid }]
                }
            }
            ReducerInput::SpaceMembershipChanged {
                wid,
                space_id,
                added,
                now,
                in_space_transition,
            } => Self::space_membership_changed(
                state,
                wid,
                space_id,
                added,
                now,
                in_space_transition,
            ),
            ReducerInput::SpaceTransitionStarted => {
                state.carried.move_discovery_at.clear();
                vec![ReducerEffect::RefreshSpacesTopology]
            }
            ReducerInput::SpaceChangeSettled => Self::space_change_settled(state),
            ReducerInput::AppActivated { pid, .. } => Self::app_activated(state, pid),
            ReducerInput::DiscoveryLanded {
                wid,
                accepted,
                newly_tracked,
                adopted_as_inactive_tab,
                space_membership,
                is_ordered_in,
                tab_group,
            } => Self::discovery_landed(
                state,
                wid,
                accepted,
                newly_tracked,
                adopted_as_inactive_tab,
                space_membership,
                is_ordered_in,
                tab_group,
            ),
            ReducerInput::TitleAndTabsRead {
                wid,
                tab_group,
                reconcile_tabs,
                changed_so_far,
            } => Self::title_and_tabs_read(state, wid, tab_group, reconcile_tabs, changed_so_far),
            ReducerInput::AxFocusedWindowRead { .. }
            | ReducerInput::AxFocusedWindowReadFailed { .. } => vec![],
            ReducerInput::WindowServerStateRead { snapshots } => {
                Self::window_server_state_read(state, &snapshots)
            }
            ReducerInput::SpacesSynced {
                window_to_spaces,
                queried,
                answered,
                placed_by_window_server,
                topology_changed,
            } => Self::spaces_synced(
                state,
                &window_to_spaces,
                &queried,
                &answered,
                &placed_by_window_server,
                topology_changed,
            ),
            ReducerInput::LivenessConfirmedDead { wid } => {
                let Some(i) = state.window_index(wid) else {
                    return vec![];
                };
                state.windows[i].lifecycle = WindowLifecycleState::ConfirmedClosed;
                let mut effects = vec![
                    ReducerEffect::Log(state.removal_log(wid, "axElementDead")),
                    ReducerEffect::RemoveWindow(wid),
                ];
                effects.extend(Self::refront_after_focused_window_unavailable(state, wid));
                effects
            }
            ReducerInput::AxElementEnded { wid } => {
                let Some(i) = state.window_index(wid) else {
                    return vec![];
                };
                state.windows[i].lifecycle = WindowLifecycleState::AxElementEnded;
                vec![
                    ReducerEffect::Log(format!("lifecycle #{wid} axElementEnded")),
                    ReducerEffect::ReconcileAxElementEnd(wid),
                ]
            }
            ReducerInput::AxElementReconciled { wid, verdict } => {
                let Some(i) = state.window_index(wid) else {
                    return vec![];
                };
                match verdict {
                    AxElementEndVerdict::ReplacementFound => {
                        state.windows[i].lifecycle = WindowLifecycleState::Alive;
                        vec![ReducerEffect::Log(format!("lifecycle #{wid} replacementFound"))]
                    }
                    AxElementEndVerdict::Inconclusive => {
                        state.windows[i].lifecycle = WindowLifecycleState::ReplacementPending;
                        vec![ReducerEffect::Log(format!(
                            "lifecycle #{wid} replacementPending"
                        ))]
                    }
                    AxElementEndVerdict::ConfirmedClosed => {
                        state.windows[i].lifecycle = WindowLifecycleState::ConfirmedClosed;
                        let mut effects = vec![
                            ReducerEffect::Log(state.removal_log(wid, "axDestroyReconciled")),
                            ReducerEffect::RemoveWindow(wid),
                        ];
                        effects.extend(Self::refront_after_focused_window_unavailable(state, wid));
                        effects
                    }
                }
            }
            ReducerInput::CgsWindowListsRead {
                visible,
                all,
                queried,
            } => Self::cgs_window_lists_read(state, &visible, &all, &queried),
            ReducerInput::ZOrderRead { wids_top_first } => {
                let changed = state.seed_focus_order_from_z_order(&wids_top_first);
                if changed.is_empty() {
                    vec![]
                } else {
                    vec![
                        ReducerEffect::Log(format!(
                            "zOrder seed reordered {} never-focused window(s)",
                            changed.len()
                        )),
                        ReducerEffect::RefreshUi {
                            wids: changed,
                            only_while_switcher_open: true,
                        },
                    ]
                }
            }
            ReducerInput::AttentionCommitted { wid, observed, at } => {
                Self::attention_committed(state, wid, observed, at)
            }
            ReducerInput::HoldReleaseCheck { wid, attempt } => {
                Self::hold_release_check(state, wid, attempt)
            }
            ReducerInput::DragOutCheck {
                wid,
                previous_rep_wid,
                attempt,
            } => Self::drag_out_check(state, wid, previous_rep_wid, attempt),
            ReducerInput::StandaloneTabCheck {
                wid,
                sibling_wid,
                attempt,
            } => Self::standalone_tab_check(state, wid, sibling_wid, attempt),
        }
    }

    fn ordered_in_phantom_edge<F>(
        state: &mut TrackedWindowState,
        wid: WindowId,
        write: F,
    ) -> Vec<ReducerEffect>
    where
        F: FnOnce(&mut TrackedWindowState, usize),
    {
        let Some(i) = state.window_index(wid) else {
            return vec![];
        };
        let before = state.is_phantom(&state.windows[i]);
        write(state, i);
        let after = state.is_phantom(&state.windows[i]);
        if after == before || state.windows[i].is_windowless_app {
            return vec![];
        }
        let pid = state.windows[i].pid;
        if before {
            vec![ReducerEffect::RemoveWindowlessPlaceholder { pid }]
        } else if Self::app_has_real_window(state, pid) {
            vec![]
        } else {
            vec![ReducerEffect::AddWindowlessPlaceholder { pid }]
        }
    }

    fn should_discover_after_geometry(
        state: &mut TrackedWindowState,
        wid: WindowId,
        resized: bool,
        in_space_transition: bool,
    ) -> bool {
        if state.window(wid).is_some() {
            return true;
        }
        if in_space_transition {
            return false;
        }
        if resized {
            state.carried.move_discovery_at.remove(&wid);
            return true;
        }
        if let Some(&prev) = state.carried.move_discovery_at.get(&wid)
            && state.now - prev < 1.0
        {
            return false;
        }
        let now = state.now;
        state
            .carried
            .move_discovery_at
            .retain(|_, &mut t| now - t < 1.0);
        if state.carried.move_discovery_at.len() >= 256
            && let Some((&oldest, _)) = state
                .carried
                .move_discovery_at
                .iter()
                .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        {
            state.carried.move_discovery_at.remove(&oldest);
        }
        state.carried.move_discovery_at.insert(wid, now);
        true
    }

    fn moved_resized_or_ordered_in(
        state: &mut TrackedWindowState,
        wid: WindowId,
        ordered_in: bool,
        _now: Timestamp,
        in_space_transition: bool,
    ) -> Vec<ReducerEffect> {
        if ordered_in {
            state.carried.off_screen.remove(&wid);
        }
        if state.window(wid).is_some() {
            let mut effects = vec![ReducerEffect::QueryWindowServerState { wids: vec![wid] }];
            if ordered_in {
                effects.extend(Self::ordered_in_phantom_edge(state, wid, |s, idx| {
                    s.windows[idx].is_ordered_in = true;
                }));
                effects.push(ReducerEffect::ReadTitleAndTabs {
                    wid,
                    read_tabs: false,
                });
                let unminimized = state.window_index(wid).is_some_and(|i| {
                    if state.windows[i].is_minimized {
                        state.windows[i].is_minimized = false;
                        true
                    } else {
                        false
                    }
                });
                if unminimized {
                    effects.push(ReducerEffect::Log(format!(
                        "unminimized #{wid} (ws orderedIn while flagged minimized)"
                    )));
                    effects.extend(Self::reconcile(state, None));
                    effects.push(ReducerEffect::RefreshUi {
                        wids: vec![],
                        only_while_switcher_open: true,
                    });
                    effects.push(ReducerEffect::DeferCaptureUntilRestoreEnds { wid });
                }
            }
            return effects;
        }
        if in_space_transition {
            return vec![];
        }
        if !state.pending_focus_promotion.contains_key(&wid)
            && let Some(frontmost_pid) = state.frontmost_pid
        {
            state.pending_focus_promotion.insert(
                wid,
                FocusPromotion::Circumstantial {
                    at: state.now,
                    frontmost_pid,
                },
            );
        }
        vec![ReducerEffect::DiscoverWindow { wid }]
    }

    fn hold_through_discovery_if_replaced(
        state: &mut TrackedWindowState,
        wid: WindowId,
    ) -> Vec<ReducerEffect> {
        let Some(window) = state.window(wid).cloned() else {
            return vec![];
        };
        if Self::another_tab_is_held(state, &window) {
            return vec![];
        }
        let same_app: Vec<TabWindow> = state
            .windows
            .iter()
            .filter(|w| w.pid == window.pid && w.wid.is_some())
            .map(|w| state.tab_window(w))
            .collect();
        let tab_win = state.tab_window(&window);
        if TabGroupResolver::has_presentable_replacement(&tab_win, &same_app) {
            return vec![];
        }
        if !TabGroupResolver::should_hold_visible_through_discovery(
            state.is_tabbed(&window),
            true,
            state.now - state.carried.last_window_created_at < Self::RECENT_PAIRING_WINDOW,
            state.now - state.carried.last_untracked_visible_space_join_at
                < Self::RECENT_PAIRING_WINDOW,
        ) {
            return vec![];
        }
        state.held.insert(wid);
        vec![
            ReducerEffect::Log(format!("hold-visible #{wid} (removed before discovery)")),
            ReducerEffect::ScheduleHoldReleaseCheck { wid, attempt: 0 },
        ]
    }

    fn another_tab_is_held(state: &TrackedWindowState, window: &TrackedWindow) -> bool {
        let Some(size) = window.size else {
            return false;
        };
        state.held.iter().any(|&wid| {
            Some(wid) != window.wid
                && state
                    .window(wid)
                    .is_some_and(|w| w.pid == window.pid && w.size == Some(size))
        })
    }

    fn refront_after_focused_window_unavailable(
        state: &mut TrackedWindowState,
        wid: WindowId,
    ) -> Vec<ReducerEffect> {
        let Some(window) = state.window(wid) else {
            return vec![];
        };
        if window.last_focus_order != 0 {
            return vec![];
        }
        let Some(pid) = state.frontmost_pid else {
            return vec![];
        };
        if window.pid != pid {
            return vec![];
        }
        let successor_wid = state
            .windows
            .iter()
            .filter(|w| {
                w.wid.is_some()
                    && w.wid != Some(wid)
                    && w.pid == pid
                    && !w.is_windowless_app
                    && !w.is_minimized
                    && !state.is_tabbed(w)
                    && !state.is_phantom(w)
            })
            .min_by_key(|w| w.last_focus_order)
            .and_then(|w| w.wid);
        let Some(swid) = successor_wid else {
            return vec![];
        };
        Self::apply_focus_and_bump(state, swid, None, AttentionWriteSource::StructuralRepair)
    }

    fn attention_committed(
        state: &mut TrackedWindowState,
        wid: WindowId,
        observed: WindowId,
        at: Timestamp,
    ) -> Vec<ReducerEffect> {
        let mut effects = Vec::new();
        let mut target = wid;
        if observed != wid
            && state.window(observed).is_some()
            && let Some(group) = state.groups.group_id(observed)
            && state.groups.group_id(wid) == Some(group)
        {
            let (_, logs) = state.set_group_representative(observed, "semanticTab");
            effects.extend(logs.into_iter().map(ReducerEffect::Log));
            target = observed;
        }
        if state.window(target).is_none() {
            return effects;
        }
        effects.extend(Self::inherit_held_group_at_attention(state, target));
        effects.extend(Self::apply_focus_and_bump(
            state,
            target,
            Some(at),
            AttentionWriteSource::AttentionReducer,
        ));
        Self::normalize_group_visibility(state, &mut effects);
        if state.window(target).is_some_and(|w| w.alpha == 0.0) {
            effects.push(ReducerEffect::QueryWindowServerState {
                wids: vec![target],
            });
        }
        effects
    }

    fn inherit_held_group_at_attention(
        state: &mut TrackedWindowState,
        target: WindowId,
    ) -> Vec<ReducerEffect> {
        if state.groups.group_id(target).is_some() {
            return vec![];
        }
        let Some(incoming) = state.window(target).cloned() else {
            return vec![];
        };
        if incoming.space_ids.is_empty() {
            return vec![];
        }
        let incoming_spaces: HashSet<SpaceId> = incoming.space_ids.iter().copied().collect();
        let outgoing_wid = state
            .held
            .iter()
            .filter_map(|&hw| state.window(hw))
            .filter(|c| {
                c.wid != Some(target)
                    && c.pid == incoming.pid
                    && !state.is_tabbed(c)
                    && (c.space_ids.iter().any(|s| incoming_spaces.contains(s))
                        || c.last_left_space_id
                            .is_some_and(|s| incoming_spaces.contains(&s)))
            })
            .min_by_key(|c| c.last_focus_order)
            .and_then(|c| c.wid);
        let Some(outgoing_wid) = outgoing_wid else {
            return vec![];
        };
        let Some(members) = Self::held_tab_evidence(state, outgoing_wid, target) else {
            return vec![];
        };
        let mut group = vec![target];
        group.extend(members);
        let (_, logs) = state.form_group(&group, target, "semanticHandover");
        logs.into_iter().map(ReducerEffect::Log).collect()
    }

    fn held_tab_evidence(
        state: &TrackedWindowState,
        outgoing: WindowId,
        target: WindowId,
    ) -> Option<Vec<WindowId>> {
        if let Some(members) = state.groups.sibling_wids(outgoing)
            && members.len() > 1
        {
            return Some(members.to_vec());
        }
        let linked = state
            .carried
            .pending_group_inheritance
            .iter()
            .any(|(&k, members)| {
                (k == outgoing || members.contains(&outgoing))
                    && (k == target || members.contains(&target))
            });
        if linked {
            Some(vec![outgoing])
        } else {
            None
        }
    }

    fn apply_focus_and_bump(
        state: &mut TrackedWindowState,
        wid: WindowId,
        at: Option<Timestamp>,
        source: AttentionWriteSource,
    ) -> Vec<ReducerEffect> {
        let mut effects = vec![
            ReducerEffect::ApplyFocus(wid),
            ReducerEffect::Log(state.mru_bump_log(wid, source)),
        ];
        if state.clear_phantom_on_focus(wid)
            && let Some(pid) = state.window(wid).map(|w| w.pid)
        {
            effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid });
        }
        let ts = at.unwrap_or(state.now);
        let changed = state.note_focus(wid, ts);
        effects.push(match source {
            AttentionWriteSource::AttentionReducer => {
                ReducerEffect::RefreshUiImmediately { wids: changed }
            }
            AttentionWriteSource::StructuralRepair => ReducerEffect::RefreshUi {
                wids: changed,
                only_while_switcher_open: false,
            },
        });
        effects
    }

    fn record_handover(
        state: &mut TrackedWindowState,
        wid: WindowId,
        space_id: SpaceId,
        added: bool,
        now: Timestamp,
        in_space_transition: bool,
    ) {
        if in_space_transition {
            return;
        }
        if let Some(i) = state.window_index(wid) {
            if added {
                state.windows[i].replaced_by_wid = None;
            } else {
                state.windows[i].replaced_wid = None;
            }
        }
        let half = SpaceHandoverHalf { wid, at: now };
        let opposite = if added {
            state.carried.last_space_leave.get(&space_id).copied()
        } else {
            state.carried.last_space_join.get(&space_id).copied()
        };
        if added {
            state.carried.last_space_join.insert(space_id, half);
        } else {
            state.carried.last_space_leave.insert(space_id, half);
        }
        let Some(other) = opposite else { return };
        if other.wid == wid || now - other.at >= Self::RECENT_PAIRING_WINDOW {
            return;
        }
        let left_wid = if added { other.wid } else { wid };
        let joined_wid = if added { wid } else { other.wid };
        match (state.window_index(left_wid), state.window_index(joined_wid)) {
            (Some(li), Some(ji)) => {
                if state.windows[li].pid != state.windows[ji].pid {
                    return;
                }
                state.windows[li].replaced_by_wid = Some(joined_wid);
                state.windows[ji].replaced_wid = Some(left_wid);
            }
            (Some(_), None) => {
                state.carried.pending_handover_edge.insert(
                    joined_wid,
                    crate::window_state::PendingHandoverEdge {
                        partner_wid: left_wid,
                        pending_side_joined: true,
                    },
                );
            }
            (None, Some(_)) => {
                state.carried.pending_handover_edge.insert(
                    left_wid,
                    crate::window_state::PendingHandoverEdge {
                        partner_wid: joined_wid,
                        pending_side_joined: false,
                    },
                );
            }
            (None, None) => return,
        }
        state.carried.last_space_join.remove(&space_id);
        state.carried.last_space_leave.remove(&space_id);
    }

    fn apply_pending_handover_edge(
        state: &mut TrackedWindowState,
        wid: WindowId,
    ) -> Option<WindowId> {
        let pending = state.carried.pending_handover_edge.remove(&wid)?;
        let mine = state.window_index(wid)?;
        let theirs = state.window_index(pending.partner_wid)?;
        if state.windows[mine].pid != state.windows[theirs].pid {
            return None;
        }
        if pending.pending_side_joined {
            state.windows[mine].replaced_wid = Some(pending.partner_wid);
            state.windows[theirs].replaced_by_wid = Some(wid);
            Some(pending.partner_wid)
        } else {
            state.windows[mine].replaced_by_wid = Some(pending.partner_wid);
            state.windows[theirs].replaced_wid = Some(wid);
            None
        }
    }

    fn space_membership_changed(
        state: &mut TrackedWindowState,
        wid: WindowId,
        space_id: SpaceId,
        added: bool,
        now: Timestamp,
        in_space_transition: bool,
    ) -> Vec<ReducerEffect> {
        let mut effects = Vec::new();
        Self::record_handover(state, wid, space_id, added, now, in_space_transition);
        let Some(window) = state.window(wid).cloned() else {
            if !added {
                state.pending_space_removal.insert(wid, space_id);
                let moved_elsewhere = state
                    .carried
                    .untracked_joined_space
                    .get(&wid)
                    .is_some_and(|&s| s != space_id);
                if moved_elsewhere {
                    effects.push(ReducerEffect::Log(format!(
                        "removed untracked#{wid} space={space_id} (moved, kept pending)"
                    )));
                    return effects;
                }
                state.carried.untracked_joined_space.remove(&wid);
                state.recently_created.remove(&wid);
                state.carried.pending_handover_edge.remove(&wid);
                state.pending_focus_promotion.remove(&wid);
                if let Some(carried) = state.carried.pending_group_inheritance.get(&wid).cloned() {
                    let joiner = state.carried.last_untracked_space_join_wid.and_then(|jw| {
                        if jw != wid
                            && now - state.carried.last_untracked_space_join_at
                                < Self::RECENT_PAIRING_WINDOW
                            && state.carried.untracked_joined_space.get(&jw) == Some(&space_id)
                            && state.window(jw).is_none()
                        {
                            Some((jw, state.carried.last_untracked_space_join_at))
                        } else {
                            None
                        }
                    });
                    let created = state.carried.last_window_created_wid.and_then(|cw| {
                        if cw != wid
                            && now - state.carried.last_window_created_at
                                < Self::RECENT_PAIRING_WINDOW
                            && state.window(cw).is_none()
                        {
                            Some((cw, state.carried.last_window_created_at))
                        } else {
                            None
                        }
                    });
                    let successor = match (joiner, created) {
                        (Some((jw, jt)), Some((cw, ct))) => {
                            if jt >= ct { Some(jw) } else { Some(cw) }
                        }
                        (Some((jw, _)), None) => Some(jw),
                        (None, Some((cw, _))) => Some(cw),
                        (None, None) => None,
                    };
                    if let Some(succ) = successor {
                        state.carried.pending_group_inheritance.remove(&wid);
                        let mut combined = carried.clone();
                        combined.push(wid);
                        state
                            .carried
                            .pending_group_inheritance
                            .insert(succ, combined);
                        effects.push(ReducerEffect::Log(format!(
                            "inheritance #{wid} -> #{succ} members={carried:?}"
                        )));
                    }
                }
            } else {
                state.pending_space_removal.remove(&wid);
                state.carried.untracked_joined_space.insert(wid, space_id);
                state.carried.last_untracked_space_join_wid = Some(wid);
                state.carried.last_untracked_space_join_at = now;
                Self::arm_inheritance_after_join(state, wid);
                if state.visible_spaces.contains(&space_id) {
                    state
                        .pending_focus_promotion
                        .insert(wid, FocusPromotion::Asserted);
                    state.carried.last_untracked_visible_space_join_at = now;
                    state.carried.last_untracked_visible_space_join_wid = Some(wid);
                    if !in_space_transition {
                        effects.push(ReducerEffect::DiscoverWindow { wid });
                    }
                }
            }
            effects.push(ReducerEffect::Log(format!(
                "{} untracked#{wid} space={space_id}",
                if added { "added" } else { "removed" }
            )));
            return effects;
        };

        let is_tabbed_before = state.is_tabbed(&window);
        effects.push(ReducerEffect::Log(format!(
            "{} tracked#{wid} space={space_id} isTabbed={is_tabbed_before} sp{:?}",
            if added { "added" } else { "removed" },
            window.space_ids
        )));
        if let Some(i) = state.window_index(wid) {
            state.windows[i].last_left_space_id = if added { None } else { Some(space_id) };
        }
        if !added
            && TabGroupResolver::should_hold_visible_through_discovery(
                is_tabbed_before,
                !window.space_ids.iter().any(|&s| s != space_id),
                now - state.carried.last_window_created_at < Self::RECENT_PAIRING_WINDOW,
                now - state.carried.last_untracked_visible_space_join_at
                    < Self::RECENT_PAIRING_WINDOW,
            )
        {
            effects.push(ReducerEffect::Log(format!(
                "hold-visible #{wid} space={space_id} (recent create)"
            )));
            state.held.insert(wid);
            if let Some(joiner) = Self::exact_untracked_successor(wid, state) {
                let members = state
                    .groups
                    .sibling_wids(wid)
                    .map(|s| s.to_vec())
                    .unwrap_or_else(|| vec![wid]);
                state.carried.pending_group_inheritance.insert(joiner, members);
            } else if now - state.carried.last_untracked_visible_space_join_at
                < Self::RECENT_PAIRING_WINDOW
                && let Some(joiner) = state.carried.last_untracked_visible_space_join_wid
                && joiner != wid
                && state.carried.untracked_joined_space.get(&joiner) == Some(&space_id)
                && !state.carried.pending_group_inheritance.contains_key(&joiner)
                && state.window(joiner).is_none()
            {
                let members = state
                    .groups
                    .sibling_wids(wid)
                    .map(|s| s.to_vec())
                    .unwrap_or_else(|| vec![wid]);
                state.carried.pending_group_inheritance.insert(joiner, members);
            }
            effects.push(ReducerEffect::ScheduleHoldReleaseCheck { wid, attempt: 0 });
        }

        let was_offscreen_tab = !window.is_ordered_in
            && window.space_ids.is_empty()
            && state.visible_spaces.contains(&space_id);
        let inactive_tab_became_active = added
            && (is_tabbed_before || was_offscreen_tab)
            && state.apps.get(&window.pid).is_some_and(|a| a.is_active);
        let (changed, unphantomed) = state.apply_space_membership_delta(wid, space_id, added);
        if changed {
            effects.push(ReducerEffect::UpdateScreenId(wid));
            if unphantomed {
                effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid: window.pid });
            }
            effects.extend(Self::reconcile(state, None));
            effects.push(ReducerEffect::RefreshUi {
                wids: vec![wid],
                only_while_switcher_open: true,
            });
        }
        if !added
            && state
                .window(wid)
                .is_some_and(|w| w.space_ids.is_empty())
            && !in_space_transition
        {
            effects.extend(Self::reconcile_tabs_for_app_effects(state, window.pid));
        }
        if inactive_tab_became_active {
            let previous_rep_wid = state
                .groups
                .group_id(wid)
                .and_then(|gid| state.groups.representative_by_group.get(&gid).copied());
            let (_, logs) = state.set_group_representative(wid, "joinedSpace");
            effects.extend(logs.into_iter().map(ReducerEffect::Log));
            if let Some(gid) = state.groups.group_id(wid)
                && let Some(members) = state.groups.members_by_group.get(&gid).cloned()
            {
                Self::show_as_group_representative(state, wid, &members, &mut effects);
            }
            if let Some(prev_rep) = previous_rep_wid
                && prev_rep != wid
            {
                effects.push(ReducerEffect::QueryWindowServerState {
                    wids: vec![wid, prev_rep],
                });
                effects.push(ReducerEffect::ScheduleDragOutCheck {
                    wid,
                    previous_rep_wid: prev_rep,
                    attempt: 0,
                });
            }
            effects.extend(Self::apply_focus_and_bump(
                state,
                wid,
                Some(now),
                AttentionWriteSource::StructuralRepair,
            ));
            effects.extend(Self::reconcile_tabs_for_app_effects(state, window.pid));
        }
        effects
    }

    fn exact_untracked_successor(wid: WindowId, state: &TrackedWindowState) -> Option<WindowId> {
        state
            .carried
            .pending_handover_edge
            .iter()
            .find(|&(&joiner, edge)| {
                edge.pending_side_joined && edge.partner_wid == wid && state.window(joiner).is_none()
            })
            .map(|(&joiner, _)| joiner)
    }

    fn arm_inheritance_after_join(state: &mut TrackedWindowState, joiner: WindowId) {
        let Some(&edge) = state.carried.pending_handover_edge.get(&joiner) else {
            return;
        };
        if !edge.pending_side_joined || !state.held.contains(&edge.partner_wid) {
            return;
        }
        let members = state
            .groups
            .sibling_wids(edge.partner_wid)
            .map(|s| s.to_vec())
            .unwrap_or_else(|| vec![edge.partner_wid]);
        state
            .carried
            .pending_group_inheritance
            .insert(joiner, members);
    }

    pub fn reconcile_tabs_for_app_effects(
        state: &TrackedWindowState,
        pid: Pid,
    ) -> Vec<ReducerEffect> {
        state
            .windows
            .iter()
            .filter(|w| {
                w.pid == pid
                    && !state.is_tabbed(w)
                    && !w.space_ids.is_empty()
                    && !w.is_windowless_app
                    && !w.is_fullscreen
                    && w.wid.is_some()
            })
            .filter_map(|w| w.wid)
            .map(|wid| ReducerEffect::ReadTitleAndTabs {
                wid,
                read_tabs: true,
            })
            .collect()
    }

    fn space_change_settled(state: &TrackedWindowState) -> Vec<ReducerEffect> {
        let tracked_wids: Vec<WindowId> = state
            .windows
            .iter()
            .filter(|w| !w.is_windowless_app)
            .filter_map(|w| w.wid)
            .collect();
        let vis_wids: Vec<WindowId> = state
            .windows
            .iter()
            .filter(|w| {
                w.space_ids
                    .iter()
                    .any(|s| state.visible_spaces.contains(s))
            })
            .filter_map(|w| w.wid)
            .collect();
        vec![
            ReducerEffect::RefreshSpacesTopologyAndSync,
            ReducerEffect::QueryWindowServerState { wids: tracked_wids },
            ReducerEffect::CheckShortcutsForFocusedWindow,
            ReducerEffect::RefreshUi {
                wids: vis_wids,
                only_while_switcher_open: false,
            },
        ]
    }

    fn app_activated(state: &mut TrackedWindowState, pid: Pid) -> Vec<ReducerEffect> {
        state.frontmost_pid = Some(pid);
        let Some(changed) = state.note_windowless_focus(pid, state.now) else {
            return vec![];
        };
        vec![
            ReducerEffect::Log(format!("mru windowless pid={pid} by=activation")),
            ReducerEffect::RefreshUi {
                wids: changed,
                only_while_switcher_open: true,
            },
        ]
    }

    fn record_first_space_membership(
        state: &mut TrackedWindowState,
        wid: WindowId,
        pid: Pid,
        space_membership: &SpaceMembershipObservation,
        is_ordered_in: bool,
    ) -> Vec<ReducerEffect> {
        let Some(i) = state.window_index(wid) else {
            return vec![];
        };
        if state.windows[i].space_membership_observation != SpaceMembershipObservation::Unavailable {
            return vec![];
        }
        let Some(queried) = space_membership.space_ids() else {
            return vec![];
        };
        state.windows[i].space_membership_observation = space_membership.clone();
        if queried.is_empty() && is_ordered_in {
            return vec![];
        }
        let (_, unphantomed) = state.apply_window_spaces(wid, queried);
        let mut out = vec![ReducerEffect::UpdateScreenId(wid)];
        if unphantomed {
            out.push(ReducerEffect::RemoveWindowlessPlaceholder { pid });
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn discovery_landed(
        state: &mut TrackedWindowState,
        wid: WindowId,
        accepted: bool,
        newly_tracked: bool,
        adopted_as_inactive_tab: bool,
        space_membership: SpaceMembershipObservation,
        is_ordered_in: bool,
        tab_group: TabGroupObservation,
    ) -> Vec<ReducerEffect> {
        if accepted {
            state.carried.move_discovery_at.remove(&wid);
        }
        if !accepted && state.recently_created.contains(&wid) {
            return vec![];
        }
        state.carried.untracked_joined_space.remove(&wid);
        let removed_from_space = state.pending_space_removal.remove(&wid);
        let queried_space_ids = space_membership.space_ids().map(|s| s.to_vec());
        let was_removed_while_untracked = removed_from_space.is_some_and(|left| {
            queried_space_ids
                .as_ref()
                .is_some_and(|qs| qs.is_empty() || qs == &[left])
        });
        if !accepted {
            state.carried.pending_handover_edge.remove(&wid);
            state.carried.pending_group_inheritance.remove(&wid);
            return vec![];
        }
        let Some(window) = state.window(wid).cloned() else {
            return vec![];
        };
        Self::record_tab_observation(state, wid, &tab_group);
        let mut effects = Vec::new();
        let was_just_created = state.recently_created.contains(&wid);
        let mut replaced_on_arrival = None;
        let mut just_created = false;
        if newly_tracked {
            just_created = state.recently_created.contains(&wid);
            replaced_on_arrival = Self::apply_pending_handover_edge(state, wid);
            let took_anothers_place = replaced_on_arrival.is_some()
                || state.carried.pending_group_inheritance.contains_key(&wid);
            let promoted_tab = match state.pending_focus_promotion.remove(&wid) {
                Some(FocusPromotion::Asserted) => {
                    if just_created && !took_anothers_place {
                        None
                    } else {
                        Some(state.now)
                    }
                }
                Some(FocusPromotion::Circumstantial { at, frontmost_pid }) => {
                    if frontmost_pid == window.pid {
                        Some(at)
                    } else {
                        None
                    }
                }
                None => None,
            };
            state.recently_created.remove(&wid);
            if let Some(at) = promoted_tab {
                effects.extend(Self::apply_focus_and_bump(
                    state,
                    wid,
                    Some(at),
                    AttentionWriteSource::StructuralRepair,
                ));
                if let Some(gid) = state.groups.group_id(wid)
                    && let Some(members) = state.groups.members_by_group.get(&gid).cloned()
                {
                    Self::show_as_group_representative(state, wid, &members, &mut effects);
                }
            }
            if let Some(i) = state.window_index(wid) {
                state.windows[i].is_ordered_in = is_ordered_in
                    && !adopted_as_inactive_tab
                    && !was_removed_while_untracked
                    && !state.carried.off_screen.contains(&wid);
                state.windows[i].space_membership_observation = space_membership.clone();
            }
            if was_removed_while_untracked || adopted_as_inactive_tab {
                let (_, unphantomed) = state.apply_window_spaces(wid, &[]);
                effects.push(ReducerEffect::UpdateScreenId(wid));
                if unphantomed {
                    effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid: window.pid });
                }
                if was_removed_while_untracked && !adopted_as_inactive_tab {
                    effects.extend(Self::hold_through_discovery_if_replaced(state, wid));
                }
            } else if let Some(ref qs) = queried_space_ids
                && (!qs.is_empty() || !is_ordered_in)
            {
                let (_, unphantomed) = state.apply_window_spaces(wid, qs);
                effects.push(ReducerEffect::UpdateScreenId(wid));
                if unphantomed {
                    effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid: window.pid });
                }
            }
        } else if !adopted_as_inactive_tab {
            effects.extend(Self::record_first_space_membership(
                state,
                wid,
                window.pid,
                &space_membership,
                is_ordered_in,
            ));
        }

        if let Some(i) = state.window_index(wid)
            && !state.windows[i]
                .size
                .is_some_and(|s| s.width > 0.0 && s.height > 0.0)
        {
            effects.push(ReducerEffect::QueryWindowServerState { wids: vec![wid] });
        }

        let tab_titles = tab_group.titles().map(|t| t.to_vec());
        let tab_group_token = tab_group.token();
        let mut tab_state_changed = false;
        if tab_titles.is_some() || state.groups.sibling_wids(wid).is_some() {
            let (changed, tab_effects) = Self::update_tab_state(
                state,
                Some(wid),
                tab_titles.as_deref(),
                tab_group_token,
                newly_tracked && was_just_created,
            );
            effects.extend(tab_effects);
            tab_state_changed = changed;
        }

        if newly_tracked
            && !state.carried.pending_group_inheritance.contains_key(&wid)
            && let Some(replaced) = replaced_on_arrival
            && state.held.contains(&replaced)
            && let Some(replaced_win) = state.window(replaced)
            && !state.tab_window(replaced_win).is_fullscreen
            && state
                .window(wid)
                .is_some_and(|w| !state.tab_window(w).is_fullscreen)
        {
            let members = state
                .groups
                .sibling_wids(replaced)
                .map(|s| s.to_vec())
                .unwrap_or_else(|| vec![replaced]);
            state.carried.pending_group_inheritance.insert(wid, members);
        }

        if newly_tracked
            && let Some(inherited) = state.carried.pending_group_inheritance.remove(&wid)
        {
            let members: Vec<WindowId> = inherited
                .into_iter()
                .filter(|&m| state.window(m).is_some_and(|w| w.pid == window.pid))
                .collect();
            if !members.is_empty() {
                let mut all_members = vec![wid];
                all_members.extend(members.iter().copied());
                if let Some(already) = state.groups.sibling_wids(wid) {
                    all_members.extend_from_slice(already);
                }
                let (_, logs) = state.form_group(&all_members, wid, "mintedTabSwitch");
                effects.extend(logs.into_iter().map(ReducerEffect::Log));
                let mut ws_query = vec![wid];
                ws_query.extend(members);
                effects.push(ReducerEffect::QueryWindowServerState { wids: ws_query });
                effects.extend(Self::apply_focus_and_bump(
                    state,
                    wid,
                    Some(state.now),
                    AttentionWriteSource::StructuralRepair,
                ));
                if let Some(gid) = state.groups.group_id(wid)
                    && let Some(all) = state.groups.members_by_group.get(&gid).cloned()
                {
                    Self::show_as_group_representative(state, wid, &all, &mut effects);
                }
            }
        }

        if newly_tracked
            && just_created
            && !adopted_as_inactive_tab
            && let Some(gid) = state.groups.group_id(wid)
            && state.window(wid).is_some_and(|w| !w.space_ids.is_empty())
        {
            effects.extend(Self::apply_focus_and_bump(
                state,
                wid,
                Some(state.now),
                AttentionWriteSource::StructuralRepair,
            ));
            if let Some(members) = state.groups.members_by_group.get(&gid).cloned() {
                Self::show_as_group_representative(state, wid, &members, &mut effects);
            }
        }

        if newly_tracked {
            let nd = if adopted_as_inactive_tab || was_removed_while_untracked {
                None
            } else {
                Some(wid)
            };
            effects.extend(Self::reconcile(state, nd));
        }

        if newly_tracked && adopted_as_inactive_tab {
            effects.extend(Self::reconcile_tabs_for_app_effects(state, window.pid));
        }

        if newly_tracked {
            let app_name = state
                .apps
                .get(&window.pid)
                .and_then(|a| a.state.localized_name.as_deref())
                .unwrap_or("?");
            let w_now = state.window(wid);
            effects.push(ReducerEffect::Log(format!(
                "discovered new#{wid} app={app_name} axTitles={tab_titles:?} isTabbed={} sp{:?}",
                w_now.is_some_and(|w| state.is_tabbed(w)),
                w_now.map(|w| w.space_ids.as_slice()).unwrap_or(&[])
            )));
            effects.push(ReducerEffect::RefreshUi {
                wids: vec![wid],
                only_while_switcher_open: false,
            });
        } else if tab_state_changed {
            effects.push(ReducerEffect::RefreshUi {
                wids: vec![wid],
                only_while_switcher_open: true,
            });
        }
        effects
    }

    fn title_and_tabs_read(
        state: &mut TrackedWindowState,
        wid: WindowId,
        tab_group: TabGroupObservation,
        reconcile_tabs: bool,
        changed_so_far: bool,
    ) -> Vec<ReducerEffect> {
        if state.window(wid).is_none() {
            return vec![];
        }
        let mut effects = Vec::new();
        let mut changed = changed_so_far;
        let mut tab_count_moved = false;
        if reconcile_tabs {
            tab_count_moved = Self::record_tab_observation(state, wid, &tab_group);
        }
        let tab_titles = tab_group.titles().map(|t| t.to_vec());
        let tab_group_token = tab_group.token();
        if reconcile_tabs && (tab_titles.is_some() || state.groups.sibling_wids(wid).is_some()) {
            let (tchanged, teffects) = Self::update_tab_state(
                state,
                Some(wid),
                tab_titles.as_deref(),
                tab_group_token,
                false,
            );
            effects.extend(teffects);
            if tchanged || tab_count_moved {
                changed = true;
                effects.extend(Self::reconcile(state, None));
            }
        }
        if reconcile_tabs
            && tab_group == TabGroupObservation::Standalone
            && state.groups.group_id(wid).is_some()
            && let Some(sibling_wid) = Self::standalone_split_sibling(state, wid)
        {
            effects.push(ReducerEffect::QueryWindowServerState {
                wids: vec![wid, sibling_wid],
            });
            effects.push(ReducerEffect::ScheduleStandaloneTabCheck {
                wid,
                sibling_wid,
                attempt: 0,
            });
        }
        if changed {
            effects.push(ReducerEffect::RefreshUi {
                wids: vec![wid],
                only_while_switcher_open: true,
            });
        }
        effects
    }

    fn standalone_split_sibling(state: &TrackedWindowState, wid: WindowId) -> Option<WindowId> {
        let window = state.window(wid)?;
        if !window.is_ordered_in {
            return None;
        }
        let spaces = window.space_membership_observation.space_ids()?;
        if spaces.is_empty() {
            return None;
        }
        let mut siblings = state.groups.sibling_wids(wid)?.to_vec();
        siblings.sort_unstable();
        siblings.into_iter().find(|&sw| {
            if sw == wid {
                return false;
            }
            let Some(sib) = state.window(sw) else {
                return false;
            };
            if !sib.is_ordered_in {
                return false;
            }
            let Some(sib_spaces) = sib.space_membership_observation.space_ids() else {
                return false;
            };
            sib_spaces.iter().any(|s| spaces.contains(s))
        })
    }

    fn window_server_state_read(
        state: &mut TrackedWindowState,
        snapshots: &[WsWindowSnapshot],
    ) -> Vec<ReducerEffect> {
        let mut changed_any = false;
        let mut to_capture = Vec::new();
        let mut focus_repairs = Vec::new();
        let mut rereads = Vec::new();
        for snap in snapshots {
            let Some(i) = state.window_index(snap.wid) else {
                continue;
            };
            let mut changed = state.windows[i].position != Some(snap.position)
                || state.windows[i].size != Some(snap.size)
                || state.windows[i].is_fullscreen != snap.is_fullscreen
                || (state.windows[i].is_ordered_in != snap.is_visible
                    && !(!snap.is_visible
                        && snap.is_minimized
                        && !state.carried.off_screen.contains(&snap.wid)));
            state.windows[i].position = Some(snap.position);
            state.windows[i].size = Some(snap.size);
            state.windows[i].is_fullscreen = snap.is_fullscreen;
            state.windows[i].is_fullscreen_mirrored = false;
            let was_phantom = state.is_phantom(&state.windows[i]);
            let stale_restore_pair = !snap.is_visible
                && snap.is_minimized
                && !state.carried.off_screen.contains(&snap.wid);
            if !stale_restore_pair {
                state.windows[i].is_ordered_in = snap.is_visible;
            }
            if (state.windows[i].alpha - snap.alpha).abs() > f32::EPSILON {
                state.windows[i].alpha = snap.alpha;
                changed = true;
            }
            if snap.is_visible && snap.alpha == 0.0 {
                let done = state
                    .carried
                    .transparent_rereads
                    .get(&snap.wid)
                    .copied()
                    .unwrap_or(0);
                if done < Self::TRANSPARENT_REREAD_LIMIT {
                    state.carried.transparent_rereads.insert(snap.wid, done + 1);
                    rereads.push(snap.wid);
                }
            } else {
                state.carried.transparent_rereads.remove(&snap.wid);
            }
            let now_phantom = state.is_phantom(&state.windows[i]);
            if now_phantom != was_phantom && !state.windows[i].is_windowless_app {
                let pid = state.windows[i].pid;
                if was_phantom {
                    focus_repairs.push(ReducerEffect::RemoveWindowlessPlaceholder { pid });
                } else if !Self::app_has_real_window(state, pid) {
                    focus_repairs.push(ReducerEffect::AddWindowlessPlaceholder { pid });
                }
                changed = true;
            }
            if state.windows[i].is_minimized != snap.is_minimized
                && (!snap.is_minimized || state.carried.off_screen.contains(&snap.wid))
            {
                state.windows[i].is_minimized = snap.is_minimized;
                changed = true;
                if snap.is_minimized {
                    focus_repairs.extend(Self::refront_after_focused_window_unavailable(
                        state, snap.wid,
                    ));
                }
            }
            if changed {
                changed_any = true;
                if snap.is_visible {
                    to_capture.push(snap.wid);
                }
            }
        }
        let later = if rereads.is_empty() {
            vec![]
        } else {
            vec![ReducerEffect::QueryWindowServerStateLater { wids: rereads }]
        };
        if !changed_any {
            return later;
        }
        let mut effects = focus_repairs;
        effects.extend(Self::reconcile(state, None));
        effects.extend(later);
        effects.push(ReducerEffect::RefreshUi {
            wids: to_capture,
            only_while_switcher_open: true,
        });
        effects
    }

    fn spaces_synced(
        state: &mut TrackedWindowState,
        window_to_spaces: &HashMap<WindowId, Vec<SpaceId>>,
        queried: &HashSet<WindowId>,
        answered: &HashSet<WindowId>,
        placed_by_window_server: &HashSet<WindowId>,
        topology_changed: bool,
    ) -> Vec<ReducerEffect> {
        let mut effects = Vec::new();
        let mut changed = topology_changed;
        let snapshot: Vec<(WindowId, Pid, Vec<SpaceId>)> = state
            .windows
            .iter()
            .filter_map(|w| w.wid.map(|wid| (wid, w.pid, w.space_ids.clone())))
            .collect();
        for (wid, pid, cur_spaces) in snapshot {
            let ids = window_to_spaces.get(&wid);
            let scoped_answer = queried.contains(&wid) && answered.contains(&wid);
            let positive_enum = ids.is_some_and(|v| !v.is_empty());
            if !scoped_answer && !positive_enum {
                continue;
            }
            if ids.is_some_and(|v| v.is_empty()) && placed_by_window_server.contains(&wid) {
                effects.push(ReducerEffect::Log(format!(
                    "spacesSync keepPlaced #{wid} sp{cur_spaces:?}"
                )));
                continue;
            }
            let Some(ids) = ids else { continue };
            let (sp_changed, unphantomed) = state.apply_window_spaces(wid, ids);
            effects.push(ReducerEffect::UpdateScreenId(wid));
            if unphantomed {
                effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid });
            }
            if sp_changed {
                changed = true;
            }
        }
        if !changed {
            return effects;
        }
        effects.extend(Self::reconcile(state, None));
        effects.push(ReducerEffect::RefreshUi {
            wids: vec![],
            only_while_switcher_open: true,
        });
        effects
    }

    fn cgs_window_lists_read(
        state: &mut TrackedWindowState,
        visible: &HashSet<WindowId>,
        all: &HashSet<WindowId>,
        queried: &HashSet<WindowId>,
    ) -> Vec<ReducerEffect> {
        let mut effects = Vec::new();
        let mut changed = Vec::new();
        for i in 0..state.windows.len() {
            let Some(wid) = state.windows[i].wid else {
                continue;
            };
            if wid == u32::MAX || (!queried.contains(&wid) && !all.contains(&wid)) {
                continue;
            }
            let ws = state.window_state(&state.windows[i]);
            let app_st = state.app_state(state.windows[i].pid);
            let verdict = PhantomWindowDetector::cgs_verdict(
                &ws,
                &app_st,
                visible.contains(&wid),
                all.contains(&wid),
                state.windows[i].is_ordered_in,
                state.windows[i].alpha,
                &state.visible_spaces,
            );
            let before = state.is_phantom(&state.windows[i]);
            state.windows[i].cgs_phantom_latch = verdict;
            let after = state.is_phantom(&state.windows[i]);
            if after != before {
                effects.push(ReducerEffect::Log(format!(
                    "PhantomDetect flip {} isPhantom={after}",
                    state.windows[i].id
                )));
                let pid = state.windows[i].pid;
                let is_wl = state.windows[i].is_windowless_app;
                if before && !is_wl {
                    effects.push(ReducerEffect::RemoveWindowlessPlaceholder { pid });
                }
                if !before && !is_wl && !Self::app_has_real_window(state, pid) {
                    effects.push(ReducerEffect::AddWindowlessPlaceholder { pid });
                }
                changed.push(wid);
            }
        }
        if !changed.is_empty() {
            effects.push(ReducerEffect::RefreshUi {
                wids: changed,
                only_while_switcher_open: false,
            });
        }
        effects
    }

    fn app_has_real_window(state: &TrackedWindowState, pid: Pid) -> bool {
        state
            .windows
            .iter()
            .any(|w| w.pid == pid && !w.is_windowless_app && !state.is_phantom(w))
    }

    fn hold_release_check(
        state: &mut TrackedWindowState,
        wid: WindowId,
        attempt: usize,
    ) -> Vec<ReducerEffect> {
        if !state.held.contains(&wid) {
            return vec![];
        }
        let Some(window) = state.window(wid).cloned() else {
            state.held.remove(&wid);
            return vec![];
        };
        let same_app: Vec<TabWindow> = state
            .windows
            .iter()
            .filter(|w| w.pid == window.pid && w.wid.is_some())
            .map(|w| state.tab_window(w))
            .collect();
        let tab_win = state.tab_window(&window);
        if !TabGroupResolver::should_release_hold(
            state.is_tabbed(&window),
            TabGroupResolver::has_presentable_replacement(&tab_win, &same_app),
            attempt >= Self::HOLD_RELEASE_MAX_ATTEMPTS,
        ) {
            return vec![ReducerEffect::ScheduleHoldReleaseCheck {
                wid,
                attempt: attempt + 1,
            }];
        }
        state.held.remove(&wid);
        if state.is_tabbed(&window) {
            vec![]
        } else {
            vec![ReducerEffect::RefreshUi {
                wids: vec![wid],
                only_while_switcher_open: true,
            }]
        }
    }

    fn drag_out_check(
        state: &mut TrackedWindowState,
        wid: WindowId,
        previous_rep_wid: WindowId,
        attempt: usize,
    ) -> Vec<ReducerEffect> {
        let Some(window) = state.window(wid).cloned() else {
            return vec![];
        };
        let Some(prev_rep) = state.window(previous_rep_wid).cloned() else {
            return vec![];
        };
        let Some(gid) = state.groups.group_id(wid) else {
            return vec![];
        };
        if state.groups.group_id(previous_rep_wid) != Some(gid) {
            return vec![];
        }
        let members: HashSet<WindowId> = state
            .groups
            .members_by_group
            .get(&gid)
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default();
        match TabGroupResolver::drag_out_verdict(
            &state.tab_window(&window),
            &state.tab_window(&prev_rep),
            &members,
            attempt > 0,
        ) {
            Some(true) => {
                let mut effects = vec![ReducerEffect::Log(format!(
                    "dragOut confirmed #{wid} left the group of #{previous_rep_wid}"
                ))];
                effects.extend(
                    state
                        .remove_from_group(wid, "dragOut")
                        .into_iter()
                        .map(ReducerEffect::Log),
                );
                effects.push(ReducerEffect::RefreshUi {
                    wids: vec![wid, previous_rep_wid],
                    only_while_switcher_open: true,
                });
                effects
            }
            Some(false) => vec![],
            None => {
                if attempt < Self::DRAG_OUT_MAX_ATTEMPTS {
                    vec![ReducerEffect::ScheduleDragOutCheck {
                        wid,
                        previous_rep_wid,
                        attempt: attempt + 1,
                    }]
                } else {
                    vec![]
                }
            }
        }
    }

    fn standalone_tab_check(
        state: &mut TrackedWindowState,
        wid: WindowId,
        sibling_wid: WindowId,
        attempt: usize,
    ) -> Vec<ReducerEffect> {
        let Some(window) = state.window(wid).cloned() else {
            return vec![];
        };
        let Some(sibling) = state.window(sibling_wid).cloned() else {
            return vec![];
        };
        let Some(gid) = state.groups.group_id(wid) else {
            return vec![];
        };
        if state.groups.group_id(sibling_wid) != Some(gid)
            || window.tab_group_observation != TabGroupObservation::Standalone
        {
            return vec![];
        }
        if attempt == 0 {
            return vec![
                ReducerEffect::QueryWindowServerState {
                    wids: vec![wid, sibling_wid],
                },
                ReducerEffect::ScheduleStandaloneTabCheck {
                    wid,
                    sibling_wid,
                    attempt: 1,
                },
            ];
        }
        let Some(spaces) = window.space_membership_observation.space_ids() else {
            return vec![];
        };
        let Some(sib_spaces) = sibling.space_membership_observation.space_ids() else {
            return vec![];
        };
        if !window.is_ordered_in
            || !sibling.is_ordered_in
            || spaces.is_empty()
            || !sib_spaces.iter().any(|s| spaces.contains(s))
            || state.tab_window(&window).is_fullscreen
            || state.tab_window(&sibling).is_fullscreen
        {
            return vec![];
        }
        let (Some(size), Some(pos), Some(sib_size), Some(sib_pos)) =
            (window.size, window.position, sibling.size, sibling.position)
        else {
            return vec![];
        };
        if size == sib_size && pos == sib_pos {
            return vec![];
        }
        let mut effects = vec![ReducerEffect::Log(format!(
            "standalone split confirmed #{wid} from group peer #{sibling_wid}"
        ))];
        effects.extend(
            state
                .remove_from_group(wid, "standaloneSplit")
                .into_iter()
                .map(ReducerEffect::Log),
        );
        if let Some(i) = state.window_index(wid) {
            state.windows[i].tab_count = 0;
        }
        effects.extend(Self::reconcile(state, None));
        effects.push(ReducerEffect::RefreshUi {
            wids: vec![wid, sibling_wid],
            only_while_switcher_open: true,
        });
        effects
    }

    pub fn reconcile(
        state: &mut TrackedWindowState,
        newly_discovered: Option<WindowId>,
    ) -> Vec<ReducerEffect> {
        let mut effects = Vec::new();
        Self::infer_tab_groups_by_geometry(state, newly_discovered, &mut effects);
        Self::normalize_group_visibility(state, &mut effects);
        Self::mirror_active_tab_state_to_inactive_tabs(state);
        effects
    }

    fn infer_tab_groups_by_geometry(
        state: &mut TrackedWindowState,
        newly_discovered: Option<WindowId>,
        effects: &mut Vec<ReducerEffect>,
    ) {
        let candidates: Vec<TabWindow> = state
            .windows
            .iter()
            .filter(|w| !w.is_windowless_app && !w.is_minimized && w.wid.is_some() && w.size.is_some())
            .map(|w| state.tab_window(w))
            .collect();
        if candidates.len() <= 1 {
            return;
        }
        let candidate_wids: HashSet<WindowId> = candidates.iter().map(|c| c.wid).collect();
        for group in TabGroupResolver::geometry_groups(&candidates, newly_discovered) {
            if !candidate_wids.contains(&group.visible_wid) {
                continue;
            }
            let background: Vec<WindowId> = group
                .background_wids
                .into_iter()
                .filter(|&wid| {
                    if !candidate_wids.contains(&wid) {
                        return false;
                    }
                    if let Some(existing) = state.groups.group_id(wid)
                        && Some(existing) != state.groups.group_id(group.visible_wid)
                        && let Some(&rep) = state.groups.representative_by_group.get(&existing)
                        && rep != wid
                        && state.window(rep).is_some_and(|rw| !rw.space_ids.is_empty())
                    {
                        return false;
                    }
                    true
                })
                .collect();
            if background.is_empty() {
                continue;
            }
            let mut wids = vec![group.visible_wid];
            wids.extend(background.iter().copied());
            let visible_tab = state.window(group.visible_wid).map(|w| state.tab_window(w));
            let mut idx = 0;
            while idx < wids.len() {
                let w = wids[idx];
                idx += 1;
                if let Some(sibs) = state.groups.sibling_wids(w).map(|s| s.to_vec()) {
                    for m in sibs {
                        if wids.contains(&m) {
                            continue;
                        }
                        if let Some(vt) = visible_tab.as_ref()
                            && let Some(member) = state.window(m)
                            && TabGroupResolver::is_shown_elsewhere(&state.tab_window(member), vt)
                        {
                            continue;
                        }
                        wids.push(m);
                    }
                }
            }
            let (_, logs) = state.form_group(&wids, group.visible_wid, "geometry");
            effects.extend(logs.into_iter().map(ReducerEffect::Log));
            if Some(group.visible_wid) == newly_discovered {
                effects.push(ReducerEffect::Log(format!(
                    "bumpElectedVisible #{} (newlyDiscovered took over group)",
                    group.visible_wid
                )));
                effects.extend(Self::apply_focus_and_bump(
                    state,
                    group.visible_wid,
                    Some(state.now),
                    AttentionWriteSource::StructuralRepair,
                ));
            }
            let Some(visible_spaces) = state.window(group.visible_wid).map(|v| {
                (
                    v.space_ids.clone(),
                    v.space_indexes.clone(),
                    v.is_on_all_spaces,
                )
            }) else {
                continue;
            };
            for &wid in &background {
                if let Some(i) = state.window_index(wid) {
                    state.windows[i].space_ids = visible_spaces.0.clone();
                    state.windows[i].space_indexes = visible_spaces.1.clone();
                    state.windows[i].is_on_all_spaces = visible_spaces.2;
                    state.windows[i].space_is_borrowed = !visible_spaces.0.is_empty();
                }
            }
        }
    }

    fn normalize_group_visibility(
        state: &mut TrackedWindowState,
        effects: &mut Vec<ReducerEffect>,
    ) {
        let mut group_entries: Vec<(usize, Vec<WindowId>)> = state
            .groups
            .members_by_group
            .iter()
            .map(|(&gid, wids)| (gid, wids.clone()))
            .collect();
        group_entries.sort_by_key(|(gid, _)| *gid);
        for (_, wids) in group_entries {
            let members: Vec<TrackedWindow> = wids
                .iter()
                .filter_map(|&w| state.window(w).cloned())
                .collect();
            if members.len() <= 1 {
                continue;
            }
            let tab_members: Vec<TabWindow> =
                members.iter().map(|m| state.tab_window(m)).collect();
            let Some(rep_wid) = TabGroupResolver::group_representative(&tab_members) else {
                continue;
            };
            let Some(rep) = members.iter().find(|m| m.wid == Some(rep_wid)) else {
                continue;
            };
            for wid in TabGroupResolver::members_that_left_group(
                &state.tab_window(rep),
                &tab_members,
            ) {
                effects.extend(
                    state
                        .remove_from_group(wid, "leftFullscreenGroup")
                        .into_iter()
                        .map(ReducerEffect::Log),
                );
            }
            let (_, logs) = state.set_group_representative(rep_wid, "normalize");
            effects.extend(logs.into_iter().map(ReducerEffect::Log));
            Self::show_as_group_representative(state, rep_wid, &wids, effects);
            if let Some(rep_spaces) = state.window(rep_wid).map(|w| w.space_ids.clone())
                && !rep_spaces.is_empty()
            {
                for &wid in &wids {
                    if wid == rep_wid {
                        continue;
                    }
                    if let Some(i) = state.window_index(wid)
                        && state.windows[i].space_ids.is_empty()
                    {
                        state.windows[i].space_ids = rep_spaces.clone();
                        state.windows[i].space_indexes = rep_spaces
                            .iter()
                            .filter_map(|sid| state.space_index_by_id.get(sid).copied())
                            .collect();
                        state.windows[i].is_on_all_spaces = rep_spaces.len() > 1;
                        state.windows[i].space_is_borrowed = true;
                        effects.push(ReducerEffect::UpdateScreenId(wid));
                    }
                }
            }
        }
    }

    fn show_as_group_representative(
        state: &mut TrackedWindowState,
        rep_wid: WindowId,
        member_wids: &[WindowId],
        effects: &mut Vec<ReducerEffect>,
    ) {
        let Some(ri) = state.window_index(rep_wid) else {
            return;
        };
        if state.windows[ri].space_ids.is_empty() {
            let last_left = state.windows[ri].last_left_space_id;
            let src = member_wids
                .iter()
                .filter_map(|&mw| state.window(mw))
                .find(|m| {
                    m.wid != Some(rep_wid)
                        && !m.space_ids.is_empty()
                        && last_left.is_none_or(|ll| m.space_ids.contains(&ll))
                })
                .map(|m| {
                    (
                        m.space_ids.clone(),
                        m.space_indexes.clone(),
                        m.is_on_all_spaces,
                    )
                });
            if let Some((sp_ids, sp_idx, all_sp)) = src {
                state.windows[ri].space_ids = sp_ids;
                state.windows[ri].space_indexes = sp_idx;
                state.windows[ri].is_on_all_spaces = all_sp;
                state.windows[ri].space_is_borrowed = true;
            }
        }
        state.windows[ri].cgs_phantom_latch = false;
        if !state.windows[ri].has_thumbnail
            && let Some(src_wid) = member_wids
                .iter()
                .filter_map(|&mw| state.window(mw))
                .find(|m| m.has_thumbnail)
                .and_then(|m| m.wid)
        {
            state.windows[ri].has_thumbnail = true;
            effects.push(ReducerEffect::CopyThumbnail {
                from: src_wid,
                to: rep_wid,
            });
        }
    }

    fn mirror_active_tab_state_to_inactive_tabs(state: &mut TrackedWindowState) {
        let updates: Vec<(usize, bool, bool)> = state
            .windows
            .iter()
            .enumerate()
            .filter(|(_, w)| state.is_tabbed(w))
            .filter_map(|(i, w)| {
                state
                    .active_tab_sibling(w)
                    .map(|active| (i, active.is_fullscreen, active.is_minimized))
            })
            .collect();
        for (i, is_fs, is_min) in updates {
            if state.windows[i].is_fullscreen != is_fs {
                state.windows[i].is_fullscreen = is_fs;
                state.windows[i].is_fullscreen_mirrored = is_fs;
            }
            state.windows[i].is_minimized = is_min;
        }
    }

    fn record_tab_observation(
        state: &mut TrackedWindowState,
        wid: WindowId,
        observation: &TabGroupObservation,
    ) -> bool {
        let Some(i) = state.window_index(wid) else {
            return false;
        };
        let before = state.windows[i].tab_count;
        if *observation != TabGroupObservation::Unknown {
            state.windows[i].tab_group_observation = observation.clone();
        }
        if *observation == TabGroupObservation::Standalone {
            state.windows[i].untracked_tab_titles.clear();
        }
        if let Some(titles) = observation.titles()
            && titles.len() > 1
        {
            state.windows[i].tab_count = titles.len();
        } else if *observation == TabGroupObservation::Standalone
            && state.groups.group_id(wid).is_none()
        {
            state.windows[i].tab_count = 0;
        }
        state.windows[i].tab_count != before
    }

    pub fn update_tab_state(
        state: &mut TrackedWindowState,
        active_wid: Option<WindowId>,
        sibling_titles: Option<&[String]>,
        tab_group_token: Option<TabGroupToken>,
        active_is_newly_discovered: bool,
    ) -> (bool, Vec<ReducerEffect>) {
        let mut effects = Vec::new();
        let mut changed = false;
        let Some(titles) = sibling_titles else {
            let siblings = active_wid
                .and_then(|w| state.groups.sibling_wids(w))
                .unwrap_or(&[]);
            effects.push(ReducerEffect::Log(format!(
                "updateState active#{} nilTitles keptGroup siblings={siblings:?}",
                active_wid.unwrap_or(0)
            )));
            return (changed, effects);
        };
        let Some(active_wid) = active_wid else {
            return (changed, effects);
        };
        let Some(index) = state.window_index(active_wid) else {
            return (changed, effects);
        };
        let pid = state.windows[index].pid;
        state.groups.record_token(tab_group_token, active_wid);
        let active_snap = state.tab_window(&state.windows[index]);
        let same_app: Vec<TabWindow> = state
            .windows
            .iter()
            .filter(|w| w.pid == pid && w.wid.is_some())
            .map(|w| state.tab_window(w))
            .collect();
        let matched = TabGroupResolver::match_siblings(
            &active_snap,
            titles,
            &same_app,
            active_is_newly_discovered,
        );
        let titles_named_nothing = titles.len() > 1 && matched.matched_wids.is_empty();
        state.windows[index].untracked_tab_titles = matched.untracked_titles.clone();
        if !matched.untracked_titles.is_empty() {
            effects.push(ReducerEffect::DiscoverInactiveTabs {
                requester_wid: active_wid,
            });
        }
        if matched.sibling_wids.len() > 1 {
            let member_snaps: Vec<TabWindow> = matched
                .sibling_wids
                .iter()
                .filter_map(|&w| state.window(w))
                .map(|w| state.tab_window(w))
                .collect();
            let rep_wid = TabGroupResolver::group_representative(&member_snaps).unwrap_or(active_wid);
            let (fchanged, logs) = state.form_group(&matched.sibling_wids, rep_wid, "axTitles");
            effects.extend(logs.into_iter().map(ReducerEffect::Log));
            if fchanged {
                changed = true;
            }
        } else if !titles_named_nothing && state.groups.group_id(active_wid).is_some() {
            effects.extend(
                state
                    .remove_from_group(active_wid, "axTitlesSolo")
                    .into_iter()
                    .map(ReducerEffect::Log),
            );
            changed = true;
        }
        if let Some((sp_ids, sp_idx, all_sp)) = state.window(active_wid).map(|a| {
            (
                a.space_ids.clone(),
                a.space_indexes.clone(),
                a.is_on_all_spaces,
            )
        }) {
            for &wid in &matched.matched_wids {
                if let Some(i) = state.window_index(wid) {
                    if state.windows[i].space_ids != sp_ids {
                        changed = true;
                    }
                    state.windows[i].space_ids = sp_ids.clone();
                    state.windows[i].space_indexes = sp_idx.clone();
                    state.windows[i].is_on_all_spaces = all_sp;
                    state.windows[i].space_is_borrowed = !sp_ids.is_empty();
                }
            }
        }
        if !titles_named_nothing {
            for &wid in &matched.to_untab_wids {
                if state.groups.group_id(wid).is_some() {
                    effects.extend(
                        state
                            .remove_from_group(wid, "axUntab")
                            .into_iter()
                            .map(ReducerEffect::Log),
                    );
                    changed = true;
                }
            }
        }
        (changed, effects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Rect, Size};

    #[test]
    fn window_destroyed_cleans_pending_and_refronts_frontmost_successor() {
        let mut s = TrackedWindowState {
            frontmost_pid: Some(10),
            ..Default::default()
        };
        let mut w1 = TrackedWindow::new(Some(100), 10);
        w1.size = Some(Size::new(800.0, 600.0));
        w1.space_ids = vec![1];
        w1.focused_at = 5.0;
        w1.last_focus_order = 0;
        let mut w2 = TrackedWindow::new(Some(101), 10);
        w2.size = Some(Size::new(800.0, 600.0));
        w2.space_ids = vec![1];
        w2.focused_at = 3.0;
        w2.last_focus_order = 1;
        s.windows = vec![w1, w2];
        let effects = WindowEventReducer::reduce(&mut s, ReducerInput::WindowDestroyed { wid: 100 });
        assert!(effects.contains(&ReducerEffect::RemoveWindow(100)));
        assert!(effects.contains(&ReducerEffect::ApplyFocus(101)));
    }

    #[test]
    fn dock_restore_ordered_in_clears_minimized_and_defers_capture() {
        let mut s = TrackedWindowState::default();
        let mut w = TrackedWindow::new(Some(200), 10);
        w.is_minimized = true;
        w.size = Some(Size::new(500.0, 400.0));
        s.windows = vec![w];
        let effects = WindowEventReducer::reduce(
            &mut s,
            ReducerInput::WindowOrderedIn {
                wid: 200,
                now: 10.0,
                in_space_transition: false,
            },
        );
        assert!(!s.windows[0].is_minimized);
        assert!(s.windows[0].is_ordered_in);
        assert!(effects.contains(&ReducerEffect::DeferCaptureUntilRestoreEnds { wid: 200 }));
        let _ = Rect::ZERO;
    }
}
