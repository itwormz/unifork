//! Where the web server listens and whether it speaks HTTPS itself. By
//! default it does, with a self-signed certificate created on first start, so
//! a browser on the LAN needs no reverse proxy.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use rustls::{
    ServerConfig,
    pki_types::{
        CertificateDer, PrivateKeyDer,
        pem::{self, PemObject},
    },
};
use tokio::{net::TcpListener, sync::mpsc};
use tokio_rustls::{TlsAcceptor, server::TlsStream};

use super::Error;

const DEFAULT_BIND: &str = "0.0.0.0:4188";
const SELF_SIGNED_CERT: &str = "tls-cert.pem";
const SELF_SIGNED_KEY: &str = "tls-key.pem";
/// A client that stalls the handshake longer than this is dropped.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tls {
    /// Plain HTTP, for a reverse proxy that terminates TLS.
    Off,
    /// A certificate UniFork creates once and keeps in its data directory.
    SelfSigned,
    /// The administrator's own PEM certificate chain and key.
    Files { cert: PathBuf, key: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    bind: SocketAddr,
    tls: Tls,
}

impl Listen {
    /// Reads `UNIFORK_BIND`, `UNIFORK_TLS`, `UNIFORK_TLS_CERT` and `UNIFORK_TLS_KEY`.
    pub fn from_env() -> Result<Listen, Error> {
        let var = |name| {
            std::env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        Listen::new(
            var("UNIFORK_BIND").as_deref(),
            var("UNIFORK_TLS").as_deref(),
            var("UNIFORK_TLS_CERT"),
            var("UNIFORK_TLS_KEY"),
        )
    }

    fn new(
        bind: Option<&str>,
        tls: Option<&str>,
        cert: Option<String>,
        key: Option<String>,
    ) -> Result<Listen, Error> {
        let bind = bind
            .unwrap_or(DEFAULT_BIND)
            .parse()
            .map_err(|_| "UNIFORK_BIND must be an address and port, such as 0.0.0.0:4188")?;
        let tls = match (tls, cert, key) {
            (Some("off"), None, None) => Tls::Off,
            (Some("off"), _, _) => {
                return Err(
                    "UNIFORK_TLS=off does not use UNIFORK_TLS_CERT or UNIFORK_TLS_KEY".into(),
                );
            }
            (None | Some("on"), None, None) => Tls::SelfSigned,
            (None | Some("on"), Some(cert), Some(key)) => Tls::Files {
                cert: cert.into(),
                key: key.into(),
            },
            (None | Some("on"), _, _) => {
                return Err("set both UNIFORK_TLS_CERT and UNIFORK_TLS_KEY".into());
            }
            (Some(_), _, _) => return Err("UNIFORK_TLS must be on or off".into()),
        };
        Ok(Listen { bind, tls })
    }

    /// Browsers keep a `Secure` cookie only from HTTPS. Plain HTTP on a
    /// loopback listener is the one place it cannot be sniffed, so only there
    /// is the cookie sent without it, e.g. for development.
    pub fn secure_cookies(&self) -> bool {
        !(self.tls == Tls::Off && self.bind.ip().is_loopback())
    }

    pub fn uses_tls(&self) -> bool {
        self.tls != Tls::Off
    }

    /// The health endpoint as seen from the same host.
    pub fn health_url(&self) -> String {
        let mut address = self.bind;
        if address.ip().is_unspecified() {
            address.set_ip(match address.ip() {
                IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
            });
        }
        let scheme = if self.tls == Tls::Off {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{address}/healthz")
    }

    /// The TLS settings, creating the self-signed certificate in `data_dir`
    /// on first use; `None` for plain HTTP.
    pub fn server_config(&self, data_dir: &Path) -> Result<Option<Arc<ServerConfig>>, Error> {
        let (cert, key) = match &self.tls {
            Tls::Off => return Ok(None),
            Tls::Files { cert, key } => (cert.clone(), key.clone()),
            Tls::SelfSigned => {
                let paths = (
                    data_dir.join(SELF_SIGNED_CERT),
                    data_dir.join(SELF_SIGNED_KEY),
                );
                ensure_self_signed(&paths.0, &paths.1, self.bind.ip())?;
                paths
            }
        };
        let read = |path: &Path| {
            std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
        };
        let chain = CertificateDer::pem_slice_iter(&read(&cert)?)
            .collect::<Result<Vec<CertificateDer<'static>>, _>>()?;
        if chain.is_empty() {
            return Err(format!("{} contains no certificate", cert.display()).into());
        }
        let key = PrivateKeyDer::from_pem_slice(&read(&key)?).map_err(|error| match error {
            pem::Error::NoItemsFound => format!("{} contains no private key", key.display()),
            error => format!("cannot read {}: {error}", key.display()),
        })?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(chain, key)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Some(Arc::new(config)))
    }

    pub fn bind(&self) -> SocketAddr {
        self.bind
    }
}

/// Creates the certificate and key unless both exist. One without the other
/// means someone removed a file by hand, and replacing the survivor could
/// discard a certificate the administrator meant to keep.
fn ensure_self_signed(cert: &Path, key: &Path, bind: IpAddr) -> Result<(), Error> {
    match (cert.exists(), key.exists()) {
        (true, true) => return Ok(()),
        (false, false) => {}
        _ => {
            return Err(format!(
                "found only one of {} and {}; remove it to create a new certificate",
                cert.display(),
                key.display()
            )
            .into());
        }
    }
    let mut names = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    if let Ok(host) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let host = host.trim();
        if !host.is_empty() {
            names.push(host.to_owned());
        }
    }
    if !bind.is_unspecified() && !bind.is_loopback() {
        names.push(bind.to_string());
    }
    let generated = rcgen::generate_simple_self_signed(names)?;
    write_private(key, generated.signing_key.serialize_pem().as_bytes())?;
    std::fs::write(cert, generated.cert.pem())?;
    Ok(())
}

