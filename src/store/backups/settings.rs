use serde::{Deserialize, Serialize};

use crate::store::StoreError;

const DAY: i64 = 86_400;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Schedule {
    Off,
    Daily,
    Weekly,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Settings {
    pub enabled: bool,
    pub schedule: Schedule,
    /// Monday is zero.
    pub weekday: u8,
    /// Minutes after midnight UTC.
    pub minute: u16,
    pub before_apply: bool,
    pub before_restore: bool,
    #[serde(default = "enabled_by_default")]
    pub before_update: bool,
    pub keep: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            schedule: Schedule::Daily,
            weekday: 0,
            minute: 180,
            before_apply: true,
            before_restore: true,
            before_update: true,
            keep: 7,
        }
    }
}

fn enabled_by_default() -> bool {
    true
}

impl Settings {
    pub(super) fn validate(self) -> Result<(), StoreError> {
        if self.weekday > 6 || self.minute >= 1440 || !(1..=365).contains(&self.keep) {
            return Err(StoreError::Invalid(
                "invalid backup weekday, time or retention".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Policy {
    pub settings: Settings,
    last_day: Option<i64>,
}

impl Policy {
    pub fn due(&self, now: i64) -> Option<i64> {
        let day = utc_day(now);
        let matching_day = match self.settings.schedule {
            Schedule::Off => false,
            Schedule::Daily => true,
            Schedule::Weekly => (day + 3).rem_euclid(7) == i64::from(self.settings.weekday),
        };
        (self.settings.enabled
            && matching_day
            && now.rem_euclid(DAY) / 60 >= i64::from(self.settings.minute)
            && self.last_day.is_none_or(|last| day > last))
        .then_some(day)
    }

    pub fn mark_run(&mut self, day: i64) {
        self.last_day = Some(day);
    }
}

pub(super) fn utc_day(now: i64) -> i64 {
    now.div_euclid(DAY)
}
