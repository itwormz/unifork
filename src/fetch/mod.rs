//! Network access for dynamic destinations: DNS resolution and list download.
//! Hidden behind `Fetcher` so the core can be tested without a network.

#[cfg(any(test, feature = "fake-driver"))]
pub mod fake;
mod net;

use std::{fmt, future::Future, net::IpAddr};

pub use net::{NetFetcher, check_list_url, public_address};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Timeout,
    Refused(String),
    BadResponse(String),
    TooLarge,
    Network(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Timeout => f.write_str("истекло время ожидания"),
            FetchError::Refused(why) => write!(f, "отклонено: {why}"),
            FetchError::BadResponse(why) => write!(f, "некорректный ответ: {why}"),
            FetchError::TooLarge => f.write_str("ответ слишком большой"),
            FetchError::Network(why) => write!(f, "сетевая ошибка: {why}"),
        }
    }
}

impl std::error::Error for FetchError {}

/// The answer for one domain: addresses and the smallest TTL in seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub domain: String,
    pub result: Result<(Vec<IpAddr>, u32), FetchError>,
}

pub trait Fetcher: Send + Sync + 'static {
    /// Resolves each domain through `servers` in order; an empty list means the system resolver.
    fn resolve(
        &self,
        domains: &[String],
        servers: &[IpAddr],
    ) -> impl Future<Output = Vec<Lookup>> + Send;

    /// Downloads a list as raw text; parsing is the model's job.
    fn fetch_list(&self, url: &str) -> impl Future<Output = Result<String, FetchError>> + Send;

    /// GETs an `https` URL whose host is reached only at `addrs`, without
    /// redirects, as text of at most 64 KiB, within 10 s.
    fn fetch_pinned(
        &self,
        url: &str,
        addrs: &[IpAddr],
    ) -> impl Future<Output = Result<String, FetchError>> + Send;
}
