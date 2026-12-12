//! Persistence and validation of DNS and address refresh settings.
use crate::{
    model::RefreshSettings,
    store::{Repo, StoreError},
};

const SETTINGS_KEY: &str = "refresh";

/// The stored settings, or the defaults when none were saved.
pub fn load_settings(repo: &Repo) -> Result<RefreshSettings, StoreError> {
    repo.setting(SETTINGS_KEY)?
        .map(|value| serde_json::from_value(value).map_err(settings_error))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub fn save_settings(repo: &Repo, s: &RefreshSettings) -> Result<(), StoreError> {
    repo.set_setting(
        SETTINGS_KEY,
        serde_json::to_value(s).map_err(settings_error)?,
    )
}

fn settings_error(e: serde_json::Error) -> StoreError {
    StoreError::Corrupt(format!("refresh settings: {e}"))
}

/// Why settings are refused, `None` when they are fine.
pub(in crate::core) fn validate(s: &RefreshSettings) -> Result<(), &'static str> {
    if !(60..=86_400).contains(&s.ttl_min) || s.ttl_min > s.ttl_max || s.ttl_max > 86_400 {
        return Err("60 ≤ ttl_min ≤ ttl_max ≤ 86400");
    }
    if !(5..=1440).contains(&s.list_minutes) {
        return Err("list_minutes: 5–1440");
    }
    if !(s.shrink > 0.0 && s.shrink < 1.0 && s.grow > 1.0 && s.grow.is_finite()) {
        return Err("0 < shrink < 1 < grow");
    }
    if s.widest_v4 > 32 || s.widest_v6 > 128 {
        return Err("widest_v4 ≤ 32, widest_v6 ≤ 128");
    }
    if s.keep_count < 1 {
        return Err("keep_count ≥ 1");
    }
    if s.resolvers.len() > 5 {
        return Err("не больше 5 резолверов");
    }
    Ok(())
}
