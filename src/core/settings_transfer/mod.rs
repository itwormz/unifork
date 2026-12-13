//! Portable settings use the same validated draft edits as the editors.
mod file;
mod stage;

use aws_lc_rs::{
    digest::{Context, Digest, SHA256},
    hmac,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;

use super::{
    CoreError, Service,
    plan::{EffectiveModel, diverged_from_applied},
    settings::draft::LocalSettings,
};
use crate::{driver::RouterDriver, fetch::Fetcher, model::Timestamp, store::StoreError};

pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default, Serialize)]
pub(crate) struct ImportPreview {
    token: String,
    replaces_drafts: bool,
    changes: Vec<Change>,
    unresolved: Vec<Notice>,
    warnings: Vec<Notice>,
}

impl ImportPreview {
    fn seal(
        &mut self,
        key: &hmac::Key,
        fingerprint: Digest,
        confirmation: Option<String>,
        replace_drafts: bool,
    ) -> Result<(), StoreError> {
        if let Some(expected) = confirmation {
            let verified = URL_SAFE_NO_PAD
                .decode(expected)
                .ok()
                .is_some_and(|tag| hmac::verify(key, fingerprint.as_ref(), &tag).is_ok());
            if !verified || (self.replaces_drafts && !replace_drafts) {
                return Err(invalid(
                    "Import preview changed or replacement of drafts was not confirmed. Preview the file again.",
                ));
            }
        }
        self.token = URL_SAFE_NO_PAD.encode(hmac::sign(key, fingerprint.as_ref()));
        Ok(())
    }
}

#[derive(Serialize)]
struct Change {
    action: &'static str,
    kind: &'static str,
    name: String,
}

#[derive(Serialize)]
struct Notice {
    code: &'static str,
    name: String,
    reference: Option<String>,
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    pub(crate) async fn export_settings(&self, now: Timestamp) -> Result<Vec<u8>, CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        Ok(self
            .store
            .read(move |repo| file::export(repo, &state, now))
            .await?)
    }

    pub(crate) async fn import_settings(
        &self,
        bytes: bytes::Bytes,
        key: hmac::Key,
        confirmation: Option<String>,
        replace_drafts: bool,
    ) -> Result<ImportPreview, CoreError> {
        let file = file::SettingsFile::parse(&bytes)?;
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        let caps = self.driver.capabilities();
        let confirm = confirmation.is_some();
        let process = move |repo: &crate::store::Repo| {
            let model = EffectiveModel::load(repo)?;
            let settings_draft = LocalSettings::draft(repo)?;
            let diverged = diverged_from_applied(&model, &state, &caps);
            if !diverged.is_empty() {
                return Ok(Err(CoreError::Diverged(diverged)));
            }
            let mut preview = ImportPreview {
                replaces_drafts: settings_draft.is_some()
                    || model.groups.values().any(|g| g.draft.is_some())
                    || model
                        .destinations
                        .values()
                        .any(|d| d.stored.draft.is_some()),
                ..Default::default()
            };
            let mut fingerprint = Context::new(&SHA256);
            fingerprint.update(aws_lc_rs::digest::digest(&SHA256, &bytes).as_ref());
            fingerprint.update(&file::encode(&(
                &model.groups,
                &model.destinations,
                &settings_draft,
                LocalSettings::applied(repo)?,
            ))?);
            stage::replace(repo, &model, &state, file, &mut preview)?;
            let staged = EffectiveModel::load(repo)?;
            fingerprint.update(&file::encode(&(
                &preview,
                &staged.groups,
                &staged.destinations,
                LocalSettings::draft(repo)?,
            ))?);
            preview.seal(&key, fingerprint.finish(), confirmation, replace_drafts)?;
            Ok(Ok(preview))
        };
        // A preview exercises validation and ID allocation, then rolls back the transaction.
        if confirm {
            self.store.write(process).await?
        } else {
            self.store.preview(process).await?
        }
    }
}

fn invalid(error: impl std::fmt::Display) -> StoreError {
    StoreError::Invalid(error.to_string())
}
