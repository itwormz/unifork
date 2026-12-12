CREATE TABLE groups (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            applied_json TEXT,
            draft_json TEXT,
            draft_deleted INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE destinations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            applied_json TEXT,
            draft_json TEXT,
            draft_deleted INTEGER NOT NULL DEFAULT 0,
            draft_addresses INTEGER NOT NULL DEFAULT 0,
            rule_id TEXT,
            synced_resolution INTEGER,
            active_exit TEXT
        );
        CREATE TABLE address_entries (
            destination_id INTEGER NOT NULL,
            value TEXT NOT NULL,
            origin_json TEXT NOT NULL,
            comment TEXT NOT NULL,
            first_seen INTEGER NOT NULL,
            last_confirmed INTEGER NOT NULL,
            draft INTEGER NOT NULL DEFAULT 0,
            watch_domain TEXT,
            PRIMARY KEY (destination_id, value, draft)
        );
        CREATE TABLE exit_labels (
            exit_id TEXT PRIMARY KEY,
            label TEXT NOT NULL
        );
        CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );
        CREATE TABLE resolutions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            destination_id INTEGER NOT NULL,
            config_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            status_json TEXT NOT NULL,
            entries_json TEXT NOT NULL,
            dropped_json TEXT NOT NULL
        );
        CREATE INDEX resolutions_by_destination ON resolutions (destination_id, created_at);
        CREATE TABLE refresh_status (
            destination_id INTEGER PRIMARY KEY,
            status_json TEXT NOT NULL
        );
        CREATE TABLE events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            level TEXT NOT NULL,
            kind TEXT NOT NULL,
            object TEXT NOT NULL,
            params_json TEXT NOT NULL,
            text TEXT NOT NULL
        );
        CREATE INDEX events_by_object ON events (object);
