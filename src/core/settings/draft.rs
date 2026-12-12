use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::refresh;
use crate::core::plan::{PlanItem, PlanKind};
use crate::{
    model::{ExitId, RefreshSettings},
    store::{Repo, StoreError},
};

const KEY: &str = "portable_settings_draft";
pub(in crate::core) const ITEM_ID: &str = "settings:portable";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::core) struct LocalSettings {
    pub refresh: RefreshSettings,
    pub exit_labels: BTreeMap<ExitId, String>,
}

impl LocalSettings {
    pub(in crate::core) fn applied(repo: &Repo) -> Result<Self, StoreError> {
        Ok(Self {
            refresh: refresh::load_settings(repo)?,
            exit_labels: repo.exit_labels()?,
        })
    }

    pub(in crate::core) fn draft(repo: &Repo) -> Result<Option<Self>, StoreError> {
        repo.setting(KEY)?
            .map(|value| {
                serde_json::from_value(value)
                    .map_err(|error| StoreError::Corrupt(error.to_string()))
            })
            .transpose()
    }

    pub(in crate::core) fn stage(&self, repo: &Repo) -> Result<(), StoreError> {
        let value =
            serde_json::to_value(self).map_err(|error| StoreError::Invalid(error.to_string()))?;
        repo.set_setting(KEY, value)
    }
}

pub(in crate::core) fn discard(repo: &Repo) -> Result<(), StoreError> {
    repo.delete_setting(KEY)
}

pub(in crate::core) fn plan_item(repo: &Repo) -> Result<Option<PlanItem>, StoreError> {
    Ok(LocalSettings::draft(repo)?.map(|_| PlanItem {
        id: ITEM_ID.into(),
        kind: PlanKind::LocalSettings,
        title: "DNS, address refresh and exit labels".into(),
        affects: Vec::new(),
        blocked: Vec::new(),
        needs_confirmation: false,
        rule_name: None,
        recreate: false,
    }))
}

pub(in crate::core) fn apply(repo: &Repo) -> Result<(), StoreError> {
    if let Some(settings) = LocalSettings::draft(repo)? {
        refresh::save_settings(repo, &settings.refresh)?;
        for id in repo.exit_labels()?.keys() {
            if !settings.exit_labels.contains_key(id) {
                repo.clear_exit_label(id)?;
            }
        }
        for (id, label) in settings.exit_labels {
            repo.set_exit_label(&id, &label)?;
        }
        discard(repo)?;
    }
    Ok(())
}

pub(crate) fn pending(repo: &Repo) -> Result<bool, StoreError> {
    Ok(LocalSettings::draft(repo)?.is_some())
}
