//! Why a plan item is blocked, an apply or sync item skipped, or a new address
//! set held: a fixed reason the UI translates by its code; the English text is the fallback.

use std::{collections::BTreeMap, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    NeedsConfirmation,
    ReadOnly,
    NotResolved,
    NoAddresses,
    NoDomains,
    ExitMissing,
    UnlinkedName,
    NetworkMissing(String),
    TooManyAddresses {
        count: usize,
        max: usize,
    },
    WaitsForDestinations,
    /// Sync: a draft touches the destination.
    Draft,
    /// Sync: the rule is not what UniFork wrote last.
    ChangedOnRouter,
    /// Plan and sync: the tracked addresses were changed on the router by hand
    /// and wait for the user to keep them or to restore tracking.
    HandEdit,
    /// Sync: only an apply through the queue can write the rule.
    NeedsQueue,
    /// Refresh: the new set is empty.
    EmptySet,
    /// Refresh: the set grew or shrank past the thresholds.
    SharpChange {
        before: usize,
        after: usize,
    },
    /// Refresh: the set does not fit into one router rule.
    OverRouterLimit,
}

impl Reason {
    /// The code the UI words the reason by, and the values it fills in.
    pub fn code(&self) -> (&'static str, BTreeMap<&'static str, String>) {
        let bare = |code| (code, BTreeMap::new());
        let with =
            |code, params: &[(&'static str, String)]| (code, params.iter().cloned().collect());
        match self {
            Reason::NeedsConfirmation => bare("needs_confirmation"),
            Reason::ReadOnly => bare("read_only"),
            Reason::NotResolved => bare("not_resolved"),
            Reason::NoAddresses => bare("no_addresses"),
            Reason::NoDomains => bare("no_domains"),
            Reason::ExitMissing => bare("exit_missing"),
            Reason::UnlinkedName => bare("unlinked_name"),
            Reason::NetworkMissing(network) => {
                with("network_missing", &[("network", network.clone())])
            }
            Reason::TooManyAddresses { count, max } => with(
                "too_many_addresses",
                &[("count", count.to_string()), ("max", max.to_string())],
            ),
            Reason::WaitsForDestinations => bare("waits_for_destinations"),
            Reason::Draft => bare("sync_draft"),
            Reason::ChangedOnRouter => bare("changed_on_router"),
            Reason::HandEdit => bare("hand_edit"),
            Reason::NeedsQueue => bare("needs_queue"),
            Reason::EmptySet => bare("held_empty"),
            Reason::SharpChange { before, after } => with(
                "held_sharp_change",
                &[("before", before.to_string()), ("after", after.to_string())],
            ),
            Reason::OverRouterLimit => bare("held_over_limit"),
        }
    }
}

/// The codes of `reasons` as JSON, `[{"code": …, "params": {…}}]`: how an
/// event carries them in its text params for the UI to word.
pub fn codes_json(reasons: &[Reason]) -> String {
    let codes: Vec<serde_json::Value> = reasons
        .iter()
        .map(|reason| {
            let (code, params) = reason.code();
            serde_json::json!({ "code": code, "params": params })
        })
        .collect();
    serde_json::Value::Array(codes).to_string()
}

/// Several reasons, in the order found, as one text.
pub fn joined(reasons: &[Reason]) -> String {
    let texts: Vec<String> = reasons.iter().map(Reason::to_string).collect();
    texts.join("; ")
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Reason::NeedsConfirmation => "awaiting confirmation of the delete",
            Reason::ReadOnly => "UniFork does not edit rules of this type yet",
            Reason::NotResolved => {
                "addresses not obtained — the reason is in the destination's Settings tab"
            }
            Reason::NoAddresses => "no addresses",
            Reason::NoDomains => "no domains",
            Reason::ExitMissing => "the exit is unavailable",
            Reason::UnlinkedName => {
                "the router already has a rule with this name not linked to UniFork"
            }
            Reason::NetworkMissing(network) => return write!(f, "network unavailable: {network}"),
            Reason::TooManyAddresses { count, max } => {
                return write!(f, "too many addresses: {count} > {max}");
            }
            Reason::WaitsForDestinations => "waits for its destinations to apply",
            Reason::Draft => "has a draft — updated on apply",
            Reason::ChangedOnRouter => "the rule was changed on the router outside UniFork",
            Reason::HandEdit => {
                "the addresses were changed on the router by hand: keep them or restore tracking first"
            }
            Reason::NeedsQueue => "needs an apply through the queue",
            Reason::EmptySet => "the new address set is empty",
            Reason::SharpChange { before, after } => {
                return write!(f, "sharp change: {before} before, {after} now");
            }
            Reason::OverRouterLimit => "over the router limit",
        };
        f.write_str(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_keeps_order_and_parameters() {
        let reasons = [
            Reason::ExitMissing,
            Reason::NetworkMissing("lab".into()),
            Reason::TooManyAddresses { count: 3, max: 2 },
        ];
        assert_eq!(
            joined(&reasons),
            "the exit is unavailable; network unavailable: lab; too many addresses: 3 > 2"
        );
    }
}
