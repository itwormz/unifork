//! The user's choice about a hand edit of tracked addresses: keep the
//! router's list as a fixed one, or write the tracked addresses again. Each
//! acts on the edit as the user saw it; a later change of the rule is a
//! conflict.

use crate::{
    core::{
        CoreError, Service,
        events::{self, kind},
        plan::EffectiveModel,
        reason::Reason,
        sync::{
            Synced,
            drift::{entries, hand_edits, keep_draft, object, unrecorded_versions},
            record,
        },
    },
    driver::{DriverError, RouterDriver},
    fetch::Fetcher,
    model::{AddressEntry, DestinationId, DestinationKind, Level, Timestamp},
    store::StoreError,
};

/// What Keep found under the write lock.
enum Kept {
    /// Kept, under this destination name.
    Done(String),
    NoEdit,
    /// The rule changed again since the user saw the edit.
    Moved,
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Keeps the router's hand-edited addresses: the destination becomes a
    /// fixed list of them and is no longer tracked. The router is not written.
    /// `revision` is the rule's revision the user saw the edit in; a later
    /// edit is a conflict, to be shown before it is kept.
    pub async fn keep_hand_edit(
        &self,
        id: DestinationId,
        revision: String,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        // The look is newer than the cached one, whatever the choice comes to.
        self.refresh();
        let name = self
            .store
            .write(move |repo| {
                let model = EffectiveModel::load(repo)?;
                let Some(edit) = hand_edits(&model, &state).remove(&id) else {
                    return Ok(Kept::NoEdit);
                };
                if edit.revision() != revision {
                    return Ok(Kept::Moved);
                }
                let entry = &model.destinations[&id];
                let Some(old) = entry.stored.applied.clone() else {
                    return Ok(Kept::NoEdit);
                };
                // Known entries keep what they were: a typed address its note,
                // a resolved one the domain it came from.
                let resolved = [&entry.applied_resolved, &entry.synced, &entry.resolved];
                let known: Vec<AddressEntry> = entry
                    .applied_addresses
                    .iter()
                    .cloned()
                    .chain(
                        resolved
                            .into_iter()
                            .flatten()
                            .flat_map(|v| v.entries.iter().cloned()),
                    )
                    .collect();
                // The router's ports go with its addresses: Apply must not
                // write the old ones back before drift adopts them.
                let mut new = old.clone();
                new.kind = DestinationKind::Addresses;
                new.domains.clear();
                new.list_url = None;
                new.ports = edit.ports().clone();
                let addresses = entries(edit.router(), &known, now);
                repo.adopt_destination(new.clone(), Some(&addresses))?;
                repo.set_destination_synced(id, None)?;
                keep_draft(repo, entry, &old, &new, &addresses)?;
                Ok(Kept::Done(new.name))
            })
            .await?;
        let name = match name {
            Kept::Done(name) => name,
            Kept::NoEdit => return Err(CoreError::NoHandEdit),
            Kept::Moved => return Err(CoreError::Driver(DriverError::Conflict)),
        };
        if let Some(seen) = self.watch().hand_edits.as_mut() {
            seen.remove(&id);
        }
        self.record(
            now,
            Level::Info,
            kind::HAND_EDIT_KEPT,
            &object(id),
            events::params(Some(&name), None),
            format!("\"{name}\": the router's addresses are kept as a fixed list"),
        )
        .await;
        Ok(())
    }

