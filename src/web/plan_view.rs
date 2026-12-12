//! The JSON the UI reads for the plan, apply results and refresh results:
//! flat structs with fixed lowercase words, apart from the core types.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{
    core::{
        ApplyReport, ItemResult, Reason, SyncReport,
        plan::{EffectiveModel, PlanItem, PlanKind},
        reason,
        refresh::RefreshOutcome,
    },
    driver::{RouterRule, RuleTarget},
    model::DestinationId,
};

const CONFLICT: &str = "правило изменили в UniFi после показа плана — перечитайте план";

/// A reason the UI translates by `code`, filling in `params`; the Russian
/// text goes alongside as the fallback.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct CodeView {
    code: &'static str,
    params: BTreeMap<&'static str, String>,
}

impl CodeView {
    fn bare(code: &'static str) -> CodeView {
        CodeView {
            code,
            params: BTreeMap::new(),
        }
    }

    fn with(code: &'static str, params: &[(&'static str, String)]) -> CodeView {
        CodeView {
            code,
            params: params.iter().cloned().collect(),
        }
    }
}

impl From<&Reason> for CodeView {
    fn from(reason: &Reason) -> CodeView {
        match reason {
            Reason::NeedsConfirmation => CodeView::bare("needs_confirmation"),
            Reason::ReadOnly => CodeView::bare("read_only"),
            Reason::NotResolved => CodeView::bare("not_resolved"),
            Reason::NoAddresses => CodeView::bare("no_addresses"),
            Reason::NoDomains => CodeView::bare("no_domains"),
            Reason::ExitMissing => CodeView::bare("exit_missing"),
            Reason::UnlinkedName => CodeView::bare("unlinked_name"),
            Reason::NetworkMissing(network) => {
                CodeView::with("network_missing", &[("network", network.clone())])
            }
            Reason::TooManyAddresses { count, max } => CodeView::with(
                "too_many_addresses",
                &[("count", count.to_string()), ("max", max.to_string())],
            ),
            Reason::WaitsForDestinations => CodeView::bare("waits_for_destinations"),
            Reason::Draft => CodeView::bare("sync_draft"),
            Reason::ChangedOnRouter => CodeView::bare("changed_on_router"),
            Reason::NeedsQueue => CodeView::bare("needs_queue"),
            Reason::EmptySet => CodeView::bare("held_empty"),
            Reason::SharpChange { before, after } => CodeView::with(
                "held_sharp_change",
                &[("before", before.to_string()), ("after", after.to_string())],
            ),
            Reason::OverRouterLimit => CodeView::bare("held_over_limit"),
        }
    }
}

fn codes(reasons: &[Reason]) -> Vec<CodeView> {
    reasons.iter().map(CodeView::from).collect()
}

#[derive(Serialize)]
pub(super) struct PlanItemView {
    id: String,
    /// `local`, `create`, `update`, `delete` or `link`.
    action: &'static str,
    title: String,
    writes_router: bool,
    destinations: Vec<i64>,
    blocked: Option<String>,
    /// The reasons in `blocked`, one by one.
    blocked_codes: Vec<CodeView>,
    needs_confirmation: bool,
    /// How many entries go into the rule; only for create and update.
    addresses: Option<usize>,
    /// Of the item's destination; only for create, update and delete.
    kill_switch: Option<bool>,
    /// The router rule's name for a rule item; for a delete, as the router has it.
    rule_name: Option<String>,
    /// A create of a linked rule the router no longer has.
    recreate: bool,
}

#[derive(Serialize)]
pub(super) struct PlanView {
    items: Vec<PlanItemView>,
}

impl PlanView {
    /// `model` supplies the kill switch of a delete, which the item itself
    /// does not carry.
    pub(super) fn new(items: Vec<PlanItem>, model: &EffectiveModel) -> PlanView {
        let kill_switch: BTreeMap<DestinationId, bool> = model
            .destinations
            .iter()
            .filter_map(|(&id, entry)| {
                let d = entry.stored.effective().or(entry.stored.applied.as_ref())?;
                Some((id, d.kill_switch))
            })
            .collect();
        PlanView {
            items: items
                .into_iter()
                .map(|item| plan_item(item, &kill_switch))
                .collect(),
        }
    }
}

fn plan_item(item: PlanItem, kill_switch: &BTreeMap<DestinationId, bool>) -> PlanItemView {
    let (action, writes_router, addresses, kill) = match &item.kind {
        PlanKind::LocalOnly(_) | PlanKind::LocalSettings => ("local", false, None, None),
        PlanKind::CreateRule(_, rule) => ("create", true, entries(rule), Some(rule.kill_switch)),
        PlanKind::UpdateRule(_, _, rule, _) => {
            ("update", true, entries(rule), Some(rule.kill_switch))
        }
        PlanKind::DeleteRule(id, ..) => ("delete", true, None, kill_switch.get(id).copied()),
        PlanKind::LinkRule(..) => ("link", false, None, None),
    };
    PlanItemView {
        id: item.id,
        action,
        title: item.title,
        writes_router,
        destinations: item.affects.iter().map(|d| d.0).collect(),
        blocked: (!item.blocked.is_empty()).then(|| reason::joined(&item.blocked)),
        blocked_codes: codes(&item.blocked),
        needs_confirmation: item.needs_confirmation,
        addresses,
        kill_switch: kill,
        rule_name: item.rule_name,
        recreate: item.recreate,
    }
}

