//! Publish README.md as UniFork's Docker Hub repository description.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::{Captures, Regex};
use serde_json::{Value, json};

const README: &str = "README.md";
const API: &str = "https://hub.docker.com/v2";
/// Docker Hub's limits, in bytes.
const FULL_LIMIT: usize = 25_000;
const SHORT_LIMIT: usize = 100;
const IMAGES: [&str; 6] = [".png", ".svg", ".jpg", ".jpeg", ".gif", ".webp"];

static SCHEME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*:").expect("valid regex"));
/// The target of a markdown link or image, and the value of an HTML src or href.
static TARGET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?P<left>\]\(|\b(?:src|href)=")(?P<url>[^)"\s]+)"#).expect("valid regex")
});

/// Where a README target points from outside the repository, at `git_ref`.
fn absolute(url: &str, repository: &str, git_ref: &str) -> String {
    if SCHEME.is_match(url) || url.starts_with("//") {
        return url.to_string();
    }
    if url.starts_with('#') {
        return format!("https://github.com/{repository}/blob/{git_ref}/{README}{url}");
    }
    let path = url.strip_prefix("./").unwrap_or(url);
    let file = path.split('#').next().unwrap_or("").to_lowercase();
    if IMAGES.iter().any(|ext| file.ends_with(ext)) {
        return format!("https://raw.githubusercontent.com/{repository}/{git_ref}/{path}");
    }
    format!("https://github.com/{repository}/blob/{git_ref}/{path}")
}

/// The README with every relative target made absolute at `git_ref`.
pub fn render(readme: &str, repository: &str, git_ref: &str) -> Result<String, String> {
    let full = TARGET.replace_all(readme, |m: &Captures| {
        format!("{}{}", &m["left"], absolute(&m["url"], repository, git_ref))
    });
    let size = full.len();
    if size > FULL_LIMIT {
        return Err(format!(
            "The README is {size} bytes; Docker Hub takes at most {FULL_LIMIT}"
        ));
    }
    Ok(full.into_owned())
}

/// Docker Hub login from the environment, read through `get`.
fn credentials(get: impl Fn(&str) -> Option<String>) -> Result<(String, String), String> {
    let need = |name: &str| {
        get(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{name} is not set"))
    };
    Ok((need("DOCKERHUB_USERNAME")?, need("DOCKERHUB_TOKEN")?))
}

/// Sends `body` to Docker Hub. `what` names the request in errors; the URL is
/// left out because it carries the account name.
fn call(
    agent: &ureq::Agent,
    patch: bool,
    url: &str,
    what: &str,
    body: &Value,
    token: Option<&str>,
) -> Result<Value, String> {
    let fail = |e: ureq::Error| format!("Docker Hub {what} failed: {e}");
    let mut request = if patch {
        agent.patch(url)
    } else {
        agent.post(url)
    };
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request.send_json(body).map_err(fail)?;
    response
        .body_mut()
        .read_json::<Value>()
        .map_err(|e| format!("Docker Hub answered the {what} with invalid JSON: {e}"))
}

pub fn publish(
    root: &Path,
    repository: &str,
    git_ref: &str,
    description: &str,
) -> Result<(), String> {
    if description.len() > SHORT_LIMIT {
        return Err(format!(
            "The short description is longer than {SHORT_LIMIT} bytes"
        ));
    }
    let (username, secret) = credentials(|name| std::env::var(name).ok())?;
    let readme = std::fs::read_to_string(root.join(README))
        .map_err(|e| format!("Cannot read {README}: {e}"))?;
    let full = render(&readme, repository, git_ref)?;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let login = json!({"identifier": username, "secret": secret});
    let token = call(
        &agent,
        false,
        &format!("{API}/auth/token"),
        "login",
        &login,
        None,
    )?["access_token"]
        .as_str()
        .ok_or("Docker Hub did not return an access token")?
        .to_string();
    let hub = format!("{username}/unifork");
    let body = json!({"full_description": full, "description": description});
    let saved = call(
        &agent,
        true,
        &format!("{API}/repositories/{hub}/"),
        "description update",
        &body,
        Some(&token),
    )?;
    if saved["full_description"].as_str() != Some(full.as_str()) {
        return Err("Docker Hub did not keep the description it was sent".to_string());
    }
    println!("The Docker Hub description is the README at {git_ref}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "itwormz/unifork";
    const REF: &str = "v1.2.3";
    const BLOB: &str = "https://github.com/itwormz/unifork/blob/v1.2.3/";
    const RAW: &str = "https://raw.githubusercontent.com/itwormz/unifork/v1.2.3/";

    fn rendered(text: &str) -> String {
        render(text, REPO, REF).unwrap()
    }

    #[test]
    fn relative_links_point_at_the_tag_on_github() {
        assert_eq!(
            rendered("[guide](CONTRIBUTING.md) and [Русский](./README.ru.md)"),
            format!("[guide]({BLOB}CONTRIBUTING.md) and [Русский]({BLOB}README.ru.md)")
        );
    }

    #[test]
    fn images_point_at_their_raw_file() {
        assert_eq!(
            rendered("![map](docs/map.png)\n<img src=\"assets/logo.svg\" width=\"144\">"),
            format!("![map]({RAW}docs/map.png)\n<img src=\"{RAW}assets/logo.svg\" width=\"144\">")
        );
    }

    #[test]
    fn an_anchor_points_into_the_readme_on_github() {
        assert_eq!(
            rendered("[below](#-docker)"),
            format!("[below]({BLOB}README.md#-docker)")
        );
    }

    #[test]
    fn absolute_targets_stay() {
        let text = "[a](https://example.com/x.png) [m](mailto:a@example.com) <a href=\"//cdn.example.com/\">";
        assert_eq!(rendered(text), text);
    }

    #[test]
    fn a_readme_over_the_limit_is_refused() {
        assert!(render(&"я".repeat(FULL_LIMIT / 2 + 1), REPO, REF).is_err());
    }

    #[test]
    fn the_readme_leaves_no_relative_target() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let readme = std::fs::read_to_string(root.join(README)).unwrap();
        let full = rendered(&readme);
        let target = Regex::new(r#"(?:\]\(|\b(?:src|href)=")([^)"\s]+)"#).unwrap();
        let mut found = 0;
        for cap in target.captures_iter(&full) {
            found += 1;
            let url = &cap[1];
            assert!(
                url.starts_with("https://") || url.starts_with("mailto:"),
                "{url}"
            );
        }
        assert!(found > 0);
    }

    #[test]
    fn publish_requires_credentials() {
        let none = |_: &str| None;
        assert!(
            credentials(none)
                .unwrap_err()
                .contains("DOCKERHUB_USERNAME")
        );
        let only_user = |name: &str| (name == "DOCKERHUB_USERNAME").then(|| "u".to_string());
        assert!(
            credentials(only_user)
                .unwrap_err()
                .contains("DOCKERHUB_TOKEN")
        );
        let empty = |_: &str| Some(String::new());
        assert!(credentials(empty).is_err());
        let both = |name: &str| Some(format!("{name}-value"));
        assert_eq!(
            credentials(both).unwrap(),
            (
                "DOCKERHUB_USERNAME-value".to_string(),
                "DOCKERHUB_TOKEN-value".to_string()
            )
        );
    }

    #[test]
    fn short_description_over_100_bytes_is_refused() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let error = publish(root, REPO, REF, &"я".repeat(51)).unwrap_err();
        assert!(error.contains("100 bytes"), "{error}");
    }
}