    /// Writes the tracked addresses over a hand edit on the router, and
    /// nothing else of the rule. `revision` is the rule's revision the user
    /// saw the edit in; a later change of the rule is a conflict.
    pub async fn restore_tracking(
        &self,
        id: DestinationId,
        revision: String,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        // The look is newer than the cached one, whatever the choice comes to.
        self.refresh();
        let (edit, name, unrecorded) = self
            .store
            .read(move |repo| {
                let model = EffectiveModel::load(repo)?;
                let name = model.name_of(&object(id)).unwrap_or_default();
                let edit = hand_edits(&model, &state).remove(&id);
                let unrecorded = unrecorded_versions(&model, &state).remove(&id);
                Ok((edit, name, unrecorded))
            })
            .await?;
        let synced = match (edit, unrecorded) {
            (Some(edit), _) => {
                if edit.revision() != revision {
                    return Err(CoreError::Driver(DriverError::Conflict));
                }
                self.sync_one(id, Some(&edit)).await
            }
            // An earlier Restore wrote the router and could not save that it
            // did: saving it is all a retry has left, with no second write.
            (None, Some(version)) => Ok(record(&self.store, id, version).await),
            (None, None) => return Err(CoreError::NoHandEdit),
        };
        self.refresh();
        match synced? {
            Synced::Done => {}
            // The rule went away or changed shape since the look the notice
            // was for: the same as a newer revision of it.
            Synced::Moved | Synced::Skipped(Reason::ChangedOnRouter) => {
                return Err(CoreError::Driver(DriverError::Conflict));
            }
            Synced::Skipped(reason) => {
                return Err(CoreError::Store(StoreError::Invalid(reason.to_string())));
            }
            // The router has the tracked addresses: only the record is behind.
            Synced::Failed(CoreError::Store(e)) => return Err(CoreError::NotSaved(e)),
            Synced::Failed(e) => return Err(e),
            Synced::Nothing => return Err(CoreError::NoHandEdit),
        }
        if let Some(seen) = self.watch().hand_edits.as_mut() {
            seen.remove(&id);
        }
        self.record(
            now,
            Level::Info,
            kind::HAND_EDIT_RESTORED,
            &object(id),
            events::params(Some(&name), None),
            format!("\"{name}\": the tracked addresses are back on the router"),
        )
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{
        core::sync::tests::{
            LATER, NOW, answer, applied, apply_all, hand_edited, kinds, look, manual, model,
            refresh, rule_id, rule_of, service, set, setup, shown, targets, value,
        },
        driver::{RuleTarget, fake::FakeOp},
        model::{Origin, PortSpec, Ports},
    };

    #[tokio::test]
    async fn keeping_a_hand_edit_makes_a_fixed_list_and_leaves_the_router() {
        let service = service();
        let d = hand_edited(&service).await;
        let writes = service.driver().write_attempts();
        let revision = shown(&service, d).await;

        service
            .keep_hand_edit(d, revision.clone(), NOW + 10)
            .await
            .unwrap();

        let model = model(&service).await;
        let entry = &model.destinations[&d];
        let destination = entry.stored.applied.as_ref().unwrap();
        assert_eq!(destination.kind, DestinationKind::Addresses);
        assert!(destination.domains.is_empty());
        let values: BTreeSet<_> = entry
            .applied_addresses
            .iter()
            .map(|e| e.value.clone())
            .collect();
        assert_eq!(values, set(&["192.0.2.1", "203.0.113.9"]));
        let known = entry
            .applied_addresses
            .iter()
            .find(|e| e.value == value("192.0.2.1"))
            .unwrap();
        assert!(
            matches!(known.origin, Origin::Domain(_)),
            "a resolved address keeps its domain"
        );
        assert_eq!(service.driver().write_attempts(), writes);
        assert!(service.plan(NOW + 10).await.unwrap().is_empty());
        assert!(hand_edits(&model, &service.driver().state()).is_empty());
        assert!(matches!(
            service.keep_hand_edit(d, revision, NOW + 20).await,
            Err(CoreError::NoHandEdit)
        ));
    }

    #[tokio::test]
    async fn keeping_a_hand_edit_keeps_the_note_of_a_typed_address() {
        let service = service();
        let mut typed = manual(&["192.0.2.1"]);
        typed[0].comment = "mine".into();
        let (d, _) = setup(&service, typed, &["lan"]).await;
        answer(&service, &["192.0.2.1"]);
        refresh(&service, d, NOW).await;
        apply_all(&service).await;
        look(&service, NOW).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("203.0.113.9")],
                ports: Ports::default(),
            };
        });
        let revision = shown(&service, d).await;

        service.keep_hand_edit(d, revision, NOW + 10).await.unwrap();

        let model = model(&service).await;
        let kept = model.destinations[&d]
            .applied_addresses
            .iter()
            .find(|e| e.value == value("192.0.2.1"))
            .unwrap()
            .clone();
        assert_eq!(kept.comment, "mine");
        assert_eq!(kept.origin, Origin::Manual);
    }

    #[tokio::test]
    async fn keeping_a_hand_edit_takes_the_routers_ports_with_its_addresses() {
        let service = service();
        let d = hand_edited(&service).await;
        let rule = rule_id(&service, d).await;
        let https = Ports::parse("443").unwrap();
        let on_router = https.clone();
        service.driver().external_edit(&rule, move |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("203.0.113.9")],
                ports: on_router,
            };
        });
        let revision = shown(&service, d).await;

        service.keep_hand_edit(d, revision, NOW + 10).await.unwrap();

        assert_eq!(applied(&service, d).await.ports, https);
        assert!(service.plan(NOW + 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_restore_whose_record_was_not_saved_is_saved_on_retry() {
        let service = service();
        let d = hand_edited(&service).await;
        // Tracking moved on: the record of what the rule holds changes too.
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        let revision = shown(&service, d).await;
        let fail = |fail| service.store().write(move |repo| repo.fail_synced(fail));
        fail(true).await.unwrap();

        let first = service.restore_tracking(d, revision.clone(), LATER).await;

        assert!(matches!(first, Err(CoreError::NotSaved(_))), "{first:?}");
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
        fail(false).await.unwrap();
        let writes = service.driver().write_attempts();

        service
            .restore_tracking(d, revision, LATER + 10)
            .await
            .unwrap();

        assert_eq!(service.driver().write_attempts(), writes, "no second write");
        let model = model(&service).await;
        let entry = &model.destinations[&d];
        assert_eq!(
            entry.synced.as_ref().map(|v| v.id),
            entry.applied_resolved.as_ref().map(|v| v.id)
        );
        assert_eq!(
            kinds(&service).await.last().map(String::as_str),
            Some(kind::HAND_EDIT_RESTORED)
        );
    }

    #[tokio::test]
    async fn a_restore_whose_record_was_not_saved_is_saved_by_the_next_look() {
        let service = service();
        let d = hand_edited(&service).await;
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        // A draft holds the destination back from the sync.
        service
            .store()
            .write(move |repo| {
                let mut draft = repo
                    .destinations()?
                    .into_iter()
                    .find_map(|s| s.applied.filter(|x| x.id == d))
                    .unwrap();
                draft.name = "Renamed".into();
                repo.save_destination_draft(Some(d), draft, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();
        let revision = shown(&service, d).await;
        let fail = |fail| service.store().write(move |repo| repo.fail_synced(fail));
        fail(true).await.unwrap();
        let restored = service.restore_tracking(d, revision, LATER).await;
        assert!(
            matches!(restored, Err(CoreError::NotSaved(_))),
            "{restored:?}"
        );
        fail(false).await.unwrap();
        let writes = service.driver().write_attempts();

        look(&service, LATER + 10).await;

        assert_eq!(service.driver().write_attempts(), writes, "no second write");
        let model = model(&service).await;
        let entry = &model.destinations[&d];
        assert!(entry.stored.draft.is_some(), "the draft stays");
        assert_eq!(
            entry.synced.as_ref().map(|v| v.id),
            entry.applied_resolved.as_ref().map(|v| v.id)
        );
        assert!(hand_edits(&model, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn restoring_tracking_writes_the_tracked_addresses_back() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        assert_eq!(applied(&service, d).await.kind, DestinationKind::Domains);
        assert!(hand_edits(&model(&service).await, &service.driver().state()).is_empty());
        assert_eq!(
            kinds(&service).await.last().unwrap(),
            kind::HAND_EDIT_RESTORED
        );
    }

    #[tokio::test]
    async fn restoring_tracking_does_not_wait_for_a_draft() {
        let service = service();
        let d = hand_edited(&service).await;
        // A draft of other domains: its apply waits for the choice.
        answer(&service, &["198.51.100.4"]);
        service
            .store()
            .write(move |repo| {
                let mut draft = repo
                    .destinations()?
                    .into_iter()
                    .find_map(|s| s.applied.filter(|x| x.id == d))
                    .unwrap();
                draft.domains = vec!["other.example".into()];
                repo.save_destination_draft(Some(d), draft, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        let model = model(&service).await;
        assert!(
            model.destinations[&d].stored.draft.is_some(),
            "the draft stays"
        );
        assert!(hand_edits(&model, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn restoring_tracking_puts_back_only_the_addresses() {
        let service = service();
        let d = hand_edited(&service).await;
        let rule = rule_id(&service, d).await;
        let web = Ports::new(vec![PortSpec::One(443)]).unwrap();
        service.driver().external_edit(&rule, |r| {
            if let RuleTarget::Addresses { ports, .. } = &mut r.target {
                *ports = web.clone();
            }
            r.name = "Renamed by hand".into();
        });
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        let rule = rule_of(&service, d).await;
        assert_eq!(targets(&rule), set(&["192.0.2.1"]));
        assert!(matches!(&rule.target, RuleTarget::Addresses { ports, .. } if *ports == web));
        assert_eq!(rule.name, "Renamed by hand");
    }

    #[tokio::test]
    async fn a_refused_write_of_the_tracked_addresses_keeps_its_class() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;
        let down = DriverError::Unavailable("down".into());
        service.driver().fail_next(FakeOp::Update, down.clone());

        let result = service.restore_tracking(d, revision, NOW + 10).await;

        assert!(
            matches!(&result, Err(CoreError::Driver(e)) if *e == down),
            "{result:?}"
        );
        assert!(!hand_edits(&model(&service).await, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn a_rule_gone_before_the_tracked_addresses_go_back_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        // Gone between the choice's look and the sync's.
        service.driver().external_delete_after_next_read(&rule);

        let result = service.restore_tracking(d, revision, NOW + 10).await;

        assert!(
            matches!(result, Err(CoreError::Driver(DriverError::Conflict))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn a_choice_about_an_older_tracked_version_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        // A new answer becomes Current; the router keeps the hand edit.
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        let writes = service.driver().write_attempts();

        let result = service.restore_tracking(d, seen.clone(), LATER).await;

        assert!(matches!(
            result,
            Err(CoreError::Driver(DriverError::Conflict))
        ));
        assert_eq!(service.driver().write_attempts(), writes);
        assert_ne!(
            shown(&service, d).await,
            seen,
            "the notice now shows the new version"
        );
    }

    #[tokio::test]
    async fn a_refused_choice_lets_the_model_show_the_router_anew() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        let cached = service.state(LATER).await.unwrap();
        service
            .driver()
            .external_edit(&rule, |r| r.name = "Moved".into());

        assert!(
            service
                .keep_hand_edit(d, seen.clone(), LATER)
                .await
                .is_err()
        );
        let after_keep = service.state(LATER).await.unwrap();
        assert_ne!(after_keep, cached, "Keep's refusal drops the cached look");

        service
            .driver()
            .external_edit(&rule, |r| r.name = "Moved again".into());
        assert!(service.restore_tracking(d, seen, LATER).await.is_err());
        assert_ne!(service.state(LATER).await.unwrap(), after_keep);
    }

    #[tokio::test]
    async fn a_choice_about_an_older_look_of_the_rule_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("198.51.100.7")],
                ports: Ports::default(),
            };
        });
        let writes = service.driver().write_attempts();

        for result in [
            service.keep_hand_edit(d, seen.clone(), NOW + 10).await,
            service.restore_tracking(d, seen, NOW + 10).await,
        ] {
            assert!(matches!(
                result,
                Err(CoreError::Driver(DriverError::Conflict))
            ));
        }

        assert_eq!(service.driver().write_attempts(), writes);
        assert_eq!(applied(&service, d).await.kind, DestinationKind::Domains);
        assert_eq!(
            targets(&rule_of(&service, d).await),
            set(&["192.0.2.1", "198.51.100.7"])
        );
    }
}
