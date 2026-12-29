//! High-level API shared by the CLI and the widget.

use chrono::{DateTime, Duration};
use rusqlite::{
    Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params, types::Type,
};

use crate::{
    config::Config,
    db,
    error::{Error, Result},
    paths::Paths,
    pet::{Pet, PetState, Reaction},
    time::{Timestamp, format_ts, now},
    vault,
};

pub const MAX_FOCUS_MINUTES: u32 = 240;
pub const DEFAULT_TAG: &str = "general";

#[derive(Debug, Clone)]
pub struct Note {
    pub id: i64,
    pub content: String,
    pub tag: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone)]
pub struct Todo {
    pub id: i64,
    pub title: String,
    pub is_done: bool,
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

#[derive(Debug, Clone)]
pub struct FocusSession {
    pub id: i64,
    pub started_at: Timestamp,
    pub duration_minutes: u32,
    pub ends_at: Timestamp,
}

impl FocusSession {
    pub fn remaining(&self, now: Timestamp) -> Duration {
        self.ends_at.signed_duration_since(now).max(Duration::zero())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    Note,
    Todo,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub kind: SearchKind,
    pub id: i64,
    pub text: String,
    /// Notes only.
    pub tag: Option<String>,
    /// Todos only.
    pub is_done: bool,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone)]
pub struct Status {
    pub pet: Pet,
    pub state: PetState,
    pub active_focus: Option<FocusSession>,
    /// Focus sessions that finished since the last check (XP was just awarded).
    pub finished_focus: Vec<FocusSession>,
    pub pending_todos: u32,
    pub notes_today: u32,
    pub now: Timestamp,
}

pub struct BrainPet {
    conn: Connection,
    paths: Paths,
    config: Config,
}

impl BrainPet {
    /// Open the default data directory (`%APPDATA%\BrainPet` or `BRAINPET_HOME`).
    pub fn open() -> Result<Self> {
        Self::open_at(Paths::resolve()?)
    }

