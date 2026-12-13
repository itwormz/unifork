use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

use super::StoreError;
use crate::model::{
    AddressEntry, AddressValue, Destination, DestinationId, Dropped, Event, ExitId, ExitIpInfo,
    Group, GroupId, Level, Mac, Members, ModelError, NewResolution, Ports, RefreshStatus,
    Resolution, ResolutionId, ResolutionStatus, RuleId, Timestamp, validate_name,
};

/// How many journal entries are kept.
const EVENTS_KEPT: i64 = 1000;

/// Setting key of the device UniFork runs on.
const SELF_DEVICE: &str = "self_device";
/// Prefix of the keys that mark an exit as waiting for its one IP check.
const PENDING_IP_CHECK: &str = "pending_ip_check:";

/// An entity as stored: the applied value plus a pending draft over it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stored<T> {
    pub applied: Option<T>,
    pub draft: Option<Draft<T>>,
}

impl<T> Stored<T> {
    /// The value in effect once drafts are applied; `None` when deleted.
    pub fn effective(&self) -> Option<&T> {
        match &self.draft {
            Some(Draft::Upsert(value)) => Some(value),
            Some(Draft::Delete) => None,
            None => self.applied.as_ref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Draft<T> {
    Upsert(T),
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Entity {
    Group(GroupId),
    Destination(DestinationId),
}

impl Entity {
    fn table(self) -> &'static str {
        match self {
            Entity::Group(_) => Group::TABLE,
            Entity::Destination(_) => Destination::TABLE,
        }
    }

    fn id(self) -> i64 {
        match self {
            Entity::Group(GroupId(id)) | Entity::Destination(DestinationId(id)) => id,
        }
    }

    fn has_addresses(self) -> bool {
        matches!(self, Entity::Destination(_))
    }

    /// The journal's object id: `group:3` or `destination:5`.
    pub fn object_id(self) -> String {
        match self {
            Entity::Group(GroupId(id)) => format!("group:{id}"),
            Entity::Destination(DestinationId(id)) => format!("destination:{id}"),
        }
    }
}

/// A model type kept in a draft-capable table as JSON.
trait Row: Clone + PartialEq + Serialize + DeserializeOwned {
    const TABLE: &'static str;
    fn set_id(&mut self, id: i64);
    /// Re-checks the invariants serde does not enforce.
    fn check(&self) -> Result<(), ModelError>;
}

impl Row for Group {
    const TABLE: &'static str = "groups";

    fn set_id(&mut self, id: i64) {
        self.id = GroupId(id);
    }

    fn check(&self) -> Result<(), ModelError> {
        validate_name(&self.name)?;
        check_members(&self.members)
    }
}

impl Row for Destination {
    const TABLE: &'static str = "destinations";

    fn set_id(&mut self, id: i64) {
        self.id = DestinationId(id);
    }

    fn check(&self) -> Result<(), ModelError> {
        validate_name(&self.name)?;
        if Ports::new(self.ports.specs().to_vec())? != self.ports {
            return Err(ModelError::new("invalid ports"));
        }
        Ok(())
    }
}

fn check_members(members: &Members) -> Result<(), ModelError> {
    if let Members::Some { networks, devices } = members {
        if networks.is_empty() && devices.is_empty() {
            return Err(ModelError::new("group has no members"));
        }
        for mac in devices {
            if crate::model::Mac::parse(mac.as_str())? != *mac {
                return Err(ModelError::new("MAC address is not normalized"));
            }
        }
    }
    Ok(())
}

fn corrupt(what: &str, e: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(format!("{what}: {e}"))
}

fn decode<T: Row>(json: &str, id: i64) -> Result<T, StoreError> {
    let mut value: T = serde_json::from_str(json).map_err(|e| corrupt(T::TABLE, e))?;
    value.set_id(id);
    value.check().map_err(|e| corrupt(T::TABLE, e))?;
    Ok(value)
}

/// Typed access to the tables. Wraps a connection or an open transaction.
pub struct Repo<'a> {
    conn: &'a Connection,
}

impl<'a> Repo<'a> {
    pub(super) fn new(conn: &'a Connection) -> Repo<'a> {
        Repo { conn }
    }

    pub fn groups(&self) -> Result<Vec<Stored<Group>>, StoreError> {
        self.list()
    }

    pub fn destinations(&self) -> Result<Vec<Stored<Destination>>, StoreError> {
        self.list()
    }

    /// Makes journal writes fail, or work again, as a full disk would.
    #[cfg(test)]
    pub(crate) fn fail_journal(&self, fail: bool) -> Result<(), StoreError> {
        self.conn.execute_batch(if fail {
            "CREATE TEMP TRIGGER fail_journal BEFORE INSERT ON events \
             BEGIN SELECT RAISE(FAIL, 'journal unavailable'); END;"
        } else {
            "DROP TRIGGER fail_journal;"
        })?;
        Ok(())
    }

    /// Makes saving which version a rule holds fail, or work again.
    #[cfg(test)]
    pub(crate) fn fail_synced(&self, fail: bool) -> Result<(), StoreError> {
        self.conn.execute_batch(if fail {
            "CREATE TEMP TRIGGER fail_synced BEFORE UPDATE OF synced_resolution ON destinations \
             BEGIN SELECT RAISE(FAIL, 'disk full'); END;"
        } else {
            "DROP TRIGGER fail_synced;"
        })?;
        Ok(())
    }

    pub fn is_empty(&self) -> Result<bool, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM groups) + (SELECT COUNT(*) FROM destinations)",
            [],
            |row| row.get(0),
        )?;
        Ok(count == 0)
    }

