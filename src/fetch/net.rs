//! The real network: hickory DNS and a hardened HTTPS downloader.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

use hickory_resolver::{
    TokioResolver,
    config::{ConnectionConfig, NameServerConfig, ResolverConfig},
    net::{DnsError, NetError, NoRecords, runtime::TokioRuntimeProvider},
    proto::op::ResponseCode,
    system_conf::read_system_conf,
};
use reqwest::{Client, StatusCode, Url, header::LOCATION};

use super::{FetchError, Fetcher, Lookup};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_LINES: usize = 100_000;
const MAX_REDIRECTS: usize = 3;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const PINNED_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PINNED_BODY: usize = 64 * 1024;
const DNS_TIMEOUT: Duration = Duration::from_secs(2);
/// TTL reported when a name has no address records at all.
const NO_RECORDS_TTL: u32 = 3600;
const SNIFF_BYTES: usize = 512;

#[derive(Debug, Default, Clone, Copy)]
pub struct NetFetcher;

impl NetFetcher {
    pub fn new() -> NetFetcher {
        NetFetcher
    }
}

impl Fetcher for NetFetcher {
    async fn resolve(&self, domains: &[String], servers: &[IpAddr]) -> Vec<Lookup> {
        let configs = match name_servers(servers) {
            Ok(configs) => configs,
            Err(error) => return failed(domains, &error),
        };
        let mut resolvers = match resolvers(configs, DNS_TIMEOUT) {
            Ok(resolvers) => resolvers,
            Err(error) => return failed(domains, &error),
        };
        let mut lookups = Vec::with_capacity(domains.len());
        for domain in domains {
            let result = lookup_domain(&mut resolvers, domain).await;
            lookups.push(Lookup {
                domain: domain.clone(),
                result,
            });
        }
        lookups
    }

    async fn fetch_list(&self, url: &str) -> Result<String, FetchError> {
        tokio::time::timeout(DOWNLOAD_TIMEOUT, download(url))
            .await
            .map_err(|_| FetchError::Timeout)?
    }

    async fn fetch_pinned(&self, url: &str, addrs: &[IpAddr]) -> Result<String, FetchError> {
        tokio::time::timeout(PINNED_TIMEOUT, pinned(url, addrs))
            .await
            .map_err(|_| FetchError::Timeout)?
    }
}

fn failed(domains: &[String], error: &FetchError) -> Vec<Lookup> {
    domains
        .iter()
        .map(|domain| Lookup {
            domain: domain.clone(),
            result: Err(error.clone()),
        })
        .collect()
}

/// `servers` over UDP and TCP, or the system's name servers when it is empty.
fn name_servers(servers: &[IpAddr]) -> Result<Vec<NameServerConfig>, FetchError> {
    let configs = if servers.is_empty() {
        let (config, _) = read_system_conf()
            .map_err(|_| FetchError::Network("the system DNS is not configured".into()))?;
        config.name_servers().to_vec()
    } else {
        servers
            .iter()
            .map(|address| {
                let connections = vec![ConnectionConfig::udp(), ConnectionConfig::tcp()];
                NameServerConfig::new(*address, true, connections)
            })
            .collect()
    };
    if configs.is_empty() {
        return Err(FetchError::Network(
            "the system DNS is not configured".into(),
        ));
    }
    Ok(configs)
}

/// One resolver per name server, asked in turn. Hickory gives the servers of
/// one resolver a single `timeout` together, and a UDP query to one of them
/// waits as long: a silent first server would leave the next one unasked.
fn resolvers(
    configs: Vec<NameServerConfig>,
    timeout: Duration,
) -> Result<Vec<TokioResolver>, FetchError> {
    configs
        .into_iter()
        .map(|config| {
            let config = ResolverConfig::from_name_servers(vec![config]);
            let mut builder =
                TokioResolver::builder_with_config(config, TokioRuntimeProvider::default());
            let options = builder.options_mut();
            options.timeout = timeout;
            options.try_tcp_on_error = true;
            builder
                .build()
                .map_err(|_| FetchError::Network("the DNS resolver could not start".into()))
        })
        .collect()
}

