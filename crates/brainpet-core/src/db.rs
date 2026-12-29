use std::{path::Path, time::Duration};

use rusqlite::{Connection, TransactionBehavior};

use crate::{
    error::{Error, Result},
    time::{Timestamp, format_ts},
};

const LATEST_VERSION: i64 = 1;

/// Schema v1: the PRD tables plus `last_interaction_at` (for the Sleepy
/// state), `focus_sessions` (Pomodoro), and FTS5 indexes for search.
const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS pet_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    name TEXT NOT NULL DEFAULT 'Bit',
    species TEXT NOT NULL DEFAULT 'blob',
    level INTEGER NOT NULL DEFAULT 1,
    xp INTEGER NOT NULL DEFAULT 0,
    satiety REAL NOT NULL DEFAULT 80.0,
    mood REAL NOT NULL DEFAULT 80.0,
    last_updated_at TEXT NOT NULL,
    last_interaction_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content TEXT NOT NULL,
    tag TEXT DEFAULT 'general',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS todos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    is_done INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    completed_at TEXT
);

CREATE TABLE IF NOT EXISTS focus_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    started_at TEXT NOT NULL,
    duration_minutes INTEGER NOT NULL,
    ends_at TEXT NOT NULL,
    completed_at TEXT,
    cancelled_at TEXT
);

CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts
    USING fts5(content, tag, content='notes', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts(rowid, content, tag) VALUES (new.id, new.content, new.tag);
END;
CREATE TRIGGER IF NOT EXISTS notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, content, tag) VALUES ('delete', old.id, old.content, old.tag);
END;
CREATE TRIGGER IF NOT EXISTS notes_au AFTER UPDATE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, content, tag) VALUES ('delete', old.id, old.content, old.tag);
    INSERT INTO notes_fts(rowid, content, tag) VALUES (new.id, new.content, new.tag);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS todos_fts
    USING fts5(title, content='todos', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS todos_ai AFTER INSERT ON todos BEGIN
    INSERT INTO todos_fts(rowid, title) VALUES (new.id, new.title);
END;
CREATE TRIGGER IF NOT EXISTS todos_ad AFTER DELETE ON todos BEGIN
    INSERT INTO todos_fts(todos_fts, rowid, title) VALUES ('delete', old.id, old.title);
END;
CREATE TRIGGER IF NOT EXISTS todos_au AFTER UPDATE OF title ON todos BEGIN
    INSERT INTO todos_fts(todos_fts, rowid, title) VALUES ('delete', old.id, old.title);
    INSERT INTO todos_fts(rowid, title) VALUES (new.id, new.title);
END;
"#;

/// Open the database with WAL + busy timeout so the CLI and widget can use
/// it concurrently, then apply pending migrations.
pub fn open(path: &Path, now: Timestamp) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(5000))?;
    let _mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&mut conn, now)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection, now: Timestamp) -> Result<()> {
    // IMMEDIATE takes the write lock up front, so two processes starting at
    // once can't both run the migration.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if version > LATEST_VERSION {
        return Err(Error::Invalid(format!(
            "brainpet.db uses schema v{version}, but this build only supports up to v{LATEST_VERSION}; please update BrainPet"
        )));
    }

    if version < 1 {
        tx.execute_batch(SCHEMA_V1)?;
        tx.execute(
            "INSERT OR IGNORE INTO pet_state (id, last_updated_at, last_interaction_at)
             VALUES (1, ?1, ?1)",
            [format_ts(&now)],
        )?;
        tx.pragma_update(None, "user_version", 1)?;
    }

    tx.commit()?;
    Ok(())
}
