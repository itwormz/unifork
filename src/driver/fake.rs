//! In-memory `RouterDriver` for tests of the layers above the driver.

use std::{collections::HashMap, sync::Mutex};

use super::{
    Capabilities, DriverError, ExitKind, ExitStatus, NewVpn, RouterDriver, RouterExit, RouterInfo,
    RouterRule, RouterState, RuleOrder,
};
use crate::model::{ExitId, RuleId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FakeOp {
    Read,
    Create,
    Update,
    Delete,
    SetExit,
    CreateVpn,
    DeleteVpn,
}

struct Inner {
    state: RouterState,
    next_id: u64,
    /// Per-rule write counter; the revision is derived from it.
    writes: HashMap<RuleId, u64>,
    failures: HashMap<FakeOp, Vec<DriverError>>,
    /// The next create writes the rule, then fails with this.
    lost_create_reply: Option<DriverError>,
    /// Third-party changes that land right after the next `read_state`.
    after_read: Vec<Change>,
    /// The next VPN create adds two exits of that name.
    double_next_vpn: bool,
    /// How many times `read_state` was called.
    reads: usize,
    write_attempts: usize,
}

type Change = Box<dyn FnOnce(&mut Inner) + Send>;

pub struct FakeDriver {
    caps: Capabilities,
    info: Mutex<RouterInfo>,
    inner: Mutex<Inner>,
}

fn revision_for(id: &RuleId, n: u64) -> String {
    format!("{}@{n}", id.0)
}

impl FakeDriver {
    pub fn new(state: RouterState) -> FakeDriver {
        FakeDriver::with_capabilities(
            state,
            Capabilities {
                kill_switch: true,
                router_domains: true,
                rule_order: RuleOrder::Undocumented,
                max_addresses: 2048,
            },
        )
    }

    pub fn with_capabilities(mut state: RouterState, caps: Capabilities) -> FakeDriver {
        let mut writes = HashMap::new();
        for rule in &mut state.rules {
            if let Some(id) = &rule.id {
                writes.insert(id.clone(), 0);
                rule.revision = revision_for(id, 0);
            }
        }
        FakeDriver {
            caps,
            info: Mutex::new(RouterInfo {
                kind: "UniFi".into(),
                controller: "https://192.0.2.1".into(),
                site: "default".into(),
                auth: "token",
                ca_pinned: false,
            }),
            inner: Mutex::new(Inner {
                state,
                next_id: 1,
                writes,
                failures: HashMap::new(),
                lost_create_reply: None,
                after_read: Vec::new(),
                double_next_vpn: false,
                reads: 0,
                write_attempts: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes the next `create_vpn` add two exits with the same name.
    pub fn double_next_vpn(&self) {
        self.lock().double_next_vpn = true;
    }

    /// Replaces the connection details `info` reports.
    pub fn set_info(&self, info: RouterInfo) {
        *self.info.lock().unwrap_or_else(|e| e.into_inner()) = info;
    }

    /// Makes the next call of `op` fail with `err`, once; several calls queue.
    pub fn fail_next(&self, op: FakeOp, err: DriverError) {
        self.lock().failures.entry(op).or_default().push(err);
    }

    /// Makes the next `create_rule` write the rule and still fail with `err`,
    /// like a POST whose reply was lost.
    pub fn lose_next_create_reply(&self, err: DriverError) {
        self.lock().lost_create_reply = Some(err);
    }

    /// Simulates a third-party edit: mutates the stored rule and bumps its revision.
    pub fn external_edit(&self, id: &RuleId, f: impl FnOnce(&mut RouterRule)) {
        self.lock().edit(id, f);
    }

    /// Simulates a third-party delete of a rule.
    pub fn external_delete(&self, id: &RuleId) {
        self.lock().delete(id);
    }

    /// Like `external_edit`, but lands just after the next `read_state`
    /// returns: the caller then holds a stale revision.
    pub fn external_edit_after_next_read(
        &self,
        id: &RuleId,
        f: impl FnOnce(&mut RouterRule) + Send + 'static,
    ) {
        let id = id.clone();
        self.lock()
            .after_read
            .push(Box::new(move |g| g.edit(&id, f)));
    }

    /// Like `external_delete`, but lands just after the next `read_state`
    /// returns: the caller then holds a rule that is gone.
    pub fn external_delete_after_next_read(&self, id: &RuleId) {
        let id = id.clone();
        self.lock()
            .after_read
            .push(Box::new(move |g| g.delete(&id)));
    }

    /// Simulates the router reporting another status for an exit.
    pub fn set_exit_status(&self, id: &ExitId, status: ExitStatus) {
        if let Some(exit) = self.lock().state.exits.iter_mut().find(|e| &e.id == id) {
            exit.status = status;
        }
    }

    pub fn state(&self) -> RouterState {
        self.lock().state.clone()
    }

    /// How many times the router was read.
    pub fn read_count(&self) -> usize {
        self.lock().reads
    }

    pub fn write_attempts(&self) -> usize {
        self.lock().write_attempts
    }
}

impl Inner {
    fn take_failure(&mut self, op: FakeOp) -> Option<DriverError> {
        self.write_attempts += usize::from(op != FakeOp::Read);
        let queue = self.failures.get_mut(&op)?;
        (!queue.is_empty()).then(|| queue.remove(0))
    }

    fn edit(&mut self, id: &RuleId, f: impl FnOnce(&mut RouterRule)) {
        let rule = self
            .state
            .rules
            .iter_mut()
            .find(|r| r.id.as_ref() == Some(id))
            .expect("external_edit: unknown rule");
        f(rule);
        rule.id = Some(id.clone());
        let n = self.writes.entry(id.clone()).or_insert(0);
        *n += 1;
        rule.revision = revision_for(id, *n);
    }

    fn delete(&mut self, id: &RuleId) {
        self.state.rules.retain(|r| r.id.as_ref() != Some(id));
        self.writes.remove(id);
    }
}

fn not_found() -> DriverError {
    DriverError::Rejected("rule not found".into())
}

impl RouterDriver for FakeDriver {
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    fn info(&self) -> RouterInfo {
        self.info.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn controller_version(&self) -> Option<String> {
        Some("0.0.0-fake".into())
    }

    fn router_endpoint(&self) -> (String, u16) {
        ("192.0.2.1".into(), 443)
    }

    async fn read_state(&self) -> Result<RouterState, DriverError> {
        let mut g = self.lock();
        g.reads += 1;
        if let Some(err) = g.take_failure(FakeOp::Read) {
            return Err(err);
        }
        let state = g.state.clone();
        for change in std::mem::take(&mut g.after_read) {
            change(&mut g);
        }
        Ok(state)
    }

    async fn create_rule(&self, rule: &RouterRule) -> Result<RuleId, DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::Create) {
            return Err(err);
        }
        let id = RuleId(format!("fake-{}", g.next_id));
        g.next_id += 1;
        g.writes.insert(id.clone(), 0);
        let mut stored = rule.clone();
        stored.id = Some(id.clone());
        stored.revision = revision_for(&id, 0);
        g.state.rules.push(stored);
        match g.lost_create_reply.take() {
            Some(err) => Err(err),
            None => Ok(id),
        }
    }

    async fn update_rule(
        &self,
        id: &RuleId,
        rule: &RouterRule,
        expected_revision: &str,
    ) -> Result<(), DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::Update) {
            return Err(err);
        }
        let g = &mut *g;
        let slot = g
            .state
            .rules
            .iter_mut()
            .find(|r| r.id.as_ref() == Some(id))
            .ok_or_else(not_found)?;
        if slot.revision != expected_revision {
            return Err(DriverError::Conflict);
        }
        let n = g.writes.entry(id.clone()).or_insert(0);
        *n += 1;
        *slot = rule.clone();
        slot.id = Some(id.clone());
        slot.revision = revision_for(id, *n);
        Ok(())
    }

    async fn delete_rule(&self, id: &RuleId, expected_revision: &str) -> Result<(), DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::Delete) {
            return Err(err);
        }
        let pos = g
            .state
            .rules
            .iter()
            .position(|r| r.id.as_ref() == Some(id))
            .ok_or_else(not_found)?;
        if g.state.rules[pos].revision != expected_revision {
            return Err(DriverError::Conflict);
        }
        g.state.rules.remove(pos);
        g.writes.remove(id);
        Ok(())
    }

    async fn set_exit_enabled(&self, id: &ExitId, enabled: bool) -> Result<(), DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::SetExit) {
            return Err(err);
        }
        let exit = g
            .state
            .exits
            .iter_mut()
            .find(|e| &e.id == id)
            .ok_or_else(|| DriverError::Rejected("exit not found".into()))?;
        exit.enabled = enabled;
        Ok(())
    }

    async fn create_vpn(&self, vpn: &NewVpn) -> Result<(), DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::CreateVpn) {
            return Err(err);
        }
        let (name, kind) = match vpn {
            NewVpn::WireGuard { name, .. } => (name, ExitKind::WireGuard),
            NewVpn::OpenVpn { name, .. } => (name, ExitKind::OpenVpn),
        };
        let copies = 1 + usize::from(std::mem::take(&mut g.double_next_vpn));
        for _ in 0..copies {
            let id = ExitId(format!("fake-vpn-{}", g.next_id));
            g.next_id += 1;
            g.state.exits.push(RouterExit {
                id,
                name: name.clone(),
                kind: kind.clone(),
                enabled: true,
                status: ExitStatus::Connecting,
                addresses: Vec::new(),
                peer: None,
                server: None,
            });
        }
        Ok(())
    }

    async fn delete_vpn(&self, id: &ExitId) -> Result<(), DriverError> {
        let mut g = self.lock();
        if let Some(err) = g.take_failure(FakeOp::DeleteVpn) {
            return Err(err);
        }
        let pos = g
            .state
            .exits
            .iter()
            .position(|e| &e.id == id)
            .ok_or_else(|| DriverError::Rejected("exit not found".into()))?;
        if g.state.exits[pos].kind == ExitKind::Wan {
            return Err(DriverError::Unsupported("WAN cannot be deleted".into()));
        }
        g.state.exits.remove(pos);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::RuleTarget;
    use crate::model::{ExitId, Members};

    fn rule(name: &str) -> RouterRule {
        RouterRule {
            id: None,
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources: Members::All,
            target: RuleTarget::Everything,
            exit: ExitId("wan".into()),
            revision: String::new(),
        }
    }

    fn empty() -> FakeDriver {
        FakeDriver::new(RouterState {
            networks: vec![],
            clients: vec![],
            exits: vec![],
            rules: vec![],
        })
    }

    #[tokio::test]
    async fn create_assigns_id_and_read_back_sees_rule() {
        let d = empty();
        let id = d.create_rule(&rule("a")).await.unwrap();
        assert_eq!(id, RuleId("fake-1".into()));
        let st = d.read_state().await.unwrap();
        assert_eq!(st.rules.len(), 1);
        assert_eq!(st.rules[0].id, Some(id));
        assert!(!st.rules[0].revision.is_empty());
    }

    #[tokio::test]
    async fn update_with_stale_revision_is_conflict() {
        let d = empty();
        let id = d.create_rule(&rule("a")).await.unwrap();
        let old = d.state().rules[0].revision.clone();
        d.external_edit(&id, |r| r.enabled = false);
        let err = d.update_rule(&id, &rule("b"), &old).await.unwrap_err();
        assert_eq!(err, DriverError::Conflict);
        let fresh = d.state().rules[0].revision.clone();
        assert_ne!(fresh, old);
        d.update_rule(&id, &rule("b"), &fresh).await.unwrap();
        assert_eq!(d.state().rules[0].name, "b");
    }

    #[tokio::test]
    async fn edit_after_next_read_leaves_the_reader_stale() {
        let d = empty();
        let id = d.create_rule(&rule("a")).await.unwrap();
        d.external_edit_after_next_read(&id, |r| r.enabled = false);
        let seen = d.read_state().await.unwrap().rules[0].clone();
        assert!(seen.enabled);
        let err = d.update_rule(&id, &rule("b"), &seen.revision).await;
        assert_eq!(err.unwrap_err(), DriverError::Conflict);
        assert!(!d.state().rules[0].enabled);
    }

    #[tokio::test]
    async fn fail_next_injects_once() {
        let d = empty();
        d.fail_next(FakeOp::Create, DriverError::Unavailable("down".into()));
        assert_eq!(
            d.create_rule(&rule("a")).await.unwrap_err(),
            DriverError::Unavailable("down".into())
        );
        d.create_rule(&rule("a")).await.unwrap();
        assert_eq!(d.state().rules.len(), 1);
    }
}