fn valid_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// Asks the name servers in turn until one answers, for the IPv4 and the
/// IPv6 records apart: one server may answer one and fail the other. Servers
/// that answered neither go last for the names after, in the order they had.
async fn lookup_domain(
    resolvers: &mut [TokioResolver],
    domain: &str,
) -> Result<(Vec<IpAddr>, u32), FetchError> {
    let name = domain.trim_end_matches('.');
    if !valid_domain(name) {
        return Err(FetchError::Refused(format!("invalid name: {domain}")));
    }
    let fqdn = format!("{name}.");
    let (ipv4, ipv6) = tokio::join!(
        in_turn(resolvers, &fqdn, Family::V4),
        in_turn(resolvers, &fqdn, Family::V6),
    );
    let (ipv4, ipv6) = (ipv4?, ipv6?);
    let first = ipv4.answered_by.min(ipv6.answered_by);
    resolvers.rotate_left(first);
    let mut addresses = ipv4.addresses;
    addresses.extend(ipv6.addresses);
    let ttl = match (ipv4.valid_until, ipv6.valid_until) {
        (None, None) => NO_RECORDS_TTL,
        (a, b) => {
            let until = a.into_iter().chain(b).min().unwrap_or_else(Instant::now);
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            u32::try_from(left).unwrap_or(u32::MAX)
        }
    };
    Ok((addresses, ttl))
}

#[derive(Clone, Copy)]
enum Family {
    V4,
    V6,
}

/// The records of one family, as a server gave them.
struct Answer {
    addresses: Vec<IpAddr>,
    /// `None` when the name has no such records.
    valid_until: Option<Instant>,
    /// The place of the server that answered.
    answered_by: usize,
}

/// Asks the servers in turn for the records of `family` until one answers.
async fn in_turn(
    resolvers: &[TokioResolver],
    fqdn: &str,
    family: Family,
) -> Result<Answer, FetchError> {
    let mut last = NetError::NoConnections;
    for (tried, resolver) in resolvers.iter().enumerate() {
        let lookup = match family {
            Family::V4 => resolver
                .ipv4_lookup(fqdn)
                .await
                .map(|l| (l.valid_until(), l.answers().to_vec())),
            Family::V6 => resolver
                .ipv6_lookup(fqdn)
                .await
                .map(|l| (l.valid_until(), l.answers().to_vec())),
        };
        let answer = |addresses, valid_until| Answer {
            addresses,
            valid_until,
            answered_by: tried,
        };
        match lookup {
            Ok((until, records)) => {
                let addresses = records.iter().filter_map(|r| r.data.ip_addr()).collect();
                return Ok(answer(addresses, Some(until)));
            }
            Err(error) if no_address_records(&error) => return Ok(answer(Vec::new(), None)),
            Err(error) if unanswered(&error) => last = error,
            Err(error) => return Err(dns_error(&error)),
        }
    }
    Err(dns_error(&last))
}

/// The server gave no answer that tells about the name: another one may.
fn unanswered(error: &NetError) -> bool {
    error.is_transport_error()
        || matches!(
            error,
            NetError::Timeout | NetError::Dns(DnsError::ResponseCode(ResponseCode::ServFail))
        )
}

fn dns_error(error: &NetError) -> FetchError {
    if matches!(error, NetError::Timeout) {
        FetchError::Timeout
    } else {
        FetchError::Network("DNS query failed".into())
    }
}

/// The name exists but has no records of the asked type.
fn no_address_records(error: &NetError) -> bool {
    matches!(
        error,
        NetError::Dns(DnsError::NoRecordsFound(NoRecords {
            response_code: ResponseCode::NoError,
            ..
        }))
    )
}

