//! The single admin: password login, signed session cookie, same-site check.

use std::{io::Read, path::Path, sync::Arc};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Form,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{App, BRAND_HEAD, Error, session::Sessions};
use crate::{driver::RouterDriver, fetch::Fetcher};

/// Who may log in, and the sessions issued to them.
pub struct Auth {
    user: String,
    password_hash: String,
    sessions: Sessions,
}

impl Auth {
    /// `password_hash` must be an Argon2id PHC string; `secure` issues
    /// `__Host-` cookies that browsers send over HTTPS only.
    pub fn new(
        user: &str,
        password_hash: &str,
        session_key: &str,
        secure: bool,
    ) -> Result<Auth, Error> {
        if user.is_empty() || user.contains(':') {
            return Err("invalid UNIFORK_ADMIN_USER".into());
        }
        if PasswordHash::new(password_hash)?.algorithm.as_str() != "argon2id" {
            return Err("UNIFORK_ADMIN_PASSWORD_HASH must be an Argon2id PHC hash".into());
        }
        Ok(Auth {
            sessions: Sessions::new(session_key, user, password_hash, secure)?,
            user: user.to_owned(),
            password_hash: password_hash.to_owned(),
        })
    }

    /// The configured login name.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// Reads `UNIFORK_ADMIN_USER` (default `admin`) and
    /// `UNIFORK_ADMIN_PASSWORD_HASH`. The session key lives in `data_dir`,
    /// created on first start.
    pub fn from_env(data_dir: &Path, secure: bool) -> Result<Auth, Error> {
        let var = |name| {
            std::env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        Auth::configure(
            var("UNIFORK_ADMIN_USER"),
            var("UNIFORK_ADMIN_PASSWORD_HASH"),
            data_dir,
            secure,
        )
    }

    pub(super) fn configure(
        user: Option<String>,
        password_hash: Option<String>,
        data_dir: &Path,
        secure: bool,
    ) -> Result<Auth, Error> {
        let user = user.unwrap_or_else(|| "admin".into());
        let password_hash = password_hash.ok_or(
            "UNIFORK_ADMIN_PASSWORD_HASH is required; create it with `unifork hash-password`",
        )?;
        Auth::new(&user, &password_hash, &session_key(data_dir)?, secure)
    }

    pub(super) fn settings_import_key(&self) -> aws_lc_rs::hmac::Key {
        self.sessions.settings_import_key()
    }

    pub(super) fn authorized(&self, headers: &HeaderMap) -> bool {
        headers
            .get(header::COOKIE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|cookie| self.sessions.valid(cookie))
    }

    /// A `Cookie` header value carrying a fresh valid session.
    #[cfg(feature = "fake-driver")]
    pub(super) fn session_cookie(&self) -> String {
        let issued = self.sessions.issue();
        issued.split(';').next().unwrap_or_default().to_owned()
    }
}

/// Asks for a password and prints its Argon2id PHC hash.
pub fn hash_password() -> Result<(), Error> {
    println!("{}", hash(&read_password()?)?);
    Ok(())
}

/// On a terminal, asks twice without echo. Otherwise reads standard input,
/// so the password can also be piped in.
fn read_password() -> Result<String, Error> {
    let stdin = std::io::stdin();
    #[cfg(unix)]
    if rustix::termios::isatty(&stdin) {
        let password = prompt(&stdin, "Password: ")?;
        if prompt(&stdin, "Repeat password: ")? != password {
            return Err("the passwords do not match".into());
        }
        return Ok(password);
    }
    let mut password = String::new();
    stdin.lock().take(4096).read_to_string(&mut password)?;
    Ok(password.trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(unix)]
fn prompt(stdin: &std::io::Stdin, label: &str) -> Result<String, Error> {
    use std::io::BufRead;

    use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

    eprint!("{label}");
    let echoing = tcgetattr(stdin)?;
    let mut silent = echoing.clone();
    silent.local_modes.remove(LocalModes::ECHO);
    tcsetattr(stdin, OptionalActions::Now, &silent)?;
    let mut line = String::new();
    let read = stdin.lock().take(4096).read_line(&mut line);
    tcsetattr(stdin, OptionalActions::Now, &echoing)?;
    eprintln!();
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

pub(super) fn hash(password: &str) -> Result<String, Error> {
    if password.len() < 12 {
        return Err("the admin password must be at least 12 bytes".into());
    }
    let mut salt = [0; 16];
    aws_lc_rs::rand::SecureRandom::fill(&aws_lc_rs::rand::SystemRandom::new(), &mut salt)
        .map_err(|_| "no system randomness")?;
    Ok(Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt)?
        .to_string())
}

const SESSION_KEY_FILE: &str = "session.key";

/// The key that signs session cookies, made once per installation. Removing
/// the file signs everyone out.
fn session_key(data_dir: &Path) -> Result<String, Error> {
    let path = data_dir.join(SESSION_KEY_FILE);
    let mut bytes = [0; 32];
    aws_lc_rs::rand::SecureRandom::fill(&aws_lc_rs::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| "no system randomness")?;
    let fresh: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    match super::listen::write_private(&path, fresh.as_bytes()) {
        Ok(()) => Ok(fresh),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(std::fs::read_to_string(&path)?.trim().to_owned())
        }
        Err(error) => Err(format!("cannot create {}: {error}", path.display()).into()),
    }
}

/// Browsers mark cross-origin requests; only those are refused.
pub(super) fn same_site(headers: &HeaderMap) -> bool {
    !matches!(
        headers
            .get("sec-fetch-site")
            .and_then(|value| value.to_str().ok()),
        Some("cross-site" | "same-site")
    )
}

#[derive(Deserialize)]
pub(super) struct Credentials {
    user: String,
    password: String,
}

pub(super) fn login_page(failed: bool) -> Response {
    let notice = if failed {
        r#"<p class="error" role="alert">Wrong user name or password.</p>"#
    } else {
        ""
    };
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>UniFork · Sign in</title>
{BRAND_HEAD}
<style>html{{color-scheme:dark}}body{{margin:0;background:#10141c;color:#e9eff8;font:16px system-ui}}main{{max-width:380px;margin:12vh auto;padding:24px}}h1{{margin:0 0 14px}}h1 img{{display:block;width:208px;height:auto;margin-left:-9px}}form{{background:#1b2330;border:1px solid #364358;border-radius:12px;padding:20px}}label{{display:grid;gap:6px;margin:0 0 16px}}input,button{{font:inherit;border:1px solid #47566e;border-radius:7px;padding:9px;color:inherit;background:#10141c}}button{{background:#215bc9;cursor:pointer}}.error{{color:#ffb5b5}}</style>
<main><h1><img src="/assets/brand/unifork/logo.svg" width="268" height="88" alt="UniFork"></h1><form action="/login" method="post"><h2>Sign in</h2>{notice}<label>User name<input name="user" autocomplete="username" required autofocus></label><label>Password<input name="password" type="password" autocomplete="current-password" required></label><button>Sign in</button></form></main></html>"#
    );
    let status = if failed {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::OK
    };
    (status, [(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
}

pub(super) async fn login<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
    headers: HeaderMap,
    Form(credentials): Form<Credentials>,
) -> Response {
    authenticate(&app.auth, &headers, credentials).await
}

pub(super) async fn authenticate(
    auth: &Auth,
    headers: &HeaderMap,
    credentials: Credentials,
) -> Response {
    if !same_site(headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let user = auth.user.clone();
    let password_hash = auth.password_hash.clone();
    let valid = tokio::task::spawn_blocking(move || {
        credentials.user == user
            && credentials.password.len() <= 4096
            && PasswordHash::new(&password_hash).is_ok_and(|hash| {
                Argon2::default()
                    .verify_password(credentials.password.as_bytes(), &hash)
                    .is_ok()
            })
    })
    .await
    .unwrap_or(false);
    if !valid {
        return login_page(true);
    }
    (
        [(header::SET_COOKIE, auth.sessions.issue())],
        Redirect::to("/"),
    )
        .into_response()
}

pub(super) async fn logout<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
    headers: HeaderMap,
) -> Response {
    if !same_site(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    (
        [(header::SET_COOKIE, app.auth.sessions.clear())],
        Redirect::to("/login"),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_made_by_an_earlier_release_still_signs_in() {
        // `unifork hash-password` of UniFork 0.0.2, built on argon2 0.5.
        const EARLIER: &str = "$argon2id$v=19$m=19456,t=2,p=1$F8X/PsMH/vjnAKl4dB58Hg$yhJExw6O/wYbldVvydXtZaVJfvS1aj2A1TA9lW3npc4";
        let parsed = PasswordHash::new(EARLIER).unwrap();
        let verify = |password: &[u8]| Argon2::default().verify_password(password, &parsed);
        assert!(verify(b"correct horse battery staple").is_ok());
        assert!(verify(b"correct horse battery stapler").is_err());
    }

    #[test]
    fn hash_is_required_and_the_user_defaults_to_admin() {
        let dir = tempfile::tempdir().unwrap();
        let hashed = hash("correct horse battery").unwrap();
        let auth = Auth::configure(None, Some(hashed), dir.path(), true).unwrap();
        assert_eq!(auth.user(), "admin");
        let parsed = PasswordHash::new(&auth.password_hash).unwrap();
        assert!(
            Argon2::default()
                .verify_password(b"correct horse battery", &parsed)
                .is_ok()
        );
        let missing = Auth::configure(None, None, dir.path(), true).err().unwrap();
        assert!(missing.to_string().contains("hash-password"));
    }

    #[test]
    fn short_passwords_are_not_hashed() {
        assert!(hash("short").is_err());
    }

    #[test]
    fn session_key_is_created_private_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let first = session_key(dir.path()).unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(session_key(dir.path()).unwrap(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.path().join(SESSION_KEY_FILE);
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
