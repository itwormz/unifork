use rusqlite::{Connection, TransactionBehavior};

use super::StoreError;

pub(super) const BASELINE: i64 = 3;
pub(super) const LATEST: i64 = BASELINE + MIGRATIONS.len() as i64;

// Keep the 0.0.1 schema frozen. Append one data-preserving step per new version.
const V3: &str = include_str!("schema-v3.sql");
const MIGRATIONS: &[&str] = &[];

pub(super) fn version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

pub(super) fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    loop {
        // Read the version under the write lock so concurrent openers cannot repeat a step.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = version(&tx)?;
        let (next, sql) = match current {
            LATEST => return Ok(()),
            0 if tx.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)",
                [],
                |row| row.get(0),
            )? =>
            {
                (BASELINE, V3)
            }
            ..BASELINE => {
                return Err(StoreError::Corrupt(format!(
                    "database schema v{current} predates the supported baseline v{BASELINE}"
                )));
            }
            newer if newer > LATEST => {
                return Err(StoreError::Corrupt(format!(
                    "database schema v{current} is newer than supported v{LATEST}"
                )));
            }
            _ => (current + 1, MIGRATIONS[(current - BASELINE) as usize]),
        };
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", next)?;
        tx.commit()?;
    }
}
