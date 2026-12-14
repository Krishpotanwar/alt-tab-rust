use crate::types::{
    IngressSequence, MonotonicTimestamp, Pid, ProcessGeneration, Timestamp, WindowId,
    WindowIdentity,
};
use crate::window_state::ReducerInput;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectedAttentionKind {
    ClickActivation,
    ClickReactivation,
    CommandBacktick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticAttentionOffer {
    pub process: ProcessGeneration,
    pub wid: WindowId,
    pub sequence: IngressSequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusedWindowFact {
    pub observed: WindowIdentity,
    pub target: WindowIdentity,
    pub sequence: IngressSequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionNamer {
    Click,
    App,
    ActivationRead,
}

impl AttentionNamer {
    pub fn carries_front_process(self) -> bool {
        self == Self::Click
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurrentUserContext {
    Unknown,
    Application(ProcessGeneration),
    Window(WindowIdentity),
}

impl CurrentUserContext {
    pub fn pid(self) -> Option<Pid> {
        match self {
            Self::Unknown => None,
            Self::Application(p) => Some(p.pid),
            Self::Window(w) => Some(w.process.pid),
        }
    }

    pub fn wid(self) -> Option<WindowId> {
        match self {
            Self::Window(w) => Some(w.wid),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AttentionModelState {
    pub live_generations: HashMap<Pid, ProcessGeneration>,
    pub front_process: Option<ProcessGeneration>,
    pub focused_window: HashMap<ProcessGeneration, FocusedWindowFact>,
    pub awaiting_window: bool,
}

impl AttentionModelState {
    pub fn visible_front(&self) -> Option<WindowIdentity> {
        self.visible_front_fact().map(|f| f.target)
    }

    pub fn visible_front_fact(&self) -> Option<FocusedWindowFact> {
        if self.awaiting_window {
            None
        } else {
            self.front_process
                .and_then(|p| self.focused_window.get(&p).copied())
        }
    }

    pub fn current_user_context(&self) -> CurrentUserContext {
        let Some(front) = self.front_process else {
            return CurrentUserContext::Unknown;
        };
        let Some(vis) = self.visible_front() else {
            return CurrentUserContext::Application(front);
        };
        CurrentUserContext::Window(vis)
    }

    pub fn last_attended_window(&self, pid: Pid) -> Option<WindowIdentity> {
        let process = self.live_generations.get(&pid)?;
        self.focused_window.get(process).map(|f| f.target)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionModelInput {
    ProcessStarted(ProcessGeneration),
    ProcessExited(ProcessGeneration),
    WindowInvalidated(WindowId),
    FrontProcessChanged {
        process: ProcessGeneration,
        answer_pending: bool,
        verify_window: bool,
    },
    Named {
        namer: AttentionNamer,
        observed: WindowIdentity,
        representative: Option<WindowIdentity>,
        sequence: IngressSequence,
    },
    FocusedWindowUnknown(ProcessGeneration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionIgnoreReason {
    StaleGeneration,
    StaleSequence,
    Ineligible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionModelDecision {
    Front(WindowIdentity),
    Recorded(WindowIdentity),
    ReadFocusedWindow(ProcessGeneration),
    Ignored(AttentionIgnoreReason),
    None,
}

/// Pure two-level attention kernel (`frontProcess` + `focusedWindow[process]`).
pub enum AttentionModel {}

impl AttentionModel {
    pub fn reduce(
        state: &mut AttentionModelState,
        input: AttentionModelInput,
    ) -> AttentionModelDecision {
        match input {
            AttentionModelInput::ProcessStarted(process) => {
                if let Some(&prev) = state.live_generations.get(&process.pid)
                    && prev != process
                {
                    Self::forget(state, prev);
                }
                state.live_generations.insert(process.pid, process);
                AttentionModelDecision::None
            }
            AttentionModelInput::ProcessExited(process) => {
                if !Self::is_live(state, process) {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleGeneration);
                }
                state.live_generations.remove(&process.pid);
                Self::forget(state, process);
                AttentionModelDecision::None
            }
            AttentionModelInput::WindowInvalidated(wid) => {
                state
                    .focused_window
                    .retain(|_, f| f.observed.wid != wid && f.target.wid != wid);
                AttentionModelDecision::None
            }
            AttentionModelInput::FrontProcessChanged {
                process,
                answer_pending,
                verify_window,
            } => {
                if !Self::is_live(state, process) {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleGeneration);
                }
                let same_visit = state.front_process == Some(process);
                if same_visit && state.visible_front().is_some() && !answer_pending {
                    return AttentionModelDecision::None;
                }
                let needs_confirmation = verify_window || (same_visit && state.awaiting_window);
                state.front_process = Some(process);
                if !answer_pending
                    && !needs_confirmation
                    && let Some(fact) = state.focused_window.get(&process).copied()
                {
                    state.awaiting_window = false;
                    return AttentionModelDecision::Front(fact.target);
                }
                state.awaiting_window = true;
                if answer_pending {
                    AttentionModelDecision::None
                } else {
                    AttentionModelDecision::ReadFocusedWindow(process)
                }
            }
            AttentionModelInput::Named {
                namer,
                observed,
                representative,
                sequence,
            } => {
                if !Self::is_live(state, observed.process) {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleGeneration);
                }
                let Some(target) = Self::eligible(observed, representative) else {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::Ineligible);
                };
                let process = target.process;
                if let Some(existing) = state.focused_window.get(&process)
                    && sequence < existing.sequence
                {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleSequence);
                }
                let before = state.visible_front_fact();
                if namer == AttentionNamer::ActivationRead
                    && state.front_process == Some(process)
                    && before.is_some()
                {
                    return AttentionModelDecision::None;
                }
                if namer.carries_front_process() {
                    state.front_process = Some(process);
                }
                state.focused_window.insert(
                    process,
                    FocusedWindowFact {
                        observed,
                        target,
                        sequence,
                    },
                );
                if state.front_process != Some(process) {
                    return AttentionModelDecision::Recorded(target);
                }
                state.awaiting_window = false;
                if Self::repeats(before, observed, target) {
                    AttentionModelDecision::Recorded(target)
                } else {
                    AttentionModelDecision::Front(target)
                }
            }
            AttentionModelInput::FocusedWindowUnknown(process) => {
                if !Self::is_live(state, process) {
                    return AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleGeneration);
                }
                AttentionModelDecision::None
            }
        }
    }

    fn repeats(
        before: Option<FocusedWindowFact>,
        observed: WindowIdentity,
        target: WindowIdentity,
    ) -> bool {
        before.is_some_and(|b| b.target == target && b.observed == observed)
    }

    fn forget(state: &mut AttentionModelState, process: ProcessGeneration) {
        state.focused_window.remove(&process);
        if state.front_process == Some(process) {
            state.front_process = None;
        }
    }

    fn eligible(
        observed: WindowIdentity,
        representative: Option<WindowIdentity>,
    ) -> Option<WindowIdentity> {
        let rep = representative?;
        if rep.process == observed.process {
            Some(rep)
        } else {
            None
        }
    }

    fn is_live(state: &AttentionModelState, process: ProcessGeneration) -> bool {
        state.live_generations.get(&process.pid).copied() == Some(process)
    }
}

/// Per-process burst settling policy so multi-step app raise bursts commit only the final window.
#[derive(Debug, Default)]
pub struct AttentionSettlePolicy {
    pending: HashMap<Pid, SemanticAttentionOffer>,
}

impl AttentionSettlePolicy {
    pub const USER_SETTLE: Timestamp = 0.06;
    pub const PROGRAMMATIC_SETTLE: Timestamp = 0.4;
    pub const RECENT_INPUT_HORIZON: Timestamp = 0.5;

    pub fn settle_duration(recent_input_age: Timestamp) -> Timestamp {
        if recent_input_age <= Self::RECENT_INPUT_HORIZON {
            Self::USER_SETTLE
        } else {
            Self::PROGRAMMATIC_SETTLE
        }
    }

    pub fn offer(
        &mut self,
        offer: SemanticAttentionOffer,
        now: Timestamp,
        settle: Timestamp,
    ) -> (Timestamp, IngressSequence) {
        self.pending.insert(offer.process.pid, offer);
        (now + settle, offer.sequence)
    }

    pub fn fire(&mut self, pid: Pid, token: IngressSequence) -> Option<SemanticAttentionOffer> {
        let entry = self.pending.get(&pid).copied()?;
        if entry.sequence != token {
            return None;
        }
        self.pending.remove(&pid);
        Some(entry)
    }

    pub fn forget(&mut self, pid: Pid) {
        self.pending.remove(&pid);
    }
}

pub struct AttentionDriverContext<'a> {
    pub generation: &'a dyn Fn(Pid) -> Option<ProcessGeneration>,
    pub representative_of: &'a dyn Fn(WindowId) -> Option<WindowId>,
    pub frontmost_pid: &'a dyn Fn() -> Option<Pid>,
    pub answer_pending: &'a dyn Fn(Pid) -> bool,
    pub selection_snapshot: &'a dyn Fn() -> (u64, bool),
    pub on_other_space: &'a dyn Fn(WindowId) -> bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttentionOutcome {
    pub wid: Option<WindowId>,
    pub reason: &'static str,
    pub observed_wid: Option<WindowId>,
    pub read_pid: Option<Pid>,
}

impl Default for AttentionOutcome {
    fn default() -> Self {
        Self {
            wid: None,
            reason: "noInput",
            observed_wid: None,
            read_pid: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverviewOrigin {
    episode: u64,
    previous: Option<WindowIdentity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingOffer {
    offer: SemanticAttentionOffer,
    left: bool,
    overview: Option<OverviewOrigin>,
    is_settled: bool,
}

#[derive(Debug, Default)]
pub struct AttentionDriver {
    pub attention: AttentionModelState,
    attention_sequence: u64,
    visit_started: IngressSequence,
    selection_episode: u64,
    pending_offers: HashMap<ProcessGeneration, PendingOffer>,
    overview_selection: Option<(ProcessGeneration, bool, u64)>,
    pub previous_window_while_confirming: Option<WindowIdentity>,
    awaiting_space: Option<WindowIdentity>,
    read_issued_at: HashMap<ProcessGeneration, IngressSequence>,
}

impl AttentionDriver {
    fn awaiting_overview(&self) -> Option<ProcessGeneration> {
        self.overview_selection
            .and_then(|(p, vis, _)| if vis { Some(p) } else { None })
    }

    fn next_attention(&mut self) -> IngressSequence {
        self.attention_sequence = self.attention_sequence.wrapping_add(1);
        IngressSequence(self.attention_sequence)
    }

    pub fn decide(
        &mut self,
        input: &ReducerInput,
        ctx: &AttentionDriverContext<'_>,
    ) -> AttentionOutcome {
        let translated = self.translate(input, ctx);
        let (wid, observed_wid, reason, read_proc) = self.reduce_attention(&translated);
        AttentionOutcome {
            wid,
            reason,
            observed_wid: Self::named_window(input).or(observed_wid),
            read_pid: read_proc.map(|p| p.pid),
        }
    }

    pub fn decide_directed(
        &mut self,
        pid: Pid,
        wid: WindowId,
        ctx: &AttentionDriverContext<'_>,
    ) -> AttentionOutcome {
        let Some(process) = self.register(pid, ctx) else {
            return AttentionOutcome {
                wid: None,
                reason: "unknownProcess",
                observed_wid: Some(wid),
                read_pid: None,
            };
        };
        let Some((observed, representative)) = self.identity(wid, process, ctx) else {
            return AttentionOutcome {
                wid: None,
                reason: "unknownProcess",
                observed_wid: Some(wid),
                read_pid: None,
            };
        };
        let seq = self.next_attention();
        let (res_wid, _, reason, _) = self.reduce_attention(&[AttentionModelInput::Named {
            namer: AttentionNamer::Click,
            observed,
            representative,
            sequence: seq,
        }]);
        AttentionOutcome {
            wid: res_wid,
            reason,
            observed_wid: Some(wid),
            read_pid: None,
        }
    }

    pub fn offer_semantic(
        &mut self,
        pid: Pid,
        wid: WindowId,
        ctx: &AttentionDriverContext<'_>,
    ) -> Option<SemanticAttentionOffer> {
        self.sync_frontmost(ctx);
        let process = self.register(pid, ctx)?;
        let seq = self.next_attention();
        let offer = SemanticAttentionOffer {
            process,
            wid,
            sequence: seq,
        };
        let mut pending = PendingOffer {
            offer,
            left: false,
            overview: None,
            is_settled: false,
        };
        let (episode, is_vis) = (ctx.selection_snapshot)();
        if is_vis
            && (self.attention.front_process != Some(process)
                || self.awaiting_overview() == Some(process))
        {
            pending.overview = Some(self.overview_origin(process, episode));
        }
        self.pending_offers.insert(process, pending);
        Some(offer)
    }

    fn overview_origin(&self, process: ProcessGeneration, episode: u64) -> OverviewOrigin {
        if let Some(origin) = self.pending_offers.get(&process).and_then(|p| p.overview)
            && origin.episode == episode
        {
            return origin;
        }
        OverviewOrigin {
            episode,
            previous: self.attention.focused_window.get(&process).map(|f| f.observed),
        }
    }

    pub fn decide_semantic(
        &mut self,
        offer: SemanticAttentionOffer,
        ctx: &AttentionDriverContext<'_>,
    ) -> AttentionOutcome {
        self.sync_frontmost(ctx);
        let Some(pending) = self.pending_offers.get(&offer.process).copied() else {
            return AttentionOutcome {
                reason: "ignored.staleSequence",
                observed_wid: Some(offer.wid),
                ..Default::default()
            };
        };
        if pending.offer != offer {
            return AttentionOutcome {
                reason: "ignored.staleSequence",
                observed_wid: Some(offer.wid),
                ..Default::default()
            };
        }
        if self.awaiting_overview() == Some(offer.process) {
            if let Some(p) = self.pending_offers.get_mut(&offer.process) {
                p.is_settled = true;
            }
            return AttentionOutcome {
                reason: "awaitingOverview",
                observed_wid: Some(offer.wid),
                ..Default::default()
            };
        }
        if (ctx.generation)(offer.process.pid) != Some(offer.process) {
            self.pending_offers.remove(&offer.process);
            return AttentionOutcome {
                reason: "unknownProcess",
                observed_wid: Some(offer.wid),
                ..Default::default()
            };
        }
        let Some((observed, representative)) = self.identity(offer.wid, offer.process, ctx) else {
            self.pending_offers.remove(&offer.process);
            return AttentionOutcome {
                reason: "unknownProcess",
                observed_wid: Some(offer.wid),
                ..Default::default()
            };
        };
        if self.attention.front_process != Some(offer.process)
            && pending.overview.is_some()
            && !pending.left
        {
            if let Some(p) = self.pending_offers.get_mut(&offer.process) {
                p.is_settled = true;
            }
        } else {
            self.pending_offers.remove(&offer.process);
            if let Some(origin) = pending.overview
                && self.attention.front_process == Some(offer.process)
                && (self.overview_selection.map(|o| o.0) != Some(offer.process)
                    || self.overview_selection.map(|o| o.2) != Some(origin.episode)
                    || origin.previous == Some(observed)
                    || representative.is_none_or(|r| (ctx.on_other_space)(r.wid)))
            {
                return AttentionOutcome {
                    wid: None,
                    reason: "awaitingOverview",
                    observed_wid: Some(offer.wid),
                    read_pid: self.request_confirmation(offer.process, ctx),
                };
            }
        }
        let (wid, _, reason, _) = self.reduce_attention(&[AttentionModelInput::Named {
            namer: AttentionNamer::App,
            observed,
            representative,
            sequence: offer.sequence,
        }]);
        AttentionOutcome {
            wid,
            reason,
            observed_wid: Some(offer.wid),
            read_pid: None,
        }
    }

    pub fn read_after_unrepresented_offer(
        &mut self,
        offer: SemanticAttentionOffer,
        ctx: &AttentionDriverContext<'_>,
    ) -> Option<Pid> {
        if self.pending_offers.get(&offer.process).map(|p| p.offer) != Some(offer) {
            return None;
        }
        self.pending_offers.remove(&offer.process);
        self.request_confirmation(offer.process, ctx)
    }

    pub fn process_exited(&mut self, generation: ProcessGeneration) {
        self.pending_offers.remove(&generation);
        if self.overview_selection.map(|o| o.0) == Some(generation) {
            self.overview_selection = None;
        }
        if self.attention.front_process == Some(generation)
            || self.previous_window_while_confirming.map(|w| w.process) == Some(generation)
        {
            self.previous_window_while_confirming = None;
        }
        if self.awaiting_space.map(|w| w.process) == Some(generation) {
            self.awaiting_space = None;
        }
        self.read_issued_at.remove(&generation);
        let _ = AttentionModel::reduce(
            &mut self.attention,
            AttentionModelInput::ProcessExited(generation),
        );
    }

    fn named_window(input: &ReducerInput) -> Option<WindowId> {
        match input {
            ReducerInput::AxFocusedWindowRead { wid, .. } => Some(*wid),
            _ => None,
        }
    }

    fn needs_window_from_app(&self, process: ProcessGeneration) -> bool {
        self.attention.front_process == Some(process)
            && self.attention.awaiting_window
            && !self.pending_offers.contains_key(&process)
            && self.awaiting_overview() != Some(process)
    }

    pub fn should_send_scheduled_read(&self, process: ProcessGeneration) -> bool {
        let Some(&issued) = self.read_issued_at.get(&process) else {
            return false;
        };
        issued >= self.visit_started && self.needs_window_from_app(process)
    }

    pub fn should_retry_first_read(&self, process: ProcessGeneration) -> bool {
        self.should_send_scheduled_read(process)
            && !self.attention.focused_window.contains_key(&process)
    }

    pub fn overview_ended(&mut self, ctx: &AttentionDriverContext<'_>) -> AttentionOutcome {
        let Some(process) = self.awaiting_overview() else {
            return AttentionOutcome::default();
        };
        if (ctx.selection_snapshot)().1 {
            return AttentionOutcome::default();
        }
        if let Some(o) = self.overview_selection.as_mut() {
            o.1 = false;
        }
        if let Some(pending) = self.pending_offers.get(&process).copied()
            && pending.is_settled
        {
            return self.decide_semantic(pending.offer, ctx);
        }
        AttentionOutcome {
            read_pid: self.request_confirmation(process, ctx),
            ..Default::default()
        }
    }

    pub fn spaces_updated(&mut self, ctx: &AttentionDriverContext<'_>) -> Option<Pid> {
        let window = self.awaiting_space?;
        if (ctx.on_other_space)(window.wid) {
            return None;
        }
        self.awaiting_space = None;
        self.request_confirmation(window.process, ctx)
    }

    fn request_confirmation(
        &mut self,
        process: ProcessGeneration,
        ctx: &AttentionDriverContext<'_>,
    ) -> Option<Pid> {
        if !self.needs_window_from_app(process) || (ctx.answer_pending)(process.pid) {
            return None;
        }
        let (_, _, _, read_proc) = self.reduce_attention(&[AttentionModelInput::FrontProcessChanged {
            process,
            answer_pending: false,
            verify_window: true,
        }]);
        read_proc.map(|p| p.pid)
    }

    fn translate(
        &mut self,
        input: &ReducerInput,
        ctx: &AttentionDriverContext<'_>,
    ) -> Vec<AttentionModelInput> {
        match input {
            ReducerInput::AppActivated { pid, .. } => {
                let Some(process) = self.register(*pid, ctx) else {
                    return vec![];
                };
                let selection = (ctx.selection_snapshot)();
                let after_selection = selection.1 || selection.0 != self.selection_episode;
                let post_focus_read = (ctx.answer_pending)(*pid);
                if self.attention.front_process == Some(process)
                    && self.attention.visible_front().is_some()
                    && !post_focus_read
                {
                    return vec![AttentionModelInput::FrontProcessChanged {
                        process,
                        answer_pending: false,
                        verify_window: false,
                    }];
                }
                let fact = self.attention.focused_window.get(&process).copied();
                let returning_before_settle =
                    self.pending_offers.get(&process).is_some_and(|p| p.left);
                self.observe_activation(process, selection, post_focus_read);
                if !selection.1 {
                    self.selection_episode = selection.0;
                }
                let needs_window = after_selection
                    || returning_before_settle
                    || fact.is_some_and(|f| {
                        (ctx.on_other_space)(f.target.wid)
                            || (ctx.representative_of)(f.observed.wid) != Some(f.target.wid)
                    });
                let pending = self.awaiting_overview() == Some(process)
                    || post_focus_read
                    || (self.pending_offers.contains_key(&process) && !returning_before_settle);
                vec![AttentionModelInput::FrontProcessChanged {
                    process,
                    answer_pending: pending,
                    verify_window: needs_window,
                }]
            }
            ReducerInput::AxFocusedWindowRead {
                pid,
                wid,
                via_activation_read: true,
            } => self.activation_read(*pid, Some(*wid), ctx),
            ReducerInput::AxFocusedWindowReadFailed { pid } => {
                self.activation_read(*pid, None, ctx)
            }
            ReducerInput::AxFocusedWindowRead {
                pid,
                wid,
                via_activation_read: false,
            } => {
                self.sync_frontmost(ctx);
                let Some(process) = self.register(*pid, ctx) else {
                    return vec![];
                };
                let Some((observed, representative)) = self.identity(*wid, process, ctx) else {
                    return vec![];
                };
                if self.awaiting_overview() == Some(process) {
                    return vec![];
                }
                let seq = self.next_attention();
                vec![AttentionModelInput::Named {
                    namer: AttentionNamer::App,
                    observed,
                    representative,
                    sequence: seq,
                }]
            }
            ReducerInput::WindowDestroyed { wid }
            | ReducerInput::LivenessConfirmedDead { wid } => {
                if self.previous_window_while_confirming.map(|w| w.wid) == Some(*wid) {
                    self.previous_window_while_confirming = None;
                }
                vec![AttentionModelInput::WindowInvalidated(*wid)]
            }
            _ => vec![],
        }
    }

    fn activation_read(
        &mut self,
        pid: Pid,
        wid: Option<WindowId>,
        ctx: &AttentionDriverContext<'_>,
    ) -> Vec<AttentionModelInput> {
        self.sync_frontmost(ctx);
        let Some(process) = self.register(pid, ctx) else {
            return vec![];
        };
        let Some(issued) = self.read_issued_at.remove(&process) else {
            return vec![];
        };
        if self.attention.front_process == Some(process) && issued < self.visit_started {
            if self.attention.visible_front().is_some() {
                return vec![];
            }
            return vec![AttentionModelInput::FrontProcessChanged {
                process,
                answer_pending: (ctx.answer_pending)(pid)
                    || self.pending_offers.contains_key(&process),
                verify_window: true,
            }];
        }
        if self.attention.front_process != Some(process)
            || self.awaiting_overview() == Some(process)
            || self.pending_offers.contains_key(&process)
        {
            return vec![AttentionModelInput::FocusedWindowUnknown(process)];
        }
        let Some(wid) = wid else {
            return vec![AttentionModelInput::FocusedWindowUnknown(process)];
        };
        let Some((observed, representative)) = self.identity(wid, process, ctx) else {
            return vec![AttentionModelInput::FocusedWindowUnknown(process)];
        };
        if let Some(target) = representative
            && (ctx.on_other_space)(target.wid)
        {
            self.awaiting_space = Some(target);
            return vec![AttentionModelInput::FocusedWindowUnknown(process)];
        }
        vec![AttentionModelInput::Named {
            namer: AttentionNamer::ActivationRead,
            observed,
            representative,
            sequence: issued,
        }]
    }

    fn reduce_attention(
        &mut self,
        inputs: &[AttentionModelInput],
    ) -> (
        Option<WindowId>,
        Option<WindowId>,
        &'static str,
        Option<ProcessGeneration>,
    ) {
        let mut last_decision = None;
        let mut read_process = None;
        let mut front = None;
        for &input in inputs {
            let decision = self.reduce_one(input);
            if let AttentionModelDecision::ReadFocusedWindow(process) = decision
                && !self.read_issued_at.contains_key(&process)
            {
                let seq = self.next_attention();
                self.read_issued_at.insert(process, seq);
                read_process = Some(process);
            }
            if let AttentionModelDecision::Front(target) = decision {
                front = Some(target);
            }
            last_decision = Some(decision);
        }
        let observed = front.and_then(|f| {
            self.attention
                .focused_window
                .get(&f.process)
                .map(|fact| fact.observed.wid)
        });
        let reason = if front.is_some() {
            "front"
        } else {
            match last_decision {
                Some(AttentionModelDecision::ReadFocusedWindow(_)) => "needsRead",
                Some(AttentionModelDecision::Recorded(_)) => "recorded",
                Some(AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleGeneration)) => {
                    "ignored.staleGeneration"
                }
                Some(AttentionModelDecision::Ignored(AttentionIgnoreReason::StaleSequence)) => {
                    "ignored.staleSequence"
                }
                Some(AttentionModelDecision::Ignored(AttentionIgnoreReason::Ineligible)) => {
                    "ignored.ineligible"
                }
                Some(AttentionModelDecision::None) => "none",
                Some(AttentionModelDecision::Front(_)) => "front",
                None => "noInput",
            }
        };
        (front.map(|f| f.wid), observed, reason, read_process)
    }

    fn reduce_one(&mut self, input: AttentionModelInput) -> AttentionModelDecision {
        let previous = self.attention.front_process;
        let decision = AttentionModel::reduce(&mut self.attention, input);
        if let AttentionModelInput::Named {
            observed, sequence, ..
        } = input
            && let Some(pending) = self.pending_offers.get(&observed.process)
            && pending.offer.sequence < sequence
            && self
                .attention
                .focused_window
                .get(&observed.process)
                .map(|f| f.sequence)
                == Some(sequence)
        {
            self.pending_offers.remove(&observed.process);
        }
        if previous != self.attention.front_process {
            if let Some(prev) = previous
                && let Some(p) = self.pending_offers.get_mut(&prev)
            {
                p.left = true;
            }
            if let Some(curr) = self.attention.front_process
                && self.pending_offers.get(&curr).is_some_and(|p| p.left)
            {
                self.pending_offers.remove(&curr);
            }
            if self.overview_selection.map(|o| o.0) != self.attention.front_process {
                self.overview_selection = None;
            }
            self.awaiting_space = None;
            self.visit_started = self.next_attention();
            if self.attention.visible_front().is_some() {
                self.previous_window_while_confirming = None;
            }
        }
        if let AttentionModelDecision::Front(_) = decision {
            self.previous_window_while_confirming = None;
        }
        decision
    }

    fn observe_activation(
        &mut self,
        process: ProcessGeneration,
        selection: (u64, bool),
        post_focus_read: bool,
    ) {
        if selection.1 {
            self.overview_selection = Some((process, true, selection.0));
        } else if self.overview_selection.map(|o| o.0) == Some(process)
            && self.overview_selection.map(|o| o.2) == Some(selection.0)
        {
            if let Some(o) = self.overview_selection.as_mut() {
                o.1 = false;
            }
        } else {
            self.overview_selection = None;
        }
        if let Some(vis) = self.attention.visible_front()
            && vis.process != process
            && !post_focus_read
        {
            self.previous_window_while_confirming = Some(vis);
        }
    }

    fn sync_frontmost(&mut self, ctx: &AttentionDriverContext<'_>) {
        if let Some(pid) = (ctx.frontmost_pid)()
            && let Some(proc_gen) = self.register(pid, ctx)
            && self.attention.front_process != Some(proc_gen)
        {
            let _ = self.reduce_one(AttentionModelInput::FrontProcessChanged {
                process: proc_gen,
                answer_pending: (ctx.answer_pending)(pid),
                verify_window: false,
            });
        }
    }

    fn register(
        &mut self,
        pid: Pid,
        ctx: &AttentionDriverContext<'_>,
    ) -> Option<ProcessGeneration> {
        let proc_gen = (ctx.generation)(pid)?;
        let _ = self.reduce_one(AttentionModelInput::ProcessStarted(proc_gen));
        Some(proc_gen)
    }

    fn identity(
        &self,
        wid: WindowId,
        process: ProcessGeneration,
        ctx: &AttentionDriverContext<'_>,
    ) -> Option<(WindowIdentity, Option<WindowIdentity>)> {
        let observed = WindowIdentity { process, wid };
        let rep = (ctx.representative_of)(wid).map(|rw| WindowIdentity { process, wid: rw });
        Some((observed, rep))
    }
}

/// Correlates AX destroy deliveries with WindowServer order-outs so apps that announce
/// their own closes avoid redundant liveness probes.
#[derive(Debug, Default, PartialEq)]
pub struct AxDestroyCorrelation {
    delivered_at: HashMap<WindowId, Timestamp>,
}

impl AxDestroyCorrelation {
    pub const HORIZON: Timestamp = 2.0;

    pub fn note(&mut self, wid: WindowId, at: Timestamp) {
        self.discard_expired(at);
        self.delivered_at.insert(wid, at);
    }

    pub fn should_probe(&mut self, wid: WindowId, at: Timestamp) -> bool {
        self.discard_expired(at);
        self.delivered_at.remove(&wid).is_none()
    }

    fn discard_expired(&mut self, at: Timestamp) {
        self.delivered_at
            .retain(|_, &mut t| at - t <= Self::HORIZON);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxNotificationCapability {
    FocusedWindowChanged,
    MainWindowChanged,
    TitleChanged,
    WindowCreated,
    ElementDestroyed,
}

impl AxNotificationCapability {
    pub const CORE: [Self; 5] = [
        Self::FocusedWindowChanged,
        Self::MainWindowChanged,
        Self::TitleChanged,
        Self::WindowCreated,
        Self::ElementDestroyed,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxNotificationState {
    Unattempted,
    Subscribing,
    Subscribed,
    Unsupported,
    Cooldown(MonotonicTimestamp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxObserverError {
    NotificationUnsupported,
    NotImplemented,
    CannotComplete,
    InvalidUIElement,
    ApiDisabled,
    InvalidObserver,
    InvalidArgument,
    GenericFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxObserverInstanceState {
    Absent,
    Creating,
    Ready,
    Cooldown(MonotonicTimestamp),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxProcessObserverHealth {
    pub process: ProcessGeneration,
    pub notifications: HashMap<AxNotificationCapability, AxNotificationState>,
    pub observer: AxObserverInstanceState,
    pub observer_generation: u64,
    pub consecutive_cannot_complete: HashMap<AxNotificationCapability, usize>,
    pub consecutive_creation_failures: usize,
    pub next_retry: Option<MonotonicTimestamp>,
}

impl AxProcessObserverHealth {
    pub fn new(process: ProcessGeneration) -> Self {
        let notifications = AxNotificationCapability::CORE
            .into_iter()
            .map(|c| (c, AxNotificationState::Unattempted))
            .collect();
        Self {
            process,
            notifications,
            observer: AxObserverInstanceState::Absent,
            observer_generation: 0,
            consecutive_cannot_complete: HashMap::new(),
            consecutive_creation_failures: 0,
            next_retry: None,
        }
    }

    pub fn capabilities(&self) -> HashSet<AxNotificationCapability> {
        self.notifications
            .iter()
            .filter_map(|(&k, &v)| {
                if v == AxNotificationState::Subscribed {
                    Some(k)
                } else {
                    None
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxObserverRetryPolicy {
    pub short_retry_limit: usize,
    pub initial_retry_delay_ns: u64,
    pub maximum_retry_delay_ns: u64,
    pub initial_sparse_delay_ns: u64,
    pub sparse_cooldown_ns: u64,
}

impl Default for AxObserverRetryPolicy {
    fn default() -> Self {
        Self {
            short_retry_limit: 4,
            initial_retry_delay_ns: 100_000_000,
            maximum_retry_delay_ns: 800_000_000,
            initial_sparse_delay_ns: 1_000_000_000,
            sparse_cooldown_ns: 30_000_000_000,
        }
    }
}

impl AxObserverRetryPolicy {
    pub fn next_backoff_ns(self, consecutive_failures: usize) -> (u64, bool) {
        if consecutive_failures <= self.short_retry_limit {
            let exp = consecutive_failures.saturating_sub(1).min(10) as u32;
            let delay = self
                .initial_retry_delay_ns
                .saturating_mul(1u64 << exp)
                .min(self.maximum_retry_delay_ns);
            (delay, false)
        } else {
            let sparse_step = (consecutive_failures - self.short_retry_limit - 1).min(10) as u32;
            let delay = self
                .initial_sparse_delay_ns
                .saturating_mul(1u64 << sparse_step)
                .min(self.sparse_cooldown_ns);
            (delay, true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_model_ignores_late_answer_from_background_process() {
        let mut s = AttentionModelState::default();
        let p1 = ProcessGeneration { pid: 1, generation: 1 };
        let p2 = ProcessGeneration { pid: 2, generation: 1 };
        AttentionModel::reduce(&mut s, AttentionModelInput::ProcessStarted(p1));
        AttentionModel::reduce(&mut s, AttentionModelInput::ProcessStarted(p2));
        AttentionModel::reduce(
            &mut s,
            AttentionModelInput::FrontProcessChanged {
                process: p1,
                answer_pending: false,
                verify_window: false,
            },
        );
        AttentionModel::reduce(
            &mut s,
            AttentionModelInput::FrontProcessChanged {
                process: p2,
                answer_pending: false,
                verify_window: false,
            },
        );
        let w1 = WindowIdentity { process: p1, wid: 10 };
        let dec = AttentionModel::reduce(
            &mut s,
            AttentionModelInput::Named {
                namer: AttentionNamer::App,
                observed: w1,
                representative: Some(w1),
                sequence: IngressSequence(1),
            },
        );
        assert_eq!(dec, AttentionModelDecision::Recorded(w1));
        assert_eq!(s.front_process, Some(p2));
    }

    #[test]
    fn settle_policy_collapses_burst_to_final_token() {
        let mut policy = AttentionSettlePolicy::default();
        let proc_gen = ProcessGeneration { pid: 10, generation: 1 };
        let (_, tok1) = policy.offer(
            SemanticAttentionOffer {
                process: proc_gen,
                wid: 100,
                sequence: IngressSequence(1),
            },
            1.0,
            AttentionSettlePolicy::USER_SETTLE,
        );
        let (_, tok2) = policy.offer(
            SemanticAttentionOffer {
                process: proc_gen,
                wid: 101,
                sequence: IngressSequence(2),
            },
            1.02,
            AttentionSettlePolicy::USER_SETTLE,
        );
        assert!(policy.fire(10, tok1).is_none());
        assert_eq!(policy.fire(10, tok2).map(|o| o.wid), Some(101));
    }
}