    fn list<T: Row>(&self) -> Result<Vec<Stored<T>>, StoreError> {
        let sql = format!(
            "SELECT id, applied_json, draft_json, draft_deleted FROM {} ORDER BY id",
            T::TABLE
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, bool>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, applied, draft, deleted) = row?;
            let applied = applied.map(|json| decode::<T>(&json, id)).transpose()?;
            let draft = if deleted {
                Some(Draft::Delete)
            } else {
                draft
                    .map(|json| decode::<T>(&json, id).map(Draft::Upsert))
                    .transpose()?
            };
            out.push(Stored { applied, draft });
        }
        Ok(out)
    }

    pub fn save_group_draft(
        &self,
        id: Option<GroupId>,
        name: String,
        members: Members,
    ) -> Result<GroupId, StoreError> {
        let name = validate_name(&name).map_err(|e| StoreError::Invalid(e.to_string()))?;
        let group = Group {
            id: GroupId(0),
            name,
            members,
        };
        let id = self.save_draft(id.map(|id| id.0), group.clone())?;
        self.drop_draft_if_unchanged(Entity::Group(GroupId(id)), group, true)?;
        Ok(GroupId(id))
    }

    /// Saves the destination draft together with its draft address list.
    pub fn save_destination_draft(
        &self,
        id: Option<DestinationId>,
        mut d: Destination,
        addresses: Vec<AddressEntry>,
    ) -> Result<DestinationId, StoreError> {
        d.name = validate_name(&d.name).map_err(|e| StoreError::Invalid(e.to_string()))?;
        for entry in &addresses {
            check_address(&entry.value).map_err(|e| StoreError::Invalid(e.to_string()))?;
        }
        let id = self.save_draft(id.map(|id| id.0), d.clone())?;
        self.replace_addresses(id, &addresses, true)?;
        self.conn.execute(
            "UPDATE destinations SET draft_addresses = 1 WHERE id = ?1",
            [id],
        )?;
        let id = DestinationId(id);
        self.drop_destination_draft_if_unchanged(id, d)?;
        Ok(id)
    }

    /// Takes what the router carries as the destination's applied state, with
    /// its applied address list when given. A draft over it stays as it is.
    pub fn adopt_destination(
        &self,
        mut d: Destination,
        addresses: Option<&[AddressEntry]>,
    ) -> Result<(), StoreError> {
        d.name = validate_name(&d.name).map_err(|e| StoreError::Invalid(e.to_string()))?;
        d.check().map_err(|e| StoreError::Invalid(e.to_string()))?;
        let id = d.id.0;
        self.require(Destination::TABLE, id)?;
        let json = serde_json::to_string(&d).map_err(|e| corrupt(Destination::TABLE, e))?;
        self.conn.execute(
            "UPDATE destinations SET applied_json = ?1 WHERE id = ?2",
            params![json, id],
        )?;
        if let Some(addresses) = addresses {
            for entry in addresses {
                check_address(&entry.value).map_err(|e| StoreError::Invalid(e.to_string()))?;
            }
            self.replace_addresses(id, addresses, false)?;
        }
        Ok(())
    }

    fn replace_addresses(
        &self,
        id: i64,
        addresses: &[AddressEntry],
        draft: bool,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM address_entries WHERE destination_id = ?1 AND draft = ?2",
            params![id, draft],
        )?;
        for entry in addresses {
            self.conn.execute(
                "INSERT OR REPLACE INTO address_entries
                 (destination_id, value, origin_json, comment, first_seen, last_confirmed,
                  watch_domain, draft)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    entry.value.to_string(),
                    serde_json::to_string(&entry.origin).map_err(|e| corrupt("origin", e))?,
                    entry.comment,
                    entry.first_seen,
                    entry.last_confirmed,
                    entry.watch_domain,
                    draft,
                ],
            )?;
        }
        Ok(())
    }

    /// Replaces the destination's routing (groups, exits, switches) in its draft, laid over
    /// the effective value; name, kind and addresses stay as they are.
    pub fn save_routing(
        &self,
        id: DestinationId,
        groups: BTreeSet<GroupId>,
        exits: Vec<ExitId>,
        enabled: bool,
        kill_switch: bool,
    ) -> Result<(), StoreError> {
        let mut d = self
            .destinations()?
            .into_iter()
            .find_map(|s| s.effective().filter(|d| d.id == id).cloned())
            .ok_or_else(|| StoreError::NotFound(format!("destinations #{}", id.0)))?;
        if d.read_only.is_some() {
            return Err(StoreError::Invalid(
                "this router rule is shown but not edited by UniFork".into(),
            ));
        }
        d.groups = groups;
        d.exits = exits;
        d.enabled = enabled;
        d.kill_switch = kill_switch;
        self.save_draft(Some(id.0), d.clone())?;
        self.drop_destination_draft_if_unchanged(id, d)
    }

    /// M8 for destinations: the addresses must match too, as a set by value.
    fn drop_destination_draft_if_unchanged(
        &self,
        id: DestinationId,
        d: Destination,
    ) -> Result<(), StoreError> {
        let has_draft_addresses = self
            .destination_column::<bool>("draft_addresses", id)?
            .unwrap_or(false);
        let same_addresses = !has_draft_addresses
            || by_value(self.address_rows(id, true)?) == by_value(self.address_rows(id, false)?);
        self.drop_draft_if_unchanged(Entity::Destination(id), d, same_addresses)
    }

    /// A saved value equal to the applied one is not a change: the draft goes away.
    /// `same_extras` says whether what hangs off the row (addresses) matches too.
    /// A row that was never applied keeps its draft.
    fn drop_draft_if_unchanged<T: Row>(
        &self,
        e: Entity,
        mut value: T,
        same_extras: bool,
    ) -> Result<(), StoreError> {
        let Some(Some(json)) = self.applied_json_opt(e)? else {
            return Ok(());
        };
        value.set_id(e.id());
        if same_extras && decode::<T>(&json, e.id())? == value {
            self.drop_draft(e)?;
        }
        Ok(())
    }

    fn save_draft<T: Row>(&self, id: Option<i64>, mut value: T) -> Result<i64, StoreError> {
        value
            .check()
            .map_err(|e| StoreError::Invalid(e.to_string()))?;
        let id = match id {
            Some(id) => {
                self.require(T::TABLE, id)?;
                id
            }
            None => {
                self.conn.execute(
                    &format!("INSERT INTO {} (draft_json) VALUES ('{{}}')", T::TABLE),
                    [],
                )?;
                self.conn.last_insert_rowid()
            }
        };
        value.set_id(id);
        let json = serde_json::to_string(&value).map_err(|e| corrupt(T::TABLE, e))?;
        self.conn.execute(
            &format!(
                "UPDATE {} SET draft_json = ?1, draft_deleted = 0 WHERE id = ?2",
                T::TABLE
            ),
            params![json, id],
        )?;
        Ok(id)
    }

    fn require(&self, table: &str, id: i64) -> Result<(), StoreError> {
        let found = self
            .conn
            .query_row(
                &format!("SELECT 1 FROM {table} WHERE id = ?1"),
                [id],
                |_| Ok(()),
            )
            .optional()?;
        found.ok_or_else(|| StoreError::NotFound(format!("{table} #{id}")))
    }

    /// Marks an applied entity for deletion; an entity that was never applied is removed.
    pub fn mark_deleted(&self, e: Entity) -> Result<(), StoreError> {
        let (table, id) = (e.table(), e.id());
        let applied = self.applied_json(e)?;
        if applied.is_none() {
            return self.remove(e);
        }
        self.conn.execute(
            &format!("UPDATE {table} SET draft_json = NULL, draft_deleted = 1 WHERE id = ?1"),
            [id],
        )?;
        self.drop_draft_addresses(e)
    }

    /// Reverts one entity's draft, including its draft address list.
    pub fn drop_draft(&self, e: Entity) -> Result<(), StoreError> {
        let (table, id) = (e.table(), e.id());
        match self.applied_json_opt(e)? {
            None => return Ok(()),
            Some(None) => return self.remove(e),
            Some(Some(_)) => {}
        }
        self.conn.execute(
            &format!("UPDATE {table} SET draft_json = NULL, draft_deleted = 0 WHERE id = ?1"),
            [id],
        )?;
        self.drop_draft_addresses(e)
    }

    /// Makes the entity's draft the applied state.
    pub fn promote(&self, e: Entity) -> Result<(), StoreError> {
        let (table, id) = (e.table(), e.id());
        self.require(table, id)?;
        let deleted: bool = self.conn.query_row(
            &format!("SELECT draft_deleted FROM {table} WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )?;
        if deleted {
            return self.remove(e);
        }
        self.conn.execute(
            &format!(
                "UPDATE {table} SET applied_json = draft_json, draft_json = NULL
                 WHERE id = ?1 AND draft_json IS NOT NULL"
            ),
            [id],
        )?;
        if let Entity::Destination(_) = e {
            let has_draft: bool = self.conn.query_row(
                "SELECT draft_addresses FROM destinations WHERE id = ?1",
                [id],
                |row| row.get(0),
            )?;
            if has_draft {
                self.conn.execute(
                    "DELETE FROM address_entries WHERE destination_id = ?1 AND draft = 0",
                    [id],
                )?;
                self.conn.execute(
                    "UPDATE address_entries SET draft = 0 WHERE destination_id = ?1 AND draft = 1",
                    [id],
                )?;
                self.conn.execute(
                    "UPDATE destinations SET draft_addresses = 0 WHERE id = ?1",
                    [id],
                )?;
            }
        }
        Ok(())
    }

    pub fn discard_all_drafts(&self) -> Result<(), StoreError> {
        for table in [Group::TABLE, Destination::TABLE] {
            self.conn.execute(
                &format!("DELETE FROM {table} WHERE applied_json IS NULL"),
                [],
            )?;
            self.conn.execute(
                &format!("UPDATE {table} SET draft_json = NULL, draft_deleted = 0"),
                [],
            )?;
        }
        self.conn.execute(
            "DELETE FROM address_entries WHERE draft = 1
             OR destination_id NOT IN (SELECT id FROM destinations)",
            [],
        )?;
        for table in ["resolutions", "refresh_status"] {
            self.conn.execute(
                &format!(
                    "DELETE FROM {table} WHERE destination_id NOT IN (SELECT id FROM destinations)"
                ),
                [],
            )?;
        }
        self.conn
            .execute("UPDATE destinations SET draft_addresses = 0", [])?;
        Ok(())
    }

    /// `Some(None)` is a row that was never applied; `None` means no such row.
    fn applied_json_opt(&self, e: Entity) -> Result<Option<Option<String>>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT applied_json FROM {} WHERE id = ?1", e.table()),
                [e.id()],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?)
    }

    fn applied_json(&self, e: Entity) -> Result<Option<String>, StoreError> {
        self.applied_json_opt(e)?
            .ok_or_else(|| StoreError::NotFound(format!("{} #{}", e.table(), e.id())))
    }

    /// Deletes the row and everything hanging off it. Ids are never reused (AUTOINCREMENT).
    fn remove(&self, e: Entity) -> Result<(), StoreError> {
        self.conn.execute(
            &format!("DELETE FROM {} WHERE id = ?1", e.table()),
            [e.id()],
        )?;
        if e.has_addresses() {
            for table in ["address_entries", "resolutions", "refresh_status"] {
                self.conn.execute(
                    &format!("DELETE FROM {table} WHERE destination_id = ?1"),
                    [e.id()],
                )?;
            }
        }
        Ok(())
    }

    fn drop_draft_addresses(&self, e: Entity) -> Result<(), StoreError> {
        if e.has_addresses() {
            self.conn.execute(
                "DELETE FROM address_entries WHERE destination_id = ?1 AND draft = 1",
                [e.id()],
            )?;
            self.conn.execute(
                "UPDATE destinations SET draft_addresses = 0 WHERE id = ?1",
                [e.id()],
            )?;
        }
        Ok(())
    }

    /// Effective address list: the draft list when one exists, else the applied one.
    pub fn addresses(&self, id: DestinationId) -> Result<Vec<AddressEntry>, StoreError> {
        let has_draft = self
            .conn
            .query_row(
                "SELECT draft_addresses FROM destinations WHERE id = ?1",
                [id.0],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false);
        self.address_rows(id, has_draft)
    }

    pub fn applied_addresses(&self, id: DestinationId) -> Result<Vec<AddressEntry>, StoreError> {
        self.address_rows(id, false)
    }

    fn address_rows(
        &self,
        id: DestinationId,
        draft: bool,
    ) -> Result<Vec<AddressEntry>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT value, origin_json, comment, first_seen, last_confirmed, watch_domain
             FROM address_entries WHERE destination_id = ?1 AND draft = ?2 ORDER BY rowid",
        )?;
        let rows = stmt.query_map(params![id.0, draft], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (value, origin, comment, first_seen, last_confirmed, watch_domain) = row?;
            let value = AddressValue::parse(&value).map_err(|e| corrupt("address", e))?;
            let origin = serde_json::from_str(&origin).map_err(|e| corrupt("address origin", e))?;
            out.push(AddressEntry {
                value,
                origin,
                comment,
                first_seen,
                last_confirmed,
                watch_domain,
            });
        }
        Ok(out)
    }

    pub fn destination_rule(&self, id: DestinationId) -> Result<Option<RuleId>, StoreError> {
        Ok(self
            .destination_column::<String>("rule_id", id)?
            .map(RuleId))
    }

    pub fn set_destination_rule(
        &self,
        id: DestinationId,
        rule: Option<&RuleId>,
    ) -> Result<(), StoreError> {
        self.set_destination_column("rule_id", id, rule.map(|r| r.0.as_str()))
    }

    /// The version last pushed to the router for this destination.
    pub fn destination_synced(
        &self,
        id: DestinationId,
    ) -> Result<Option<ResolutionId>, StoreError> {
        Ok(self
            .destination_column::<i64>("synced_resolution", id)?
            .map(ResolutionId))
    }

    pub fn set_destination_synced(
        &self,
        id: DestinationId,
        resolution: Option<ResolutionId>,
    ) -> Result<(), StoreError> {
        self.set_destination_column("synced_resolution", id, resolution.map(|r| r.0))
    }

    pub fn active_exit(&self, id: DestinationId) -> Result<Option<ExitId>, StoreError> {
        Ok(self
            .destination_column::<String>("active_exit", id)?
            .map(ExitId))
    }

    pub fn set_active_exit(
        &self,
        id: DestinationId,
        exit: Option<&ExitId>,
    ) -> Result<(), StoreError> {
        self.set_destination_column("active_exit", id, exit.map(|e| e.0.as_str()))
    }

    fn destination_column<T: rusqlite::types::FromSql>(
        &self,
        column: &str,
        id: DestinationId,
    ) -> Result<Option<T>, StoreError> {
        let value = self
            .conn
            .query_row(
                &format!("SELECT {column} FROM destinations WHERE id = ?1"),
                [id.0],
                |row| row.get::<_, Option<T>>(0),
            )
            .optional()?;
        Ok(value.flatten())
    }

    fn set_destination_column(
        &self,
        column: &str,
        id: DestinationId,
        value: Option<impl rusqlite::ToSql>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            &format!("UPDATE destinations SET {column} = ?1 WHERE id = ?2"),
            params![value, id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(format!("destinations #{}", id.0)));
        }
        Ok(())
    }

    /// Appends a journal entry and keeps only the newest `EVENTS_KEPT`.
    pub fn add_event(
        &self,
        at: Timestamp,
        level: Level,
        kind: &str,
        object: &str,
        params: &BTreeMap<String, String>,
        text: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO events (at, level, kind, object, params_json, text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                at,
                level.as_str(),
                kind,
                object,
                to_json("event params", params)?,
                text
            ],
        )?;
        let newest = self.conn.last_insert_rowid();
        self.conn
            .execute("DELETE FROM events WHERE id <= ?1", [newest - EVENTS_KEPT])?;
        Ok(())
    }

    /// Newest first; `object` limits the list to one object.
    pub fn events(&self, object: Option<&str>, limit: usize) -> Result<Vec<Event>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, level, kind, object, params_json, text FROM events
             WHERE ?1 IS NULL OR object = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![object, limit], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Timestamp>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at, level, kind, object, params, text) = row?;
            out.push(Event {
                id,
                at,
                level: serde_json::from_value(serde_json::Value::String(level))
                    .map_err(|e| corrupt("event level", e))?,
                kind,
                object,
                params: serde_json::from_str(&params).map_err(|e| corrupt("event params", e))?,
                text,
            });
        }
        Ok(out)
    }

    pub fn add_resolution(&self, r: NewResolution) -> Result<ResolutionId, StoreError> {
        for entry in &r.entries {
            check_address(&entry.value).map_err(|e| StoreError::Invalid(e.to_string()))?;
        }
        self.conn.execute(
            "INSERT INTO resolutions
             (destination_id, config_hash, created_at, status_json, entries_json, dropped_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                r.destination.0,
                r.config_hash,
                r.created_at,
                to_json("resolution status", &r.status)?,
                to_json("resolution entries", &r.entries)?,
                to_json("resolution dropped", &r.dropped)?,
            ],
        )?;
        Ok(ResolutionId(self.conn.last_insert_rowid()))
    }

    /// The version in effect for `config_hash`; versions of other configs never match.
    pub fn current_resolution(
        &self,
        d: DestinationId,
        config_hash: &str,
    ) -> Result<Option<Resolution>, StoreError> {
        let current = to_json("resolution status", &ResolutionStatus::Current)?;
        self.conn
            .query_row(
                &format!(
                    "{RESOLUTION_SELECT} WHERE destination_id = ?1 AND config_hash = ?2
                     AND status_json = ?3 ORDER BY created_at DESC, id DESC LIMIT 1"
                ),
                params![d.0, config_hash, current],
                read_resolution_row,
            )
            .optional()?
            .map(decode_resolution)
            .transpose()
    }

    /// Newest first.
    pub fn resolutions(&self, d: DestinationId) -> Result<Vec<Resolution>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "{RESOLUTION_SELECT} WHERE destination_id = ?1 ORDER BY created_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([d.0], read_resolution_row)?;
        rows.map(|row| decode_resolution(row?)).collect()
    }

    pub fn resolution(&self, id: ResolutionId) -> Result<Option<Resolution>, StoreError> {
        self.conn
            .query_row(
                &format!("{RESOLUTION_SELECT} WHERE id = ?1"),
                [id.0],
                read_resolution_row,
            )
            .optional()?
            .map(decode_resolution)
            .transpose()
    }

    /// Makes `id` the Current version; the Current one of the same destination and config
    /// becomes Previous. Versions of other configs, Held ones included, stay as they are.
    pub fn make_current(&self, id: ResolutionId) -> Result<(), StoreError> {
        let target = self
            .resolution(id)?
            .ok_or_else(|| StoreError::NotFound(format!("resolutions #{}", id.0)))?;
        for old in self.resolutions(target.destination)? {
            if old.id != id
                && old.config_hash == target.config_hash
                && old.status == ResolutionStatus::Current
            {
                self.set_resolution_status(old.id, &ResolutionStatus::Previous)?;
            }
        }
        self.set_resolution_status(id, &ResolutionStatus::Current)
    }

    /// Makes every Held version of `d` and `config_hash` other than `keep` Previous, so at
    /// most one waits for confirmation and the superseded ones can be pruned.
    pub fn supersede_held(
        &self,
        d: DestinationId,
        config_hash: &str,
        keep: ResolutionId,
    ) -> Result<(), StoreError> {
        for old in self.resolutions(d)? {
            if old.id != keep
                && old.config_hash == config_hash
                && matches!(old.status, ResolutionStatus::Held(_))
            {
                self.set_resolution_status(old.id, &ResolutionStatus::Previous)?;
            }
        }
        Ok(())
    }

    fn set_resolution_status(
        &self,
        id: ResolutionId,
        status: &ResolutionStatus,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE resolutions SET status_json = ?1 WHERE id = ?2",
            params![to_json("resolution status", status)?, id.0],
        )?;
        Ok(())
    }

    /// Replaces the stored entries, e.g. after a refresh confirmed them again.
    pub fn touch_resolution(
        &self,
        id: ResolutionId,
        entries: &[AddressEntry],
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE resolutions SET entries_json = ?1 WHERE id = ?2",
            params![to_json("resolution entries", entries)?, id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(format!("resolutions #{}", id.0)));
        }
        Ok(())
    }

    /// Deletes versions that are neither Current, Held, last synced to the router, among the newest `keep_count`, nor
    /// younger than `keep_days` days at `now`. Returns how many were deleted.
    pub fn prune_resolutions(
        &self,
        d: DestinationId,
        now: Timestamp,
        keep_days: u32,
        keep_count: usize,
    ) -> Result<usize, StoreError> {
        let cutoff = now.saturating_sub(i64::from(keep_days) * 86_400);
        let synced: Vec<i64> = self
            .conn
            .prepare(
                "SELECT synced_resolution FROM destinations WHERE synced_resolution IS NOT NULL",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut deleted = 0;
        for (rank, r) in self.resolutions(d)?.into_iter().enumerate() {
            let pinned = synced.contains(&r.id.0)
                || matches!(
                    r.status,
                    ResolutionStatus::Current | ResolutionStatus::Held(_)
                );
            if pinned || rank < keep_count || r.created_at >= cutoff {
                continue;
            }
            self.conn
                .execute("DELETE FROM resolutions WHERE id = ?1", [r.id.0])?;
            deleted += 1;
        }
        Ok(deleted)
    }

    pub fn refresh_status(&self, d: DestinationId) -> Result<Option<RefreshStatus>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT status_json FROM refresh_status WHERE destination_id = ?1",
                [d.0],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(|e| corrupt("refresh status", e)))
            .transpose()
    }

    pub fn set_refresh_status(
        &self,
        d: DestinationId,
        s: &RefreshStatus,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO refresh_status (destination_id, status_json) VALUES (?1, ?2)
             ON CONFLICT(destination_id) DO UPDATE SET status_json = excluded.status_json",
            params![d.0, to_json("refresh status", s)?],
        )?;
        Ok(())
    }

    pub(crate) fn exit_labels(&self) -> Result<BTreeMap<ExitId, String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT exit_id, label FROM exit_labels")?;
        Ok(stmt
            .query_map([], |row| Ok((ExitId(row.get(0)?), row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    pub fn exit_label(&self, id: &ExitId) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT label FROM exit_labels WHERE exit_id = ?1",
                [&id.0],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_exit_label(&self, id: &ExitId, label: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO exit_labels (exit_id, label) VALUES (?1, ?2)
             ON CONFLICT(exit_id) DO UPDATE SET label = excluded.label",
            params![id.0, label],
        )?;
        Ok(())
    }

    pub fn clear_exit_label(&self, id: &ExitId) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM exit_labels WHERE exit_id = ?1", [&id.0])?;
        Ok(())
    }

    pub(crate) fn database_size(&self) -> Result<Option<u64>, StoreError> {
        self.conn
            .path()
            .filter(|path| !path.is_empty())
            .map(|path| std::fs::metadata(path).map(|metadata| metadata.len()))
            .transpose()
            .map_err(|error| StoreError::Worker(error.to_string()))
    }

    pub fn setting(&self, key: &str) -> Result<Option<serde_json::Value>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| serde_json::from_str(&json).map_err(|e| corrupt("setting", e)))
            .transpose()
    }

    pub fn set_setting(&self, key: &str, value: serde_json::Value) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![key, value.to_string()],
        )?;
        Ok(())
    }

    pub(crate) fn delete_setting(&self, key: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    /// The device UniFork runs on, the source of its check rules.
    pub fn self_device(&self) -> Result<Option<Mac>, StoreError> {
        let Some(value) = self.setting(SELF_DEVICE)? else {
            return Ok(None);
        };
        let text = value.as_str().unwrap_or_default();
        Mac::parse(text)
            .map(Some)
            .map_err(|e| corrupt(SELF_DEVICE, e))
    }

    pub fn set_self_device(&self, mac: Option<&Mac>) -> Result<(), StoreError> {
        match mac {
            Some(mac) => self.set_setting(SELF_DEVICE, mac.as_str().into()),
            None => self.delete_setting(SELF_DEVICE),
        }
    }

    /// The last successful public IP check of the exit.
    pub fn exit_ip(&self, id: &ExitId) -> Result<Option<ExitIpInfo>, StoreError> {
        self.setting(&format!("exit_ip:{}", id.0))?
            .map(|value| serde_json::from_value(value).map_err(|e| corrupt("exit ip", e)))
            .transpose()
    }

    pub fn set_exit_ip(&self, id: &ExitId, info: &ExitIpInfo) -> Result<(), StoreError> {
        let value = serde_json::to_value(info).map_err(|e| corrupt("exit ip", e))?;
        self.set_setting(&format!("exit_ip:{}", id.0), value)
    }

    /// The exits that wait for their one public IP check after import.
    pub fn ip_checks_pending(&self) -> Result<Vec<ExitId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM settings WHERE substr(key, 1, ?1) = ?2 ORDER BY key")?;
        let prefix_len = i64::try_from(PENDING_IP_CHECK.len()).unwrap_or(i64::MAX);
        let keys = stmt.query_map(params![prefix_len, PENDING_IP_CHECK], |row| {
            row.get::<_, String>(0)
        })?;
        let mut ids = Vec::new();
        for key in keys {
            let key = key?;
            ids.push(ExitId(key[PENDING_IP_CHECK.len()..].to_string()));
        }
        Ok(ids)
    }

    pub fn set_ip_check_pending(&self, id: &ExitId, pending: bool) -> Result<(), StoreError> {
        let key = pending_ip_check(id);
        if pending {
            self.set_setting(&key, serde_json::Value::Bool(true))
        } else {
            self.delete_setting(&key)
        }
    }
}