    pub fn open_at(paths: Paths) -> Result<Self> {
        paths.ensure()?;
        let config = Config::load_or_init(&paths.config())?;
        let conn = db::open(&paths.db(), now())?;
        Ok(Self {
            conn,
            paths,
            config,
        })
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Apply decay, award finished focus sessions, and return the pet's status.
    pub fn status(&mut self) -> Result<Status> {
        let now = now();
        let tx = begin_write(&mut self.conn)?;
        let (pet, finished_focus) = tick(&tx, now)?;
        let active_focus = active_focus(&tx)?;
        let pending_todos: u32 =
            tx.query_row("SELECT COUNT(*) FROM todos WHERE is_done = 0", [], |r| {
                r.get(0)
            })?;
        let notes_today: u32 = tx.query_row(
            "SELECT COUNT(*) FROM notes WHERE substr(created_at, 1, 10) = ?1",
            [now.format("%Y-%m-%d").to_string()],
            |r| r.get(0),
        )?;
        tx.commit()?;

        let state = pet.state(now, active_focus.is_some(), &self.config.pet);
        Ok(Status {
            pet,
            state,
            active_focus,
            finished_focus,
            pending_todos,
            notes_today,
            now,
        })
    }

    /// Save a note to SQLite and append it to today's Markdown file.
    pub fn add_note(&mut self, content: &str, tag: Option<&str>) -> Result<(Note, Reaction)> {
        let content = content.trim();
        if content.is_empty() {
            return Err(Error::Invalid("note content cannot be empty".into()));
        }
        let tag = normalize_tag(tag);
        let now = now();

        let tx = begin_write(&mut self.conn)?;
        let (mut pet, _) = tick(&tx, now)?;
        tx.execute(
            "INSERT INTO notes (content, tag, created_at) VALUES (?1, ?2, ?3)",
            params![content, tag, format_ts(&now)],
        )?;
        let note = Note {
            id: tx.last_insert_rowid(),
            content: content.to_string(),
            tag,
            created_at: now,
        };
        let reaction = pet.feed_note(now);
        save_pet(&tx, &pet)?;
        // Write the Markdown copy before committing: if it fails, the note
        // isn't saved either, so the DB and vault stay in sync.
        vault::append_note(&self.paths.vault(), &note)?;
        tx.commit()?;
        Ok((note, reaction))
    }

    pub fn add_todo(&mut self, title: &str) -> Result<Todo> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::Invalid("todo title cannot be empty".into()));
        }
        let now = now();
        let tx = begin_write(&mut self.conn)?;
        let (mut pet, _) = tick(&tx, now)?;
        tx.execute(
            "INSERT INTO todos (title, created_at) VALUES (?1, ?2)",
            params![title, format_ts(&now)],
        )?;
        let todo = Todo {
            id: tx.last_insert_rowid(),
            title: title.to_string(),
            is_done: false,
            created_at: now,
            completed_at: None,
        };
        pet.touch(now);
        save_pet(&tx, &pet)?;
        tx.commit()?;
        Ok(todo)
    }

    /// Pending todos, or all todos when `include_done` is set.
    pub fn list_todos(&self, include_done: bool) -> Result<Vec<Todo>> {
        let sql = if include_done {
            "SELECT id, title, is_done, created_at, completed_at FROM todos
             ORDER BY is_done, id"
        } else {
            "SELECT id, title, is_done, created_at, completed_at FROM todos
             WHERE is_done = 0 ORDER BY id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let todos = stmt
            .query_map([], todo_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(todos)
    }

    pub fn complete_todo(&mut self, id: i64) -> Result<(Todo, Reaction)> {
        let now = now();
        let tx = begin_write(&mut self.conn)?;
        let mut todo = tx
            .query_row(
                "SELECT id, title, is_done, created_at, completed_at FROM todos WHERE id = ?1",
                [id],
                todo_from_row,
            )
            .optional()?
            .ok_or(Error::TodoNotFound(id))?;
        if todo.is_done {
            return Err(Error::TodoAlreadyDone(id));
        }

        let (mut pet, _) = tick(&tx, now)?;
        tx.execute(
            "UPDATE todos SET is_done = 1, completed_at = ?1 WHERE id = ?2",
            params![format_ts(&now), id],
        )?;
        todo.is_done = true;
        todo.completed_at = Some(now);
        let reaction = pet.complete_todo(now);
        save_pet(&tx, &pet)?;
        tx.commit()?;
        Ok((todo, reaction))
    }

    /// Full-text search over notes (content + tag) and todo titles.
    /// Every word must match; each word also matches as a prefix.
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<SearchHit>> {
        let fts = fts_query(query)
            .ok_or_else(|| Error::Invalid("search query cannot be empty".into()))?;
        let mut stmt = self.conn.prepare(
            "SELECT 'note', n.id, n.content, n.tag, 0, n.created_at
               FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid
              WHERE notes_fts MATCH ?1
             UNION ALL
             SELECT 'todo', t.id, t.title, NULL, t.is_done, t.created_at
               FROM todos_fts JOIN todos t ON t.id = todos_fts.rowid
              WHERE todos_fts MATCH ?1
             ORDER BY 6 DESC
             LIMIT ?2",
        )?;
        let hits = stmt
            .query_map(params![fts, limit], |r| {
                let kind: String = r.get(0)?;
                Ok(SearchHit {
                    kind: if kind == "note" {
                        SearchKind::Note
                    } else {
                        SearchKind::Todo
                    },
                    id: r.get(1)?,
                    text: r.get(2)?,
                    tag: r.get(3)?,
                    is_done: r.get(4)?,
                    created_at: ts_col(r, 5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(hits)
    }

    pub fn start_focus(&mut self, minutes: u32) -> Result<FocusSession> {
        if minutes == 0 || minutes > MAX_FOCUS_MINUTES {
            return Err(Error::Invalid(format!(
                "focus duration must be 1-{MAX_FOCUS_MINUTES} minutes"
            )));
        }
        let now = now();
        let tx = begin_write(&mut self.conn)?;
        let (mut pet, _) = tick(&tx, now)?;
        if let Some(active) = active_focus(&tx)? {
            let left = active.remaining(now).num_minutes() + 1;
            return Err(Error::FocusActive(left));
        }
        let ends_at = now + Duration::minutes(minutes.into());
        tx.execute(
            "INSERT INTO focus_sessions (started_at, duration_minutes, ends_at)
             VALUES (?1, ?2, ?3)",
            params![format_ts(&now), minutes, format_ts(&ends_at)],
        )?;
        let session = FocusSession {
            id: tx.last_insert_rowid(),
            started_at: now,
            duration_minutes: minutes,
            ends_at,
        };
        pet.touch(now);
        save_pet(&tx, &pet)?;
        tx.commit()?;
        Ok(session)
    }

    /// Cancel the running focus session (no XP). Returns it, if there was one.
    pub fn stop_focus(&mut self) -> Result<Option<FocusSession>> {
        let now = now();
        let tx = begin_write(&mut self.conn)?;
        tick(&tx, now)?;
        let active = active_focus(&tx)?;
        if let Some(session) = &active {
            tx.execute(
                "UPDATE focus_sessions SET cancelled_at = ?1 WHERE id = ?2",
                params![format_ts(&now), session.id],
            )?;
        }
        tx.commit()?;
        Ok(active)
    }
}

/// Start a transaction that takes the write lock up front.
///
/// Every transaction here reads the pet before writing it. With SQLite's
/// default (deferred) mode, that read-to-write upgrade fails immediately with
/// "database is locked" if another process wrote in between, and
/// `busy_timeout` does not apply. IMMEDIATE waits for its turn instead.
fn begin_write(conn: &mut Connection) -> Result<Transaction<'_>> {
    Ok(conn.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

/// Bring the stored pet up to date: apply decay and reward focus sessions
/// whose timer has run out.
fn tick(conn: &Connection, now: Timestamp) -> Result<(Pet, Vec<FocusSession>)> {
    let mut pet = load_pet(conn)?;
    pet.decay_to(now);

    let mut finished = Vec::new();
    for session in open_focus_sessions(conn)? {
        if session.ends_at <= now {
            conn.execute(
                "UPDATE focus_sessions SET completed_at = ?1 WHERE id = ?2",
                params![format_ts(&session.ends_at), session.id],
            )?;
            pet.finish_focus(session.ends_at);
            finished.push(session);
        }
    }

    save_pet(conn, &pet)?;
    Ok((pet, finished))
}

fn load_pet(conn: &Connection) -> Result<Pet> {
    Ok(conn.query_row(
        "SELECT name, species, xp, satiety, mood, last_updated_at, last_interaction_at
           FROM pet_state WHERE id = 1",
        [],
        |r| {
            Ok(Pet {
                name: r.get(0)?,
                species: r.get(1)?,
                xp: r.get(2)?,
                satiety: r.get(3)?,
                mood: r.get(4)?,
                last_updated_at: ts_col(r, 5)?,
                last_interaction_at: ts_col(r, 6)?,
            })
        },
    )?)
}

fn save_pet(conn: &Connection, pet: &Pet) -> Result<()> {
    conn.execute(
        "UPDATE pet_state
            SET level = ?1, xp = ?2, satiety = ?3, mood = ?4,
                last_updated_at = ?5, last_interaction_at = ?6
          WHERE id = 1",
        params![
            pet.level(),
            pet.xp,
            pet.satiety,
            pet.mood,
            format_ts(&pet.last_updated_at),
            format_ts(&pet.last_interaction_at),
        ],
    )?;
    Ok(())
}

fn open_focus_sessions(conn: &Connection) -> Result<Vec<FocusSession>> {
    let mut stmt = conn.prepare(
        "SELECT id, started_at, duration_minutes, ends_at FROM focus_sessions
          WHERE completed_at IS NULL AND cancelled_at IS NULL
          ORDER BY id",
    )?;
    let sessions = stmt
        .query_map([], |r| {
            Ok(FocusSession {
                id: r.get(0)?,
                started_at: ts_col(r, 1)?,
                duration_minutes: r.get(2)?,
                ends_at: ts_col(r, 3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(sessions)
}

/// The running session. Call after `tick`, which closes expired ones.
fn active_focus(conn: &Connection) -> Result<Option<FocusSession>> {
    Ok(open_focus_sessions(conn)?.into_iter().next())
}

fn todo_from_row(r: &Row) -> rusqlite::Result<Todo> {
    Ok(Todo {
        id: r.get(0)?,
        title: r.get(1)?,
        is_done: r.get(2)?,
        created_at: ts_col(r, 3)?,
        completed_at: opt_ts_col(r, 4)?,
    })
}

fn ts_col(r: &Row, idx: usize) -> rusqlite::Result<Timestamp> {
    let s: String = r.get(idx)?;
    DateTime::parse_from_rfc3339(&s)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
}

fn opt_ts_col(r: &Row, idx: usize) -> rusqlite::Result<Option<Timestamp>> {
    let s: Option<String> = r.get(idx)?;
    s.map(|s| {
        DateTime::parse_from_rfc3339(&s)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
    })
    .transpose()
}

/// `"#Dev Ops"` -> `"Dev-Ops"`; empty -> `"general"`.
fn normalize_tag(tag: Option<&str>) -> String {
    let tag = tag.unwrap_or_default().trim().trim_start_matches('#').trim();
    if tag.is_empty() {
        return DEFAULT_TAG.to_string();
    }
    tag.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Turn free text into a safe FTS5 query: each word is quoted (so FTS
/// operators and punctuation in user input can't cause syntax errors) and
/// prefix-matched.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempHome(std::path::PathBuf);
    impl TempHome {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "brainpet-test-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
        fn open(&self) -> BrainPet {
            BrainPet::open_at(Paths::new(&self.0)).unwrap()
        }
    }
    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn note_saves_to_db_and_vault() {
        let home = TempHome::new("note");
        let mut bp = home.open();
        let (note, r) = bp.add_note("  Cek optimasi query SQLite\nbaris dua ", Some("#dev")).unwrap();
        assert_eq!(note.tag, "dev");
        assert_eq!(r.xp_gained, 10);
        let md = std::fs::read_to_string(
            bp.paths().vault().join(format!("{}.md", note.created_at.format("%Y-%m-%d"))),
        )
        .unwrap();
        assert!(md.starts_with("# "));
        assert!(md.contains("#dev Cek optimasi query SQLite\n  baris dua\n"));
        assert!(bp.add_note("   ", None).is_err());
        assert_eq!(bp.status().unwrap().notes_today, 1);
    }

    #[test]
    fn todo_lifecycle() {
        let home = TempHome::new("todo");
        let mut bp = home.open();
        let t = bp.add_todo("Tulis PRD").unwrap();
        bp.add_todo("Review").unwrap();
        assert_eq!(bp.list_todos(false).unwrap().len(), 2);
        let (done, r) = bp.complete_todo(t.id).unwrap();
        assert!(done.is_done && done.completed_at.is_some());
        assert_eq!(r.xp_gained, 25);
        assert!(matches!(bp.complete_todo(t.id), Err(Error::TodoAlreadyDone(_))));
        assert!(matches!(bp.complete_todo(999), Err(Error::TodoNotFound(999))));
        assert_eq!(bp.list_todos(false).unwrap().len(), 1);
        assert_eq!(bp.list_todos(true).unwrap().len(), 2);
        assert_eq!(bp.status().unwrap().pending_todos, 1);
    }

    #[test]
    fn search_notes_and_todos() {
        let home = TempHome::new("search");
        let mut bp = home.open();
        bp.add_note("Cek optimasi query SQLite", Some("dev")).unwrap();
        bp.add_note("Beli kopi", None).unwrap();
        bp.add_todo("Optimasi index SQLite").unwrap();
        assert_eq!(bp.search("sqlite", 20).unwrap().len(), 2);
        assert_eq!(bp.search("optim sql", 20).unwrap().len(), 2);
        assert_eq!(bp.search("dev", 20).unwrap().len(), 1);
        // FTS operators and quotes in user input must not break the query.
        assert!(bp.search("\"AND OR NOT ( *", 20).unwrap().is_empty());
        assert!(bp.search("  ", 20).is_err());
    }

    #[test]
    fn focus_start_stop() {
        let home = TempHome::new("focus");
        let mut bp = home.open();
        bp.start_focus(25).unwrap();
        assert_eq!(bp.status().unwrap().state, PetState::Focusing);
        assert!(matches!(bp.start_focus(5), Err(Error::FocusActive(_))));
        assert!(bp.stop_focus().unwrap().is_some());
        assert!(bp.stop_focus().unwrap().is_none());
        assert!(bp.start_focus(0).is_err());
        assert!(bp.start_focus(MAX_FOCUS_MINUTES + 1).is_err());
    }

    #[test]
    fn expired_focus_awards_xp_once() {
        let home = TempHome::new("focus-expired");
        let mut bp = home.open();
        let past = now() - Duration::minutes(30);
        bp.conn
            .execute(
                "INSERT INTO focus_sessions (started_at, duration_minutes, ends_at) VALUES (?1, 25, ?2)",
                params![format_ts(&past), format_ts(&(past + Duration::minutes(25)))],
            )
            .unwrap();
        let s = bp.status().unwrap();
        assert_eq!(s.finished_focus.len(), 1);
        assert_eq!(s.pet.xp, 50);
        assert!(s.active_focus.is_none());
        let s = bp.status().unwrap();
        assert!(s.finished_focus.is_empty());
        assert_eq!(s.pet.xp, 50);
    }

    #[test]
    fn reopen_keeps_data_and_wal_mode() {
        let home = TempHome::new("reopen");
        {
            let mut bp = home.open();
            bp.add_note("persist me", None).unwrap();
        }
        let bp = home.open();
        let mode: String = bp
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(bp.search("persist", 5).unwrap().len(), 1);
        assert!(bp.paths().config().exists());
    }

    #[test]
    fn concurrent_writers_do_not_lose_notes() {
        const WRITERS: usize = 8;
        const NOTES_EACH: usize = 10;

        let home = TempHome::new("concurrent");
        // One connection per thread, like the CLI and widget running at once.
        let connections: Vec<_> = (0..WRITERS).map(|_| home.open()).collect();
        let barrier = std::sync::Barrier::new(WRITERS);
        std::thread::scope(|scope| {
            for mut bp in connections {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for _ in 0..NOTES_EACH {
                        bp.add_note("parallel", None).unwrap();
                    }
                });
            }
        });

        let total = WRITERS * NOTES_EACH;
        let mut bp = home.open();
        assert_eq!(bp.search("parallel", 1000).unwrap().len(), total);
        // No reward was lost to a stale read of the pet, either.
        assert_eq!(bp.status().unwrap().pet.xp as usize, total * 10);
    }

    #[test]
    fn tag_normalization() {
        assert_eq!(normalize_tag(None), "general");
        assert_eq!(normalize_tag(Some("  # ")), "general");
        assert_eq!(normalize_tag(Some("#Dev Ops")), "Dev-Ops");
    }
}