fn entries(rule: &RouterRule) -> Option<usize> {
    match &rule.target {
        RuleTarget::Addresses { values, .. } => Some(values.len()),
        RuleTarget::RouterDomains { domains, .. } => Some(domains.len()),
        RuleTarget::Everything | RuleTarget::Unsupported { .. } => None,
    }
}

#[derive(Serialize)]
pub(super) struct ApplyItemView {
    id: String,
    /// `applied`, `skipped`, `conflict` or `failed`.
    result: &'static str,
    reason: Option<String>,
    /// The reasons in `reason`, when they are UniFork's own; a router error
    /// comes as text only.
    codes: Vec<CodeView>,
}

impl ApplyItemView {
    fn new(id: String, result: ItemResult) -> ApplyItemView {
        let (result, reason, codes) = match result {
            ItemResult::Applied => ("applied", None, Vec::new()),
            ItemResult::Skipped(reasons) => {
                ("skipped", Some(reason::joined(&reasons)), codes(&reasons))
            }
            ItemResult::Conflict => (
                "conflict",
                Some(CONFLICT.to_owned()),
                vec![CodeView::bare("conflict")],
            ),
            ItemResult::Failed(reason) => ("failed", Some(reason), Vec::new()),
        };
        ApplyItemView {
            id,
            result,
            reason,
            codes,
        }
    }
}

#[derive(Serialize)]
pub(super) struct ApplyView {
    items: Vec<ApplyItemView>,
}

impl From<ApplyReport> for ApplyView {
    fn from(report: ApplyReport) -> ApplyView {
        ApplyView {
            items: report
                .items
                .into_iter()
                .map(|(id, result)| ApplyItemView::new(id, result))
                .collect(),
        }
    }
}

impl From<SyncReport> for ApplyView {
    fn from(report: SyncReport) -> ApplyView {
        ApplyView {
            items: report
                .items
                .into_iter()
                .map(|(id, result)| ApplyItemView::new(format!("destination:{}", id.0), result))
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct RefreshView {
    /// `unchanged`, `new_current`, `held`, `failed` or `not_dynamic`.
    outcome: &'static str,
    version: Option<i64>,
    /// Why the version is held, the refresh failed, or the sync could not run.
    reason: Option<String>,
    /// The held reason as a code; a failure comes as text only.
    codes: Vec<CodeView>,
    /// What the sync after a new Current version did to the rules.
    sync: Option<Vec<ApplyItemView>>,
}

impl From<RefreshOutcome> for RefreshView {
    fn from(outcome: RefreshOutcome) -> RefreshView {
        let held_codes = match &outcome {
            RefreshOutcome::Held(_, reason) => vec![CodeView::from(reason)],
            _ => Vec::new(),
        };
        let (name, version, reason, sync) = match outcome {
            RefreshOutcome::Unchanged => ("unchanged", None, None, None),
            RefreshOutcome::NewCurrent(version, Ok(report)) => {
                ("new_current", Some(version.0), None, Some(report))
            }
            RefreshOutcome::NewCurrent(version, Err(reason)) => {
                ("new_current", Some(version.0), Some(reason), None)
            }
            RefreshOutcome::Held(version, reason) => {
                ("held", Some(version.0), Some(reason.to_string()), None)
            }
            RefreshOutcome::Failed(reason) => ("failed", None, Some(reason), None),
            RefreshOutcome::NotDynamic => ("not_dynamic", None, None, None),
        };
        RefreshView {
            outcome: name,
            version,
            reason,
            codes: held_codes,
            sync: sync.map(|report| ApplyView::from(report).items),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reason_codes_carry_their_parameters() {
        let view = |reason: Reason| serde_json::to_value(CodeView::from(&reason)).unwrap();
        assert_eq!(
            view(Reason::NetworkMissing("lab".into())),
            json!({"code": "network_missing", "params": {"network": "lab"}})
        );
        assert_eq!(
            view(Reason::TooManyAddresses { count: 3, max: 2 }),
            json!({"code": "too_many_addresses", "params": {"count": "3", "max": "2"}})
        );
        assert_eq!(
            view(Reason::ExitMissing),
            json!({"code": "exit_missing", "params": {}})
        );
    }

    #[test]
    fn conflict_has_a_code_and_a_router_error_only_text() {
        let conflict = serde_json::to_value(ApplyItemView::new(
            "destination:1".into(),
            ItemResult::Conflict,
        ));
        assert_eq!(
            conflict.unwrap()["codes"],
            json!([{"code": "conflict", "params": {}}])
        );
        let failed = ApplyItemView::new(
            "destination:1".into(),
            ItemResult::Failed("router unavailable".into()),
        );
        let failed = serde_json::to_value(failed).unwrap();
        assert_eq!(failed["reason"], "router unavailable");
        assert_eq!(failed["codes"], json!([]));
    }
}