fn pending_ip_check(id: &ExitId) -> String {
    format!("{PENDING_IP_CHECK}{}", id.0)
}

fn by_value(entries: Vec<AddressEntry>) -> BTreeMap<String, AddressEntry> {
    entries
        .into_iter()
        .map(|entry| (entry.value.to_string(), entry))
        .collect()
}

/// The address text must round-trip, otherwise the value is not in canonical form.
fn check_address(value: &AddressValue) -> Result<(), ModelError> {
    if AddressValue::parse(&value.to_string())? != *value {
        return Err(ModelError::new("address is not in canonical form"));
    }
    Ok(())
}

const RESOLUTION_SELECT: &str = "SELECT id, destination_id, config_hash, created_at, status_json,
     entries_json, dropped_json FROM resolutions";

type ResolutionRow = (i64, i64, String, Timestamp, String, String, String);

fn read_resolution_row(row: &rusqlite::Row) -> rusqlite::Result<ResolutionRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn to_json(what: &str, value: &(impl Serialize + ?Sized)) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|e| corrupt(what, e))
}

/// Re-checks stored addresses like drafts are checked on save.
fn decode_resolution(row: ResolutionRow) -> Result<Resolution, StoreError> {
    let (id, destination, config_hash, created_at, status, entries, dropped) = row;
    let status: ResolutionStatus =
        serde_json::from_str(&status).map_err(|e| corrupt("resolution status", e))?;
    let entries: Vec<AddressEntry> =
        serde_json::from_str(&entries).map_err(|e| corrupt("resolution entries", e))?;
    let dropped: Vec<Dropped> =
        serde_json::from_str(&dropped).map_err(|e| corrupt("resolution dropped", e))?;
    for entry in &entries {
        check_address(&entry.value).map_err(|e| corrupt("resolution entries", e))?;
    }
    Ok(Resolution {
        id: ResolutionId(id),
        destination: DestinationId(destination),
        config_hash,
        created_at,
        status,
        entries,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::model::{DestinationKind, ExitId, Level, Mac, NetworkId, Origin};
    use crate::store::Store;

    fn lan() -> Members {
        Members::some([NetworkId("lan".into())], []).unwrap()
    }

    fn dest(name: &str) -> Destination {
        Destination {
            id: DestinationId(0),
            name: name.into(),
            kind: DestinationKind::Addresses,
            domains: vec![],
            list_url: None,
            ports: Ports::default(),
            resolvers: vec![],
            internal: false,
            read_only: None,
            groups: Default::default(),
            exits: Vec::new(),
            enabled: true,
            kill_switch: false,
        }
    }

    fn entry(text: &str) -> AddressEntry {
        AddressEntry {
            value: AddressValue::parse(text).unwrap(),
            origin: Origin::Manual,
            comment: String::new(),
            first_seen: 10,
            last_confirmed: 20,
            watch_domain: None,
        }
    }

    #[test]
    fn events_keep_the_last_thousand_newest_first() {
        let store = Store::open_memory();
        let conn = store.conn.lock().unwrap();
        let r = Repo::new(&conn);
        let mut params = BTreeMap::new();
        params.insert("exit".to_string(), "wan".to_string());
        for i in 0..1005 {
            let object = if i % 2 == 0 { "router" } else { "group:1" };
            r.add_event(i, Level::Info, "test", object, &params, "text")
                .unwrap();
        }
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1000);
        let newest = r.events(None, 3).unwrap();
        let ids: Vec<i64> = newest.iter().map(|e| e.id).collect();
        assert_eq!(ids, [1005, 1004, 1003]);
        assert_eq!(newest[0].params, params);
        assert_eq!(newest[0].level, Level::Info);
        let routers = r.events(Some("router"), 10).unwrap();
        assert_eq!(routers.len(), 10);
        assert!(routers.iter().all(|e| e.object == "router"));
        assert_eq!(routers[0].id, 1005);
    }

    #[test]
    fn level_is_stored_as_lowercase_text() {
        let store = Store::open_memory();
        let conn = store.conn.lock().unwrap();
        let r = Repo::new(&conn);
        r.add_event(1, Level::Warn, "k", "router", &BTreeMap::new(), "t")
            .unwrap();
        let level: String = conn
            .query_row("SELECT level FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(level, "warn");
        assert_eq!(r.events(None, 1).unwrap()[0].level, Level::Warn);
    }

    #[tokio::test]
    async fn destination_routing_and_state_round_trip() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let mut d = dest("Video");
                d.groups = BTreeSet::from([GroupId(1), GroupId(2)]);
                d.exits = vec![ExitId("wan".into()), ExitId("vpn".into())];
                d.enabled = false;
                d.kill_switch = true;
                let id = r.save_destination_draft(None, d.clone(), vec![])?;
                let stored = &r.destinations()?[0];
                let Some(Draft::Upsert(draft)) = &stored.draft else {
                    panic!("expected draft")
                };
                assert_eq!(draft.groups, d.groups);
                assert_eq!(draft.exits, d.exits);
                assert!(!draft.enabled && draft.kill_switch);
                r.promote(Entity::Destination(id))?;
                let applied = r.destinations()?[0].applied.clone().unwrap();
                assert_eq!(applied.groups, d.groups);
                assert_eq!(applied.exits, d.exits);

                assert_eq!(r.destination_rule(id)?, None);
                assert_eq!(r.destination_synced(id)?, None);
                assert_eq!(r.active_exit(id)?, None);
                r.set_destination_rule(id, Some(&RuleId("r1".into())))?;
                r.set_destination_synced(id, Some(ResolutionId(7)))?;
                r.set_active_exit(id, Some(&ExitId("vpn".into())))?;
                assert_eq!(r.destination_rule(id)?, Some(RuleId("r1".into())));
                assert_eq!(r.destination_synced(id)?, Some(ResolutionId(7)));
                assert_eq!(r.active_exit(id)?, Some(ExitId("vpn".into())));
                r.set_destination_rule(id, None)?;
                r.set_active_exit(id, None)?;
                assert_eq!(r.destination_rule(id)?, None);
                assert_eq!(r.active_exit(id)?, None);
                assert!(matches!(
                    r.set_active_exit(DestinationId(99), None),
                    Err(StoreError::NotFound(_))
                ));
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn save_routing_drafts_over_the_effective_value() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = r.save_destination_draft(None, dest("Site"), vec![entry("192.0.2.1")])?;
                r.promote(Entity::Destination(d))?;
                let groups = BTreeSet::from([GroupId(1)]);
                let exits = vec![ExitId("wan".into())];
                r.save_routing(d, groups.clone(), exits.clone(), false, true)?;
                let Some(Draft::Upsert(draft)) = r.destinations()?[0].draft.clone() else {
                    panic!("expected draft")
                };
                assert_eq!((draft.groups, draft.exits), (groups.clone(), exits.clone()));
                assert!(!draft.enabled && draft.kill_switch);
                assert_eq!(draft.name, "Site");
                assert_eq!(r.addresses(d)?, vec![entry("192.0.2.1")]);

                // A pending rename survives a routing edit.
                let mut renamed = dest("Renamed");
                renamed.groups = groups.clone();
                r.save_destination_draft(Some(d), renamed, vec![entry("192.0.2.1")])?;
                r.save_routing(d, groups, exits, true, false)?;
                let effective = r.destinations()?[0].effective().cloned().unwrap();
                assert_eq!(effective.name, "Renamed");
                assert_eq!(effective.exits, vec![ExitId("wan".into())]);

                // Routing back to the applied value with the applied name leaves no draft.
                r.save_destination_draft(Some(d), dest("Site"), vec![entry("192.0.2.1")])?;
                r.save_routing(d, BTreeSet::new(), Vec::new(), true, false)?;
                assert_eq!(r.destinations()?[0].draft, None);

                let mut locked = dest("Locked");
                locked.read_only = Some("rule".into());
                let locked = r.save_destination_draft(None, locked, vec![])?;
                assert!(matches!(
                    r.save_routing(locked, BTreeSet::new(), Vec::new(), true, false),
                    Err(StoreError::Invalid(_))
                ));
                assert!(matches!(
                    r.save_routing(DestinationId(99), BTreeSet::new(), Vec::new(), true, false),
                    Err(StoreError::NotFound(_))
                ));
                Ok(())
            })
            .await
            .unwrap();
    }

    #[test]
    fn destination_json_without_routing_fields_reads_as_enabled() {
        let json = r#"{"id":1,"name":"Old","kind":"Addresses","domains":[],"list_url":null,
            "ports":[],"resolvers":[],"internal":false,"read_only":null}"#;
        let d: Destination = serde_json::from_str(json).unwrap();
        assert!(d.enabled && !d.kill_switch);
        assert!(d.groups.is_empty() && d.exits.is_empty());
    }

    #[tokio::test]
    async fn same_values_leave_no_draft() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let g = r.save_group_draft(None, "Kids".into(), lan())?;
                r.promote(Entity::Group(g))?;
                r.save_group_draft(Some(g), "Kids".into(), lan())?;
                assert_eq!(r.groups()?[0].draft, None);
                r.save_group_draft(Some(g), "Teens".into(), lan())?;
                assert!(r.groups()?[0].draft.is_some());
                r.save_group_draft(Some(g), "Kids".into(), lan())?;
                assert_eq!(r.groups()?[0].draft, None);

                let fresh = r.save_group_draft(None, "New".into(), lan())?;
                r.save_group_draft(Some(fresh), "New".into(), lan())?;
                assert!(r.groups()?[1].draft.is_some());

                let d = r.save_destination_draft(None, dest("Site"), vec![entry("192.0.2.1")])?;
                r.promote(Entity::Destination(d))?;
                r.save_destination_draft(Some(d), dest("Site"), vec![entry("192.0.2.1")])?;
                assert_eq!(r.destinations()?[0].draft, None);
                let pending: i64 = r.conn.query_row(
                    "SELECT COUNT(*) FROM address_entries WHERE draft = 1",
                    [],
                    |row| row.get(0),
                )?;
                assert_eq!(pending, 0);

                let mut commented = entry("192.0.2.1");
                commented.comment = "note".into();
                r.save_destination_draft(Some(d), dest("Site"), vec![commented])?;
                assert!(r.destinations()?[0].draft.is_some());
                assert_eq!(r.addresses(d)?[0].comment, "note");
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn draft_overrides_applied_until_promoted() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let id = r.save_group_draft(None, "Kids".into(), lan())?;
                r.promote(Entity::Group(id))?;
                r.save_group_draft(Some(id), "Teens".into(), Members::All)?;
                let g = &r.groups()?[0];
                assert_eq!(g.applied.as_ref().unwrap().name, "Kids");
                let Some(Draft::Upsert(d)) = &g.draft else {
                    panic!("expected draft")
                };
                assert_eq!(d.name, "Teens");
                assert_eq!(g.effective().unwrap().name, "Teens");

                r.promote(Entity::Group(id))?;
                let g = &r.groups()?[0];
                assert_eq!(g.applied.as_ref().unwrap().name, "Teens");
                assert!(g.draft.is_none());
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn discard_all_restores_applied() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let g = r.save_group_draft(None, "Kids".into(), lan())?;
                r.promote(Entity::Group(g))?;
                let d = r.save_destination_draft(None, dest("Site"), vec![entry("192.0.2.1")])?;
                r.promote(Entity::Destination(d))?;

                r.save_group_draft(Some(g), "Changed".into(), Members::All)?;
                r.save_destination_draft(Some(d), dest("Other"), vec![entry("198.51.100.0/24")])?;
                let new_group = r.save_group_draft(None, "Fresh".into(), Members::All)?;
                r.mark_deleted(Entity::Group(g))?;
                r.discard_all_drafts()?;

                let groups = r.groups()?;
                assert_eq!(groups.len(), 1);
                assert_eq!(groups[0].applied.as_ref().unwrap().name, "Kids");
                assert!(groups[0].draft.is_none());
                assert!(
                    groups
                        .iter()
                        .all(|s| s.applied.as_ref().unwrap().id != new_group)
                );
                let dests = r.destinations()?;
                assert_eq!(dests[0].applied.as_ref().unwrap().name, "Site");
                assert!(dests[0].draft.is_none());
                assert_eq!(r.addresses(d)?, vec![entry("192.0.2.1")]);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn delete_draft_hides_entity_until_promoted_then_removes() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let id = r.save_group_draft(None, "Kids".into(), lan())?;
                r.promote(Entity::Group(id))?;
                r.mark_deleted(Entity::Group(id))?;
                let g = &r.groups()?[0];
                assert!(g.applied.is_some());
                assert_eq!(g.draft, Some(Draft::Delete));
                assert!(g.effective().is_none());

                r.promote(Entity::Group(id))?;
                assert!(r.groups()?.is_empty());
                // Ids are never reused.
                let next = r.save_group_draft(None, "Again".into(), lan())?;
                assert!(next.0 > id.0);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn drop_draft_reverts_one_entity_only() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let a = r.save_group_draft(None, "A".into(), lan())?;
                let b = r.save_group_draft(None, "B".into(), lan())?;
                r.promote(Entity::Group(a))?;
                r.save_group_draft(Some(a), "A2".into(), lan())?;
                r.drop_draft(Entity::Group(a))?;
                r.drop_draft(Entity::Group(b))?; // never applied: removed
                let groups = r.groups()?;
                assert_eq!(groups.len(), 1);
                assert_eq!(groups[0].effective().unwrap().name, "A");
                assert!(r.mark_deleted(Entity::Group(GroupId(99))).is_err());
                assert!(
                    r.save_group_draft(Some(GroupId(99)), "X".into(), lan())
                        .is_err()
                );
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn destination_addresses_follow_draft_then_promote() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let id = r.save_destination_draft(None, dest("Site"), vec![entry("192.0.2.1")])?;
                assert_eq!(r.addresses(id)?, vec![entry("192.0.2.1")]);
                assert!(r.applied_addresses(id)?.is_empty());
                r.promote(Entity::Destination(id))?;
                assert_eq!(r.applied_addresses(id)?, vec![entry("192.0.2.1")]);

                // An empty draft list is a real draft, not "no draft".
                r.save_destination_draft(Some(id), dest("Site"), vec![])?;
                assert!(r.addresses(id)?.is_empty());
                assert_eq!(r.applied_addresses(id)?.len(), 1);
                r.promote(Entity::Destination(id))?;
                assert!(r.applied_addresses(id)?.is_empty());

                r.save_destination_draft(Some(id), dest("Site"), vec![entry("192.0.2.9")])?;
                r.drop_draft(Entity::Destination(id))?;
                assert!(r.addresses(id)?.is_empty());

                r.save_destination_draft(Some(id), dest("Site"), vec![entry("192.0.2.9")])?;
                r.promote(Entity::Destination(id))?;
                r.mark_deleted(Entity::Destination(id))?;
                r.promote(Entity::Destination(id))?;
                assert!(r.addresses(id)?.is_empty());
                assert!(r.applied_addresses(id)?.is_empty());
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn labels_settings_and_is_empty() {
        let store = Store::open_memory();
        store
            .write(|r| {
                assert!(r.is_empty()?);
                r.save_destination_draft(None, dest("Site"), vec![])?;
                assert!(!r.is_empty()?);

                let wan = ExitId("wan".into());
                assert_eq!(r.exit_label(&wan)?, None);
                r.set_exit_label(&wan, "Home")?;
                r.set_exit_label(&wan, "Home 2")?;
                assert_eq!(r.exit_label(&wan)?, Some("Home 2".into()));

                assert_eq!(r.setting("k")?, None);
                r.set_setting("k", serde_json::json!([1, 2]))?;
                assert_eq!(r.setting("k")?, Some(serde_json::json!([1, 2])));
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn invalid_input_is_rejected_on_save() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let empty = Members::Some {
                    networks: Default::default(),
                    devices: Default::default(),
                };
                assert!(matches!(
                    r.save_group_draft(None, "G".into(), empty),
                    Err(StoreError::Invalid(_))
                ));
                assert!(matches!(
                    r.save_group_draft(None, "  ".into(), lan()),
                    Err(StoreError::Invalid(_))
                ));
                assert!(r.is_empty()?);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn invalid_stored_json_is_reported_as_corrupt() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let id = r.save_group_draft(None, "G".into(), lan())?;
                r.promote(Entity::Group(id))?;
                let bad = serde_json::json!({
                    "id": id.0, "name": "G",
                    "members": {"Some": {"networks": [], "devices": []}}
                });
                r.conn.execute(
                    "UPDATE groups SET applied_json = ?1",
                    [bad.to_string()],
                )?;
                assert!(matches!(r.groups(), Err(StoreError::Corrupt(_))));

                let bad_mac = serde_json::json!({
                    "id": id.0, "name": "G",
                    "members": {"Some": {"networks": [], "devices": ["02:00:00:AA:BB:CC"]}}
                });
                r.conn.execute(
                    "UPDATE groups SET applied_json = ?1",
                    [bad_mac.to_string()],
                )?;
                assert!(matches!(r.groups(), Err(StoreError::Corrupt(_))));

                let good = serde_json::json!({
                    "id": id.0, "name": "G",
                    "members": {"Some": {"networks": [], "devices": [Mac::parse("02:00:00:aa:bb:cc").unwrap()]}}
                });
                r.conn.execute(
                    "UPDATE groups SET applied_json = ?1",
                    [good.to_string()],
                )?;
                assert_eq!(r.groups()?.len(), 1);

                let d = r.save_destination_draft(None, dest("S"), vec![entry("192.0.2.1")])?;
                r.promote(Entity::Destination(d))?;
                r.conn
                    .execute("UPDATE address_entries SET value = 'nonsense'", [])?;
                assert!(matches!(r.addresses(d), Err(StoreError::Corrupt(_))));
                Ok(())
            })
            .await
            .unwrap();
    }

    fn new_resolution(d: DestinationId, hash: &str, created_at: i64) -> NewResolution {
        NewResolution {
            destination: d,
            config_hash: hash.into(),
            created_at,
            status: ResolutionStatus::Previous,
            entries: vec![entry("192.0.2.1")],
            dropped: vec![],
        }
    }

    #[tokio::test]
    async fn resolutions_round_trip_and_list_newest_first() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                let mut new = new_resolution(d, "h", 100);
                new.dropped = vec![Dropped {
                    value: "10.0.0.1".into(),
                    origin: Origin::Manual,
                    reason: crate::model::DropReason::Private,
                }];
                let a = r.add_resolution(new.clone())?;
                let b = r.add_resolution(new_resolution(d, "h", 200))?;
                let got = r.resolution(a)?.unwrap();
                assert_eq!(
                    (got.id, got.entries, got.dropped),
                    (a, new.entries, new.dropped)
                );
                let ids: Vec<_> = r.resolutions(d)?.into_iter().map(|x| x.id).collect();
                assert_eq!(ids, vec![b, a]);
                assert_eq!(r.resolution(ResolutionId(99))?, None);
                assert!(r.resolutions(DestinationId(2))?.is_empty());

                let moved = entry("192.0.2.2");
                r.touch_resolution(a, std::slice::from_ref(&moved))?;
                assert_eq!(r.resolution(a)?.unwrap().entries, vec![moved]);
                assert!(r.touch_resolution(ResolutionId(99), &[]).is_err());
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn make_current_demotes_previous_of_same_hash_only() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                let add = |hash: &str, status: ResolutionStatus, at: i64| {
                    let mut n = new_resolution(d, hash, at);
                    n.status = status;
                    r.add_resolution(n)
                };
                let old = add("a", ResolutionStatus::Current, 1)?;
                let other_current = add("b", ResolutionStatus::Current, 2)?;
                let held = add("a", ResolutionStatus::Held("shrank".into()), 3)?;
                let held_other = add("b", ResolutionStatus::Held("odd".into()), 4)?;
                let fresh = add("a", ResolutionStatus::Previous, 5)?;

                r.make_current(fresh)?;
                let status = |id| r.resolution(id).map(|x| x.unwrap().status);
                assert_eq!(status(fresh)?, ResolutionStatus::Current);
                assert_eq!(status(old)?, ResolutionStatus::Previous);
                assert_eq!(status(other_current)?, ResolutionStatus::Current);
                assert_eq!(status(held)?, ResolutionStatus::Held("shrank".into()));
                assert_eq!(status(held_other)?, ResolutionStatus::Held("odd".into()));
                assert_eq!(r.current_resolution(d, "a")?.unwrap().id, fresh);
                assert_eq!(r.current_resolution(d, "b")?.unwrap().id, other_current);
                assert_eq!(r.current_resolution(d, "c")?, None);
                assert!(r.make_current(ResolutionId(99)).is_err());
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn prune_keeps_longer_of_days_or_count() {
        const DAY: i64 = 86_400;
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                let now = 100 * DAY;
                // 25 versions, one every ~1.6 days over 40 days; index 0 is the oldest.
                let ids: Vec<_> = (0..25)
                    .map(|i| {
                        let age = 40 * DAY - i * 40 * DAY / 24;
                        r.add_resolution(new_resolution(d, "h", now - age))
                    })
                    .collect::<Result<_, _>>()?;
                let young = ids
                    .iter()
                    .filter(|id| {
                        let at = r.resolution(**id).unwrap().unwrap().created_at;
                        at >= now - 30 * DAY
                    })
                    .count();
                assert!((15..20).contains(&young), "fixture: {young} young versions");

                // Days keep fewer than 20, so the count wins: 5 deleted.
                assert_eq!(r.prune_resolutions(d, now, 30, 20)?, 5);
                assert_eq!(r.resolutions(d)?.len(), 20);
                assert!(r.resolution(ids[4])?.is_none() && r.resolution(ids[5])?.is_some());

                // Count keeps fewer than the young ones: the days win.
                assert_eq!(r.prune_resolutions(d, now, 30, 3)?, 20 - young);
                assert_eq!(r.resolutions(d)?.len(), young);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn prune_never_removes_current_or_held() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                let add = |status: ResolutionStatus, at: i64| {
                    let mut n = new_resolution(d, "h", at);
                    n.status = status;
                    r.add_resolution(n)
                };
                let current = add(ResolutionStatus::Current, 1)?;
                let held = add(ResolutionStatus::Held("why".into()), 2)?;
                add(ResolutionStatus::Previous, 3)?;
                add(ResolutionStatus::Previous, 4)?;
                assert_eq!(r.prune_resolutions(d, 10_000_000, 1, 0)?, 2);
                let ids: Vec<_> = r.resolutions(d)?.into_iter().map(|x| x.id).collect();
                assert_eq!(ids, vec![held, current]);
                assert_eq!(r.prune_resolutions(DestinationId(2), 10_000_000, 1, 0)?, 0);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn refresh_status_round_trips() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                assert_eq!(r.refresh_status(d)?, None);
                let mut status = RefreshStatus {
                    config_hash: "h".into(),
                    last_attempt: 5,
                    last_success: None,
                    last_error: Some("timeout".into()),
                    next_due: 9,
                    domain_moved: vec![crate::model::DomainMoved {
                        value: AddressValue::parse("192.0.2.1").unwrap(),
                        domain: "example.com".into(),
                        now: vec!["198.51.100.7".parse().unwrap()],
                    }],
                };
                r.set_refresh_status(d, &status)?;
                assert_eq!(r.refresh_status(d)?, Some(status.clone()));
                status.last_success = Some(7);
                r.set_refresh_status(d, &status)?;
                assert_eq!(r.refresh_status(d)?, Some(status));

                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn deleting_a_destination_removes_its_versions_and_status() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let keep = r.save_destination_draft(None, dest("Keep"), vec![])?;
                let gone = r.save_destination_draft(None, dest("Gone"), vec![])?;
                r.promote(Entity::Destination(keep))?;
                r.promote(Entity::Destination(gone))?;
                let status = RefreshStatus {
                    config_hash: "h".into(),
                    last_attempt: 1,
                    last_success: Some(1),
                    last_error: None,
                    next_due: 2,
                    domain_moved: vec![],
                };
                for d in [keep, gone] {
                    r.add_resolution(new_resolution(d, "h", 1))?;
                    r.set_refresh_status(d, &status)?;
                }
                r.mark_deleted(Entity::Destination(gone))?;
                assert_eq!(r.resolutions(gone)?.len(), 1, "kept until promoted");
                r.promote(Entity::Destination(gone))?;
                assert!(r.resolutions(gone)?.is_empty());
                assert_eq!(r.refresh_status(gone)?, None);
                assert_eq!(r.resolutions(keep)?.len(), 1);
                assert!(r.refresh_status(keep)?.is_some());
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn watch_domain_round_trips() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let mut watched = entry("192.0.2.1");
                watched.watch_domain = Some("example.com".into());
                let list = vec![watched, entry("192.0.2.2")];
                let id = r.save_destination_draft(None, dest("Site"), list.clone())?;
                assert_eq!(r.addresses(id)?, list);
                r.promote(Entity::Destination(id))?;
                assert_eq!(r.applied_addresses(id)?, list);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn invalid_stored_resolution_is_reported_as_corrupt() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = DestinationId(1);
                let id = r.add_resolution(new_resolution(d, "h", 1))?;
                r.conn
                    .execute("UPDATE resolutions SET status_json = '\"Bogus\"'", [])?;
                assert!(matches!(r.resolution(id), Err(StoreError::Corrupt(_))));
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn prune_keeps_the_synced_version() {
        let store = Store::open_memory();
        store
            .write(|r| {
                let d = r.save_destination_draft(None, dest("Site"), vec![])?;
                let synced = r.add_resolution(new_resolution(d, "h", 1))?;
                let loose = r.add_resolution(new_resolution(d, "h", 2))?;
                r.set_destination_synced(d, Some(synced))?;
                assert_eq!(r.prune_resolutions(d, 10_000_000, 1, 0)?, 1);
                assert!(r.resolution(synced)?.is_some());
                assert!(r.resolution(loose)?.is_none());
                // Once the destination moves on, the old version is fair game.
                r.set_destination_synced(d, None)?;
                assert_eq!(r.prune_resolutions(d, 10_000_000, 1, 0)?, 1);
                Ok(())
            })
            .await
            .unwrap();
    }
}
