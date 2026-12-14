use crate::window_state::{ApplicationState, WindowState};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderSortType {
    RecentlyFocused,
    RecentlyCreated,
    Alphabetical,
    Space,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderWindow {
    pub state: WindowState,
    pub app: ApplicationState,
    pub search_matches: bool,
    pub search_relevance: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationRepresentativeCandidate {
    pub id: String,
    pub is_current_attention: bool,
    pub is_last_attention: bool,
    pub is_main_window: bool,
    pub last_focus_order: usize,
    pub creation_order: usize,
}

pub enum ApplicationRepresentativeResolver {}

impl ApplicationRepresentativeResolver {
    pub fn pick(
        candidates: &[ApplicationRepresentativeCandidate],
        stable_id: Option<&str>,
    ) -> Option<String> {
        if candidates.is_empty() {
            return None;
        }
        if let Some(best) = Self::best(candidates.iter().filter(|c| c.is_current_attention)) {
            return Some(best.id.clone());
        }
        if let Some(sid) = stable_id
            && candidates.iter().any(|c| c.id == sid)
        {
            return Some(sid.to_string());
        }
        if let Some(best) = Self::best(candidates.iter().filter(|c| c.is_last_attention)) {
            return Some(best.id.clone());
        }
        if let Some(best) = Self::best(candidates.iter().filter(|c| c.is_main_window)) {
            return Some(best.id.clone());
        }
        Self::best(candidates.iter()).map(|c| c.id.clone())
    }

    fn best<'a, I>(iter: I) -> Option<&'a ApplicationRepresentativeCandidate>
    where
        I: Iterator<Item = &'a ApplicationRepresentativeCandidate>,
    {
        iter.min_by(|a, b| {
            a.last_focus_order
                .cmp(&b.last_focus_order)
                .then_with(|| b.creation_order.cmp(&a.creation_order))
                .then_with(|| a.id.cmp(&b.id))
        })
    }
}

pub enum WindowOrderResolver {}

impl WindowOrderResolver {
    pub fn compare(
        a: &OrderWindow,
        b: &OrderWindow,
        search_active: bool,
        windowless_at_end: bool,
        hidden_at_end: bool,
        minimized_at_end: bool,
        sort_type: OrderSortType,
    ) -> Ordering {
        if search_active {
            if a.search_matches != b.search_matches {
                return if a.search_matches {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            if (a.search_relevance - b.search_relevance).abs() > f64::EPSILON {
                return if a.search_relevance > b.search_relevance {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            return a.state.last_focus_order.cmp(&b.state.last_focus_order);
        }
        if windowless_at_end && a.state.is_windowless_app != b.state.is_windowless_app {
            return if b.state.is_windowless_app {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if hidden_at_end && a.app.is_hidden != b.app.is_hidden {
            return if b.app.is_hidden {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if minimized_at_end && a.state.is_minimized != b.state.is_minimized {
            return if b.state.is_minimized {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        match sort_type {
            OrderSortType::RecentlyFocused => {
                a.state.last_focus_order.cmp(&b.state.last_focus_order)
            }
            OrderSortType::RecentlyCreated => {
                b.state.creation_order.cmp(&a.state.creation_order)
            }
            OrderSortType::Alphabetical => Self::compare_by_app_name_then_title(a, b)
                .then_with(|| a.state.last_focus_order.cmp(&b.state.last_focus_order)),
            OrderSortType::Space => {
                let space_ord = match (a.state.is_on_all_spaces, b.state.is_on_all_spaces) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => match (
                        a.state.space_indexes.first(),
                        b.state.space_indexes.first(),
                    ) {
                        (Some(sa), Some(sb)) => sa.cmp(sb),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => Ordering::Equal,
                    },
                };
                space_ord
                    .then_with(|| Self::compare_by_app_name_then_title(a, b))
                    .then_with(|| a.state.last_focus_order.cmp(&b.state.last_focus_order))
            }
        }
    }

    fn compare_by_app_name_then_title(a: &OrderWindow, b: &OrderWindow) -> Ordering {
        let na = a.app.localized_name.as_deref().unwrap_or("");
        let nb = b.app.localized_name.as_deref().unwrap_or("");
        natural_case_insensitive_cmp(na, nb)
            .then_with(|| natural_case_insensitive_cmp(&a.state.title, &b.state.title))
    }
}

/// Natural numeric + case-insensitive string comparator matching `localizedStandardCompare`.
fn natural_case_insensitive_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::new();
                    while let Some(&d) = ia.peek()
                        && d.is_ascii_digit()
                    {
                        na.push(d);
                        ia.next();
                    }
                    let mut nb = String::new();
                    while let Some(&d) = ib.peek()
                        && d.is_ascii_digit()
                    {
                        nb.push(d);
                        ib.next();
                    }
                    let va = na.trim_start_matches('0');
                    let vb = nb.trim_start_matches('0');
                    let ord = va
                        .len()
                        .cmp(&vb.len())
                        .then_with(|| va.cmp(vb))
                        .then_with(|| na.len().cmp(&nb.len()));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    let la = ca.to_lowercase().to_string();
                    let lb = cb.to_lowercase().to_string();
                    ia.next();
                    ib.next();
                    let ord = la.cmp(&lb).then_with(|| ca.cmp(&cb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_order_places_all_spaces_first_and_unindexed_last() {
        let mut all = OrderWindow {
            state: WindowState::test_default("wid-1"),
            app: ApplicationState::test_default(1),
            search_matches: false,
            search_relevance: 0.0,
        };
        all.state.is_on_all_spaces = true;

        let mut sp2 = OrderWindow {
            state: WindowState::test_default("wid-2"),
            app: ApplicationState::test_default(1),
            search_matches: false,
            search_relevance: 0.0,
        };
        sp2.state.space_indexes = vec![2];

        let mut none = OrderWindow {
            state: WindowState::test_default("wid-3"),
            app: ApplicationState::test_default(1),
            search_matches: false,
            search_relevance: 0.0,
        };
        none.state.space_ids.clear();
        none.state.space_indexes.clear();

        assert_eq!(
            WindowOrderResolver::compare(&all, &sp2, false, false, false, false, OrderSortType::Space),
            Ordering::Less
        );
        assert_eq!(
            WindowOrderResolver::compare(&sp2, &none, false, false, false, false, OrderSortType::Space),
            Ordering::Less
        );
    }
}
