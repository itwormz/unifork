use std::{
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};

use rcgen::generate_simple_self_signed;
use reqwest::{Client, StatusCode};
use rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;
use unifork::{
    driver::unifi::{Config, Fingerprint},
    store::Store,
    web::{controller_access, setup},
};

const CONTROLLER_KEY: &str = "synthetic-controller-key";
const PASSWORD: &str = "synthetic-admin-password";
const BIN: &str = env!("CARGO_BIN_EXE_unifork");

struct Gateway {
    origin: String,
    pin: String,
    pem: String,
    requests: tokio::sync::mpsc::UnboundedReceiver<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Gateway {
    async fn start() -> Self {
        let cert = generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let pin = Fingerprint::of(cert.cert.der()).to_string();
        let pem = cert.cert.pem();
        let config = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )
        .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("https://{}", listener.local_addr().unwrap());
        let (sender, requests) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let sender = sender.clone();
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut stream = BufReader::new(tls);
                    let mut token = None;
                    loop {
                        let mut line = String::new();
                        if stream.read_line(&mut line).await.unwrap_or_default() == 0 {
                            return;
                        }
                        if line == "\r\n" {
                            break;
                        }
                        if let Some((name, value)) = line.split_once(':')
                            && name.eq_ignore_ascii_case("x-api-key")
                        {
                            token = Some(value.trim().to_owned());
                        }
                    }
                    let (status, body) = match token.as_deref() {
                        Some(CONTROLLER_KEY) => {
                            let _ = sender.send(());
                            ("200 OK", "[]")
                        }
                        Some("forbidden") => ("403 Forbidden", "[]"),
                        Some("missing-api") => ("404 Not Found", "[]"),
                        Some("invalid-json") => ("200 OK", "{}"),
                        _ => ("401 Unauthorized", "[]"),
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len(),
                    );
                    let _ = stream.get_mut().write_all(response.as_bytes()).await;
                });
            }
        });
        Self {
            origin,
            pin,
            pem,
            requests,
            task,
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Process {
    child: Child,
    _tls_files: tempfile::TempDir,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn command(dir: &Path) -> Command {
    let mut command = Command::new(BIN);
    command.env_clear().env("UNIFORK_DATA_DIR", dir);
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    command
}

async fn offline_state() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    Store::open(&dir.path().join("unifork.db"))
        .unwrap()
        .write(|repo| repo.set_setting("check_for_updates", false.into()))
        .await
        .unwrap();
    dir
}

async fn start(mut command: Command) -> (String, Client, Process) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let tls_files = tempfile::tempdir().unwrap();
    let tls = generate_simple_self_signed(vec![address.ip().to_string()]).unwrap();
    let cert_path = tls_files.path().join("unifork.pem");
    let key_path = tls_files.path().join("unifork-key.pem");
    std::fs::write(&cert_path, tls.cert.pem()).unwrap();
    std::fs::write(&key_path, tls.signing_key.serialize_pem()).unwrap();
    let client = Client::builder()
        .no_proxy()
        .tls_certs_only([reqwest::Certificate::from_der(tls.cert.der()).unwrap()])
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    let mut process = Process {
        child: command
            .arg("serve")
            .env("UNIFORK_BIND", address.to_string())
            .env("UNIFORK_TLS_CERT", cert_path)
            .env("UNIFORK_TLS_KEY", key_path)
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
        _tls_files: tls_files,
    };
    tokio::time::timeout(Duration::from_secs(8), async {
        while tokio::net::TcpStream::connect(address).await.is_err() {
            assert!(
                process.child.try_wait().unwrap().is_none(),
                "UniFork exited before binding"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("UniFork did not bind");
    (format!("https://{address}"), client, process)
}

fn form(request: reqwest::RequestBuilder, fields: &[(&str, &str)]) -> reqwest::RequestBuilder {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields.iter().copied())
        .finish();
    request
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
}

async fn login(client: &Client, url: &str) -> String {
    let response = form(
        client.post(format!("{url}/login")),
        &[("user", "admin"), ("password", PASSWORD)],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}

async fn wait_for_application(client: &Client, url: &str) {
    let health = format!("{url}/healthz");
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(response) = client.get(&health).send().await
                && response.text().await.is_ok_and(|body| body == "ok")
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("UniFork did not finish onboarding");
}

#[tokio::test]
async fn environment_installation_confirms_certificate_before_sending_token() {
    let mut gateway = Gateway::start().await;
    let dir = offline_state().await;
    let password_hash = {
        use std::io::Write;
        let mut process = Command::new(BIN)
            .arg("hash-password")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        process
            .stdin
            .take()
            .unwrap()
            .write_all(PASSWORD.as_bytes())
            .unwrap();
        let output = process.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let env = || {
        let mut command = command(dir.path());
        command
            .env("UNIFORK_CONTROLLER_URL", &gateway.origin)
            .env("UNIFORK_CONTROLLER_API_KEY", CONTROLLER_KEY)
            .env("UNIFORK_ADMIN_PASSWORD_HASH", &password_hash)
            .env("UNIFORK_SETUP", "1");
        command
    };
    let (url, client, process) = start(env()).await;
    assert_eq!(
        client.get(&url).send().await.unwrap().status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        client.post(&url).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    for (size, status) in [
        (8 * 1024, StatusCode::UNAUTHORIZED),
        (17 * 1024, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        assert_eq!(
            form(
                client.post(format!("{url}/login")),
                &[("user", "admin"), ("password", &"x".repeat(size))],
            )
            .send()
            .await
            .unwrap()
            .status(),
            status,
        );
    }
    let cookie = login(&client, &url).await;
    let page = client
        .get(&url)
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains(&gateway.pin));
    assert!(page.contains(&gateway.origin));
    assert!(!page.contains(CONTROLLER_KEY));
    assert_eq!(
        client
            .post(&url)
            .header("cookie", &cookie)
            .header("sec-fetch-site", "cross-site")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert!(gateway.requests.try_recv().is_err());
    let response = client
        .post(&url)
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("Controller connection verified")
    );
    assert!(gateway.requests.try_recv().is_ok());
    let settings = std::fs::read_to_string(dir.path().join("controller-trust.json")).unwrap();
    assert!(!settings.contains(CONTROLLER_KEY));
    wait_for_application(&client, &url).await;
    drop(process);

    let (url, client, _process) = start(env()).await;
    assert_eq!(
        client
            .get(format!("{url}/healthz"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "ok"
    );
    let mut check = env();
    let output = tokio::task::spawn_blocking(move || check.arg("check").output().unwrap())
        .await
        .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"PBR:"));

    let explicit_dir = tempfile::tempdir().unwrap();
    let ca = explicit_dir.path().join("controller.pem");
    std::fs::write(&ca, &gateway.pem).unwrap();
    for (name, value) in [
        ("UNIFORK_CONTROLLER_CA_FILE", ca.as_os_str()),
        ("UNIFORK_CONTROLLER_FINGERPRINT", gateway.pin.as_ref()),
    ] {
        let mut check = env();
        check
            .env("UNIFORK_DATA_DIR", explicit_dir.path())
            .env(name, value);
        let output = tokio::task::spawn_blocking(move || check.arg("check").output().unwrap())
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.starts_with(b"PBR:"));
    }
}

#[test]
fn onboarding_surfaces_unreadable_settings_and_trust_files() {
    let dir = tempfile::tempdir().unwrap();
    let controller = Config::new("https://192.0.2.1", "default", CONTROLLER_KEY).unwrap();
    assert!(setup::Settings::load(dir.path()).unwrap().is_none());
    assert!(
        controller_access::saved_fingerprint(dir.path(), &controller)
            .unwrap()
            .is_none()
    );
    std::fs::create_dir(dir.path().join("controller-setup.json")).unwrap();
    std::fs::create_dir(dir.path().join("controller-trust.json")).unwrap();
    assert!(setup::Settings::load(dir.path()).is_err());
    assert!(controller_access::saved_fingerprint(dir.path(), &controller).is_err());
}

#[tokio::test]
async fn first_run_checks_connection_and_persists_only_after_save() {
    let gateway = Gateway::start().await;
    let dir = offline_state().await;
    let mut command = command(dir.path());
    command.env("UNIFORK_SETUP", "1");
    let (url, client, _process) = start(command).await;
    let endpoint = format!("{url}/setup");
    let page = client
        .get(&endpoint)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("First-run setup"));
    let send = |action: &str, token: &str, pin: &str, password: &str| {
        form(
            client.post(&endpoint),
            &[
                ("action", action),
                ("url", gateway.origin.trim_start_matches("https://")),
                ("api_key", token),
                ("fingerprint", pin),
                ("password", password),
            ],
        )
    };
    assert_eq!(
        send("check", CONTROLLER_KEY, "", "")
            .header("sec-fetch-site", "cross-site")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = send("check", CONTROLLER_KEY, "", "").send().await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(response.headers()["x-unifork-fingerprint"], gateway.pin);
    let wrong_pin = Fingerprint::of(b"wrong certificate").to_string();
    let response = send("check", CONTROLLER_KEY, &wrong_pin, "")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("fingerprint is incorrect")
    );
    for (token, detail) in [
        ("unauthorized", "rejected the API key"),
        ("forbidden", "rejected the API key"),
        ("missing-api", "did not return the UniFi Network API"),
        ("invalid-json", "did not return the UniFi Network API"),
    ] {
        let response = send("check", token, &gateway.pin, "").send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert!(response.text().await.unwrap().contains(detail));
    }
    let file = dir.path().join("controller-setup.json");
    assert_eq!(
        send("check", CONTROLLER_KEY, &gateway.pin, "")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(!file.exists());
    for (size, status) in [
        (4097, StatusCode::BAD_REQUEST),
        (17 * 1024, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        assert_eq!(
            send("save", CONTROLLER_KEY, &gateway.pin, &"x".repeat(size))
                .send()
                .await
                .unwrap()
                .status(),
            status,
        );
    }
    assert_eq!(
        send("save", CONTROLLER_KEY, &gateway.pin, "short")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert!(!file.exists());
    assert_eq!(
        send("save", CONTROLLER_KEY, &gateway.pin, PASSWORD)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(!std::fs::read_to_string(file).unwrap().contains(PASSWORD));
    wait_for_application(&client, &url).await;
    let _cookie = login(&client, &url).await;
}