/// A list URL is HTTPS on port 443 with a public DNS name and no credentials,
/// query or fragment.
pub fn check_list_url(url: &str) -> Result<Url, FetchError> {
    let url =
        Url::parse(url.trim()).map_err(|_| FetchError::Refused("invalid list address".into()))?;
    match url.host() {
        Some(url::Host::Domain(host)) if host.contains('.') => {}
        _ => {
            return Err(FetchError::Refused(
                "the list address must name a public DNS host".into(),
            ));
        }
    }
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(FetchError::Refused(
            "list address: HTTPS on port 443 only, without credentials, query or fragment".into(),
        ));
    }
    Ok(url)
}

async fn download(url: &str) -> Result<String, FetchError> {
    let mut url = check_list_url(url)?;
    let mut redirects = 0;
    loop {
        let response = request(&url).await?;
        let status = response.status();
        if status.is_redirection() {
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(FetchError::Refused("too many redirects".into()));
            }
            let target = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| url.join(value).ok())
                .ok_or_else(|| FetchError::BadResponse("invalid redirect".into()))?;
            url = check_list_url(target.as_str())?;
            continue;
        }
        return list_text(body(response, MAX_BODY).await?);
    }
}

/// The body of a `200 OK` answer, refused past `limit` bytes.
async fn body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, FetchError> {
    let status = response.status();
    if status != StatusCode::OK {
        return Err(FetchError::BadResponse(format!("HTTP {status}")));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if bytes.len() + chunk.len() > limit {
            return Err(FetchError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// One GET of an `https` URL with its host pinned to `addrs`, no redirects.
async fn pinned(url: &str, addrs: &[IpAddr]) -> Result<String, FetchError> {
    let url = Url::parse(url).map_err(|_| FetchError::Refused("invalid address".into()))?;
    let host = match url.host() {
        Some(url::Host::Domain(host)) if url.scheme() == "https" && !addrs.is_empty() => host,
        _ => {
            return Err(FetchError::Refused(
                "HTTPS to a DNS name with the given addresses only".into(),
            ));
        }
    };
    // Port 0: the URL's own port is used.
    let sockets: Vec<SocketAddr> = addrs.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
    let response = Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &sockets)
        .build()
        .map_err(|_| FetchError::Network("could not set up the HTTPS client".into()))?
        .get(url.clone())
        .send()
        .await
        .map_err(network_error)?;
    String::from_utf8(body(response, MAX_PINNED_BODY).await?)
        .map_err(|_| FetchError::BadResponse("the response is not UTF-8".into()))
}

/// One GET with the socket pinned to addresses that were checked to be public.
async fn request(url: &Url) -> Result<reqwest::Response, FetchError> {
    let host = url.host_str().unwrap_or_default();
    let sockets: Vec<_> = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| FetchError::Network("the list host did not resolve".into()))?
        .collect();
    if sockets.is_empty() || sockets.iter().any(|socket| !public_address(socket.ip())) {
        return Err(FetchError::Refused(
            "the list host must point to public addresses only".into(),
        ));
    }
    Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &sockets)
        .build()
        .map_err(|_| FetchError::Network("could not set up the HTTPS client".into()))?
        .get(url.clone())
        .send()
        .await
        .map_err(network_error)
}

fn network_error(error: reqwest::Error) -> FetchError {
    if error.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Network("the list download failed".into())
    }
}

fn list_text(bytes: Vec<u8>) -> Result<String, FetchError> {
    let text = String::from_utf8(bytes)
        .map_err(|_| FetchError::BadResponse("the list must be UTF-8".into()))?;
    let head = &text.as_bytes()[..text.len().min(SNIFF_BYTES)];
    let looks_like_html = head
        .windows(5)
        .any(|window| window.eq_ignore_ascii_case(b"<html"))
        || head
            .windows(9)
            .any(|window| window.eq_ignore_ascii_case(b"<!doctype"));
    if looks_like_html {
        return Err(FetchError::BadResponse(
            "got an HTML page instead of a list".into(),
        ));
    }
    if text.lines().count() > MAX_LINES {
        return Err(FetchError::TooLarge);
    }
    Ok(text)
}

