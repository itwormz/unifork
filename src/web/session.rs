use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

const LIFETIME: u64 = 4 * 60 * 60;

pub struct Sessions {
    key: hmac::Key,
    binding: String,
    secure: bool,
}

impl Sessions {
    pub fn new(key: &str, user: &str, hash: &str, secure: bool) -> Result<Self, &'static str> {
        if key.len() < 32 {
            return Err("the session key must have at least 32 bytes");
        }
        Ok(Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes()),
            binding: format!("{user}\n{hash}"),
            secure,
        })
    }

    pub(super) fn settings_import_key(&self) -> hmac::Key {
        let derived = hmac::sign(&self.key, b"unifork-settings-import-v1");
        hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref())
    }

    fn name(&self) -> &'static str {
        if self.secure {
            "__Host-unifork_session"
        } else {
            "unifork_session"
        }
    }

    fn signing_input(&self, expiration: &str) -> String {
        format!("unifork-session-v1\n{}\n{expiration}", self.binding)
    }

    fn cookie(&self, value: &str, age: u64) -> String {
        let security = if self.secure { "; Secure" } else { "" };
        format!(
            "{}={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{security}",
            self.name()
        )
    }

    pub fn issue(&self) -> String {
        let expiration = (now() + LIFETIME).to_string();
        let signature = hmac::sign(&self.key, self.signing_input(&expiration).as_bytes());
        let value = format!(
            "{expiration}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        );
        self.cookie(&value, LIFETIME)
    }

    pub fn clear(&self) -> String {
        self.cookie("", 0)
    }

    pub fn valid(&self, cookie_header: &str) -> bool {
        cookie_header.split(';').any(|entry| {
            let Some((name, value)) = entry.trim().split_once('=') else {
                return false;
            };
            name == self.name() && self.validate_value(value)
        })
    }

    fn validate_value(&self, value: &str) -> bool {
        let Some((expiration, signature)) = value.split_once('.') else {
            return false;
        };
        let Ok(until) = expiration.parse::<u64>() else {
            return false;
        };
        let Ok(signature) = URL_SAFE_NO_PAD.decode(signature) else {
            return false;
        };
        now() < until
            && hmac::verify(
                &self.key,
                self.signing_input(expiration).as_bytes(),
                &signature,
            )
            .is_ok()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tampering_and_changed_admin_configuration() {
        let key = "a".repeat(32);
        let sessions = Sessions::new(&key, "admin", "initial-password-hash", true).unwrap();
        let cookie = sessions.issue();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict; Secure"));
        assert!(sessions.valid(&cookie));
        let changed = Sessions::new(&key, "admin", "new-password-hash", true).unwrap();
        assert!(!changed.valid(&cookie));
        assert!(!sessions.valid("__Host-unifork_session=1234567890.bogus"));
        assert!(!sessions.valid(&sessions.clear()));
    }
}
