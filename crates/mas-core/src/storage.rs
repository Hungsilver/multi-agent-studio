//! SQLite storage shared by all modules.
//!
//! - One file, WAL journal, foreign keys on, `synchronous=NORMAL` (durable on
//!   commit under WAL, without an fsync per statement).
//! - Pooled connections; all work runs on the blocking pool so async tasks
//!   never stall on disk.
//! - Each module owns its migrations, applied once and recorded in `_migrations`.

use std::path::Path;

use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;

use crate::error::{AppError, Result};

/// A migration owned by a module: `id` must be globally unique, e.g. `"ai/001_init"`.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub id: &'static str,
    pub sql: &'static str,
}

#[derive(Clone)]
pub struct Storage {
    pool: Pool<SqliteConnectionManager>,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::with_manager(SqliteConnectionManager::file(path), 8)
    }

    /// Shared in-memory database, for tests.
    pub fn in_memory() -> Result<Self> {
        let name = format!("file:mas-{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
        let mgr = SqliteConnectionManager::file(name).with_flags(
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
                | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        );
        Self::with_manager(mgr, 4)
    }

    fn with_manager(mgr: SqliteConnectionManager, size: u32) -> Result<Self> {
        let mgr = mgr.with_init(|c| {
            c.execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=NORMAL;
                 PRAGMA foreign_keys=ON;
                 PRAGMA busy_timeout=5000;
                 PRAGMA temp_store=MEMORY;",
            )
        });
        let pool = Pool::builder().max_size(size).build(mgr)?;
        let s = Self { pool };
        s.sync(|c| {
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS _migrations (
                    id TEXT PRIMARY KEY,
                    applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
                 );",
            )?;
            Ok(())
        })?;
        Ok(s)
    }

    /// Apply the given migrations that have not run yet, each in its own transaction.
    pub fn migrate(&self, migrations: &[Migration]) -> Result<()> {
        self.sync(|c| {
            for m in migrations {
                let done: bool = c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM _migrations WHERE id = ?1)",
                    [m.id],
                    |r| r.get(0),
                )?;
                if done {
                    continue;
                }
                let tx = c.transaction()?;
                tx.execute_batch(m.sql).map_err(|e| {
                    AppError::new("MIGRATION", format!("Migration {} thất bại: {e}", m.id))
                })?;
                tx.execute("INSERT INTO _migrations(id) VALUES (?1)", [m.id])?;
                tx.commit()?;
                tracing::info!(id = m.id, "migration applied");
            }
            Ok(())
        })
    }

    /// Run synchronously on the calling thread. Use only at startup or in tests.
    pub fn sync<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut c = self.pool.get()?;
        f(&mut c)
    }

    /// Run on Tokio's blocking pool.
    pub async fn run<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            let mut c = pool.get()?;
            f(&mut c)
        })
        .await?
    }

    /// Run inside one transaction on the blocking pool.
    pub async fn tx<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T> + Send + 'static,
    {
        self.run(move |c| {
            let tx = c.transaction()?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &[Migration] = &[
        Migration { id: "t/001", sql: "CREATE TABLE a(x INTEGER);" },
        Migration { id: "t/002", sql: "INSERT INTO a VALUES (1);" },
    ];

    #[tokio::test]
    async fn migrations_run_once() {
        let s = Storage::in_memory().unwrap();
        s.migrate(M).unwrap();
        s.migrate(M).unwrap();
        let n: i64 = s.run(|c| Ok(c.query_row("SELECT COUNT(*) FROM a", [], |r| r.get(0))?)).await.unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn failed_transaction_rolls_back() {
        let s = Storage::in_memory().unwrap();
        s.migrate(M).unwrap();
        let r: Result<()> = s
            .tx(|t| {
                t.execute("INSERT INTO a VALUES (2)", [])?;
                Err(AppError::invalid("stop"))
            })
            .await;
        assert!(r.is_err());
        let n: i64 = s.run(|c| Ok(c.query_row("SELECT COUNT(*) FROM a", [], |r| r.get(0))?)).await.unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn file_database_uses_wal() {
        let dir = tempfile::tempdir().unwrap();
        let s = Storage::open(&dir.path().join("x.db")).unwrap();
        let mode: String = s.sync(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?)).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
    }
}