pub fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(matches!(a, 0 | 10 | 127 | 224..=255)
                || a == 100 && (64..=127).contains(&b)
                || a == 169 && b == 254
                || a == 172 && (16..=31).contains(&b)
                || a == 192 && (b == 168 || b == 0 && c <= 2 || b == 88 && c == 99)
                || a == 198 && (b == 18 || b == 19 || b == 51 && c == 100)
                || a == 203 && b == 0 && c == 113
                || ip == Ipv4Addr::BROADCAST)
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Exclude transition and special-use ranges inside global unicast.
            (0x2000..=0x3fff).contains(&a)
                && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8) || a == 0x2002 || a == 0x3fff)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use hickory_resolver::proto::{
        op::Message,
        rr::{
            RData, Record, RecordType,
            rdata::{A, AAAA},
        },
    };
    use std::net::Ipv6Addr;

    use tokio::net::UdpSocket;

    use super::*;

    fn udp_server(address: SocketAddr) -> NameServerConfig {
        let mut udp = ConnectionConfig::udp();
        udp.port = address.port();
        NameServerConfig::new(address.ip(), true, vec![udp])
    }

    /// A name server on a local port that answers every A query with `ip`
    /// and any other with no records.
    async fn answering(ip: Ipv4Addr) -> NameServerConfig {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let config = udp_server(socket.local_addr().unwrap());
        tokio::spawn(async move {
            let mut buffer = [0; 512];
            loop {
                let (len, from) = socket.recv_from(&mut buffer).await.unwrap();
                let query = Message::from_vec(&buffer[..len]).unwrap();
                let mut response = query.clone().into_response();
                response.metadata.recursion_available = true;
                for asked in query
                    .queries
                    .iter()
                    .filter(|q| q.query_type() == RecordType::A)
                {
                    let record = Record::from_rdata(asked.name().clone(), 300, RData::A(A(ip)));
                    response.add_answer(record);
                }
                let bytes = response.to_vec().unwrap();
                socket.send_to(&bytes, from).await.unwrap();
            }
        });
        config
    }

    /// A name server on a local port that never answers; counts the queries.
    async fn silent() -> (NameServerConfig, Arc<AtomicUsize>) {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let config = udp_server(socket.local_addr().unwrap());
        let queries = Arc::new(AtomicUsize::new(0));
        let counter = queries.clone();
        tokio::spawn(async move {
            let mut buffer = [0; 512];
            while socket.recv_from(&mut buffer).await.is_ok() {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        });
        (config, queries)
    }

    /// A name server on a local port that answers A queries with `a` and
    /// AAAA queries with `aaaa`, and fails the queries it has no answer for.
    async fn half(a: Option<Ipv4Addr>, aaaa: Option<Ipv6Addr>) -> NameServerConfig {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let config = udp_server(socket.local_addr().unwrap());
        tokio::spawn(async move {
            let mut buffer = [0; 512];
            loop {
                let (len, from) = socket.recv_from(&mut buffer).await.unwrap();
                let query = Message::from_vec(&buffer[..len]).unwrap();
                let mut response = query.clone().into_response();
                response.metadata.recursion_available = true;
                for asked in &query.queries {
                    let data = match asked.query_type() {
                        RecordType::A => a.map(|ip| RData::A(A(ip))),
                        RecordType::AAAA => aaaa.map(|ip| RData::AAAA(AAAA(ip))),
                        _ => None,
                    };
                    match data {
                        Some(data) => {
                            response.add_answer(Record::from_rdata(
                                asked.name().clone(),
                                300,
                                data,
                            ));
                        }
                        None => response.metadata.response_code = ResponseCode::ServFail,
                    }
                }
                let bytes = response.to_vec().unwrap();
                socket.send_to(&bytes, from).await.unwrap();
            }
        });
        config
    }

    #[tokio::test]
    async fn each_family_takes_the_server_that_answers_it() {
        let v4 = Ipv4Addr::new(192, 0, 2, 1);
        let v6: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let only_v4 = half(Some(v4), None).await;
        let only_v6 = half(None, Some(v6)).await;
        let timeout = Duration::from_millis(200);
        let mut resolvers = resolvers(vec![only_v4, only_v6], timeout).unwrap();

        let (addresses, _) = lookup_domain(&mut resolvers, "a.example.com")
            .await
            .unwrap();

        assert_eq!(addresses, [IpAddr::from(v4), IpAddr::from(v6)]);
    }

    #[tokio::test]
    async fn a_silent_first_name_server_leaves_the_next_one_asked_and_goes_last() {
        let (silent, queries) = silent().await;
        let answering = answering(Ipv4Addr::new(192, 0, 2, 1)).await;
        let timeout = Duration::from_millis(200);
        let mut resolvers = resolvers(vec![silent, answering], timeout).unwrap();

        let (addresses, _) = lookup_domain(&mut resolvers, "a.example.com")
            .await
            .unwrap();

        assert_eq!(addresses, [IpAddr::from([192, 0, 2, 1])]);
        let asked = queries.load(Ordering::SeqCst);
        assert!(asked > 0, "the first server was asked first");
        let (addresses, _) = lookup_domain(&mut resolvers, "b.example.com")
            .await
            .unwrap();
        assert_eq!(addresses, [IpAddr::from([192, 0, 2, 1])]);
        assert_eq!(
            queries.load(Ordering::SeqCst),
            asked,
            "the silent one went last"
        );
    }

    #[test]
    fn list_url_rules() {
        for url in [
            "http://lists.example.com/a.txt",
            "https://lists.example.com:8443/a.txt",
            "https://user@lists.example.com/a.txt",
            "https://lists.example.com/a.txt?q=1",
            "https://lists.example.com/a.txt#f",
            "https://192.0.2.1/a.txt",
            "https://[2001:db8::1]/a.txt",
        ] {
            assert!(check_list_url(url).is_err(), "{url}");
        }
        assert!(check_list_url("https://lists.example.com/a.txt").is_ok());
    }

    #[test]
    fn list_text_table() {
        let many = |lines: usize| "a.example.com\n".repeat(lines).into_bytes();
        assert_eq!(
            list_text(b"a.example.com\n".to_vec()).unwrap(),
            "a.example.com\n"
        );
        assert!(matches!(
            list_text(vec![0xff, 0xfe]),
            Err(FetchError::BadResponse(_))
        ));
        for page in ["<HTML><body>", "\n<!DOCTYPE html>"] {
            assert!(
                matches!(list_text(page.into()), Err(FetchError::BadResponse(_))),
                "{page}"
            );
        }
        let late = format!("{}<html>", "a".repeat(SNIFF_BYTES));
        assert!(
            list_text(late.into_bytes()).is_ok(),
            "html after the sniffed head"
        );
        assert!(list_text(many(MAX_LINES)).is_ok());
        assert!(matches!(
            list_text(many(MAX_LINES + 1)),
            Err(FetchError::TooLarge)
        ));
    }

    #[tokio::test]
    async fn pinned_fetch_is_https_only() {
        let addrs = ["192.0.2.10".parse().unwrap()];
        for url in ["http://ifconfig.example.com/json", "not a url"] {
            let result = NetFetcher.fetch_pinned(url, &addrs).await;
            assert!(matches!(result, Err(FetchError::Refused(_))), "{url}");
        }
    }

    #[test]
    fn public_address_table() {
        for address in [
            "127.0.0.1",
            "10.0.0.1",
            "100.64.0.1",
            "169.254.169.254",
            "::ffff:8.8.8.8",
            "2002::1",
            "fc00::1",
        ] {
            assert!(!public_address(address.parse().unwrap()), "{address}");
        }
        assert!(public_address("8.8.8.8".parse().unwrap()));
    }
}
