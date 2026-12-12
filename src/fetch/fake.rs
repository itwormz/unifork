//! Scripted `Fetcher` for tests of the layers above.

use std::{collections::HashMap, net::IpAddr, sync::Mutex};

use super::{FetchError, Fetcher, Lookup};

type LookupResult = Result<(Vec<IpAddr>, u32), FetchError>;
type PinnedAnswer = Box<dyn Fn(&str, &[IpAddr]) -> Result<String, FetchError> + Send + Sync>;

#[derive(Default)]
pub struct FakeFetcher {
    lookups: Mutex<HashMap<String, LookupResult>>,
    lists: Mutex<HashMap<String, Result<String, FetchError>>>,
    /// The `servers` of every `resolve` call, in call order.
    servers: Mutex<Vec<Vec<IpAddr>>>,
    pinned: Mutex<Option<PinnedAnswer>>,
    /// `fetch_pinned` never answers.
    hang: std::sync::atomic::AtomicBool,
    /// How long every `resolve` call takes.
    resolve_delay: Mutex<std::time::Duration>,
    pinned_started: tokio::sync::Notify,
}

impl FakeFetcher {
    pub fn new() -> FakeFetcher {
        FakeFetcher::default()
    }

    pub fn set_lookup(&self, domain: &str, result: LookupResult) {
        self.lookups.lock().unwrap().insert(domain.into(), result);
    }

    pub fn set_list(&self, url: &str, result: Result<String, FetchError>) {
        self.lists.lock().unwrap().insert(url.into(), result);
    }

    /// Answers every `fetch_pinned` call from now on; it is called with the
    /// URL and the addresses, at the moment of the request.
    pub fn on_pinned(
        &self,
        answer: impl Fn(&str, &[IpAddr]) -> Result<String, FetchError> + Send + Sync + 'static,
    ) {
        *self.pinned.lock().unwrap() = Some(Box::new(answer));
    }

    /// Makes every `fetch_pinned` call wait forever.
    pub fn hang_pinned(&self) {
        self.hang.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Makes every `resolve` call take `delay` before it answers.
    pub fn delay_resolve(&self, delay: std::time::Duration) {
        *self.resolve_delay.lock().unwrap() = delay;
    }

    /// Waits for a pinned request to start.
    pub async fn wait_for_pinned_request(&self) {
        self.pinned_started.notified().await;
    }

    /// The resolvers each `resolve` call was given, oldest first.
    pub fn servers_used(&self) -> Vec<Vec<IpAddr>> {
        self.servers.lock().unwrap().clone()
    }
}

fn not_configured() -> FetchError {
    FetchError::Network("not configured".into())
}

impl Fetcher for FakeFetcher {
    async fn resolve(&self, domains: &[String], servers: &[IpAddr]) -> Vec<Lookup> {
        self.servers.lock().unwrap().push(servers.to_vec());
        let delay = *self.resolve_delay.lock().unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let known = self.lookups.lock().unwrap();
        domains
            .iter()
            .map(|domain| Lookup {
                domain: domain.clone(),
                result: known
                    .get(domain)
                    .cloned()
                    .unwrap_or_else(|| Err(not_configured())),
            })
            .collect()
    }

    async fn fetch_list(&self, url: &str) -> Result<String, FetchError> {
        let known = self.lists.lock().unwrap();
        known
            .get(url)
            .cloned()
            .unwrap_or_else(|| Err(not_configured()))
    }

    async fn fetch_pinned(&self, url: &str, addrs: &[IpAddr]) -> Result<String, FetchError> {
        self.pinned_started.notify_one();
        if self.hang.load(std::sync::atomic::Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        match &*self.pinned.lock().unwrap() {
            Some(answer) => answer(url, addrs),
            None => Err(not_configured()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchError, Fetcher};

    #[tokio::test]
    async fn fake_fetcher_returns_configured_answers() {
        let fake = FakeFetcher::new();
        fake.set_lookup(
            "a.example.com",
            Ok((vec!["192.0.2.1".parse().unwrap()], 300)),
        );
        fake.set_list("https://l.example.com/x", Ok("192.0.2.0/24".into()));
        let lookups = fake
            .resolve(&["a.example.com".into(), "b.example.com".into()], &[])
            .await;
        assert_eq!(lookups[0].domain, "a.example.com");
        assert_eq!(
            lookups[0].result,
            Ok((vec!["192.0.2.1".parse().unwrap()], 300))
        );
        assert!(lookups[1].result.is_err());
        assert_eq!(
            fake.fetch_list("https://l.example.com/x").await,
            Ok("192.0.2.0/24".into())
        );
        assert!(matches!(
            fake.fetch_list("https://other.example.com/").await,
            Err(FetchError::Network(_))
        ));
    }
}