/// Writes a file only the service user can read.
pub(super) fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path)?.write_all(contents)
}

/// Accepts TCP connections and completes TLS handshakes concurrently, so one
/// slow client does not hold up the others.
pub struct TlsListener {
    ready: mpsc::Receiver<(TlsStream<tokio::net::TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

impl TlsListener {
    pub fn new(tcp: Arc<TcpListener>, config: Arc<ServerConfig>) -> io::Result<TlsListener> {
        let local = tcp.local_addr()?;
        let (sender, ready) = mpsc::channel(64);
        let acceptor = TlsAcceptor::from(config);
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = sender.closed() => break,
                    result = tcp.accept() => result,
                };
                let (stream, peer) = match accepted {
                    Ok(connection) => connection,
                    // Out of descriptors and the like: back off as axum does.
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let acceptor = acceptor.clone();
                let sender = sender.clone();
                tokio::spawn(async move {
                    if let Ok(Ok(stream)) =
                        tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await
                    {
                        let _ = sender.send((stream, peer)).await;
                    }
                });
            }
        });
        Ok(TlsListener { ready, local })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(connection) => connection,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(
        bind: Option<&str>,
        tls: Option<&str>,
        cert: Option<&str>,
        key: Option<&str>,
    ) -> Result<Listen, Error> {
        Listen::new(bind, tls, cert.map(Into::into), key.map(Into::into))
    }

    #[test]
    fn defaults_to_https_on_every_interface() {
        let listen = listen(None, None, None, None).unwrap();
        assert_eq!(listen.bind(), "0.0.0.0:4188".parse().unwrap());
        assert_eq!(listen.tls, Tls::SelfSigned);
        assert!(listen.secure_cookies());
        assert_eq!(listen.health_url(), "https://127.0.0.1:4188/healthz");
    }

    #[test]
    fn plain_http_drops_secure_cookies_only_on_loopback() {
        let local = listen(Some("127.0.0.1:4189"), Some("off"), None, None).unwrap();
        assert!(!local.secure_cookies());
        assert_eq!(local.health_url(), "http://127.0.0.1:4189/healthz");
        let proxied = listen(Some("0.0.0.0:4188"), Some("off"), None, None).unwrap();
        assert!(proxied.secure_cookies());
    }

    #[test]
    fn rejects_incomplete_or_contradictory_tls_settings() {
        assert!(listen(None, None, Some("/c.pem"), None).is_err());
        assert!(listen(None, None, None, Some("/k.pem")).is_err());
        assert!(listen(None, Some("off"), Some("/c.pem"), Some("/k.pem")).is_err());
        assert!(listen(None, Some("yes"), None, None).is_err());
        assert!(listen(Some("4188"), None, None, None).is_err());
        let files = listen(None, Some("on"), Some("/c.pem"), Some("/k.pem")).unwrap();
        assert_eq!(
            files.tls,
            Tls::Files {
                cert: "/c.pem".into(),
                key: "/k.pem".into()
            }
        );
    }

    #[test]
    fn self_signed_certificate_is_created_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let listen = listen(None, None, None, None).unwrap();
        assert!(listen.server_config(dir.path()).unwrap().is_some());
        let cert = std::fs::read(dir.path().join(SELF_SIGNED_CERT)).unwrap();
        listen.server_config(dir.path()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join(SELF_SIGNED_CERT)).unwrap(),
            cert
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(SELF_SIGNED_KEY))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_lone_certificate_file_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SELF_SIGNED_CERT), "kept").unwrap();
        let listen = listen(None, None, None, None).unwrap();
        assert!(listen.server_config(dir.path()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(SELF_SIGNED_CERT)).unwrap(),
            "kept"
        );
    }

    #[tokio::test]
    async fn serves_https_with_the_self_signed_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let listen = listen(Some("127.0.0.1:0"), None, None, None).unwrap();
        let config = listen.server_config(dir.path()).unwrap().unwrap();
        let tcp = TcpListener::bind(listen.bind()).await.unwrap();
        let listener = TlsListener::new(Arc::new(tcp), config).unwrap();
        let address = axum::serve::Listener::local_addr(&listener).unwrap();
        let app = axum::Router::new().route("/healthz", axum::routing::get(|| async { "ok" }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        // A stalled handshake must not keep the next client waiting.
        let _stalled = tokio::net::TcpStream::connect(address).await.unwrap();
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();
        let body = client
            .get(format!("https://{address}/healthz"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(body, "ok");
    }
}
