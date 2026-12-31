//! What a launch checks of a database, `history.db` and `meetings.db` alike.
//!
//! The tables are checked before anything reads them, since a damaged one
//! sets the file aside. The search indexes hold nothing of their own and take
//! most of the time a whole check needs (85 % with a year of meetings), so
//! they are checked behind the launch, with what else the first check left
//! out, and a damaged one is built again.

use anyhow::Result;
use log::{error, info, warn};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// How long the check behind the launch may read at a stretch. Nothing is
/// written to the database meanwhile, and a write gives up after 5 s.
const STRETCH: Duration = Duration::from_secs(2);
/// Between two stretches, for the writes that waited.
const PAUSE: Duration = Duration::from_secs(1);
/// A check cut short starts again, on pages the system now has in memory, so
/// it gets further each time.
const STRETCHES: u32 = 10;

/// What the check behind the launch found.
#[derive(Debug, PartialEq, Eq)]
enum Rest {
    Sound,
    /// A search index was damaged and is built again.
    Repaired,
    /// Damaged beyond the indexes: the next launch checks everything first.
    Damaged,
}

/// An error of SQLite's `SQLITE_CORRUPT` kind when a table of the database is
/// damaged, or the file is no database at all.
pub(crate) fn check_tables(conn: &Connection, db_path: &Path) -> Result<()> {
    // An earlier launch found damage that this check does not see.
    match fs::remove_file(damage_marker(db_path)) {
        Ok(()) => return sound(check(conn, None)?),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            warn!("Cannot remove the damage marker: {error}");
            return sound(check(conn, None)?);
        }
    }
    for table in tables(conn, "table")? {
        sound(check(conn, Some(&table))?)?;
    }
    Ok(())
}

/// Checks the rest of the database at `db_path` on a thread of its own.
pub(crate) fn check_rest_in_background(db_path: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("database-check".into())
        .spawn(move || {
            let name = db_path.file_name().unwrap_or_default().to_string_lossy();
            match check_rest(&db_path) {
                Ok(Rest::Sound) => {}
                Ok(Rest::Repaired) => info!("Built the damaged search indexes of {name} again"),
                Ok(Rest::Damaged) => {
                    error!("Database {name} is damaged; the next launch sets it aside")
                }
                Err(error) => warn!("Cannot check {name}: {error:#}"),
            }
        });
    if let Err(error) = spawned {
        warn!("Cannot start the database check: {error}");
    }
}

fn check_rest(db_path: &Path) -> Result<Rest> {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let Some(damage) = check_in_stretches(&conn, STRETCH, PAUSE)? else {
        return Ok(Rest::Sound);
    };
    warn!("Database damage: {damage}");
    let rebuilt = tables(&conn, "virtual")?.iter().try_for_each(|index| {
        let index = quoted(index);
        conn.execute(
            &format!("INSERT INTO {index}({index}) VALUES ('rebuild')"),
            [],
        )
        .map(|_| ())
    });
    if let Err(error) = &rebuilt {
        warn!("Cannot build a search index again: {error}");
    }
    if rebuilt.is_ok() && check_in_stretches(&conn, STRETCH, PAUSE)?.is_none() {
        return Ok(Rest::Repaired);
    }
    fs::write(damage_marker(db_path), b"")?;
    Ok(Rest::Damaged)
}

/// `check` of the whole file, never reading longer than `stretch`. An error
/// when no stretch was long enough.
fn check_in_stretches(
    conn: &Connection,
    stretch: Duration,
    pause: Duration,
) -> rusqlite::Result<Option<String>> {
    let mut found = interrupted_after(conn, stretch, || check(conn, None));
    for _ in 1..STRETCHES {
        if !is_interrupted(&found) {
            break;
        }
        std::thread::sleep(pause);
        found = interrupted_after(conn, stretch, || check(conn, None));
    }
    found
}

fn is_interrupted<T>(result: &rusqlite::Result<T>) -> bool {
    result.as_ref().is_err_and(|error| {
        error.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted)
    })
}

/// Runs `work` on `conn` and interrupts it once it took `limit`.
fn interrupted_after<T>(conn: &Connection, limit: Duration, work: impl FnOnce() -> T) -> T {
    let interrupt = conn.get_interrupt_handle();
    let (done, waiting) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            if waiting.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                interrupt.interrupt();
            }
        });
        let result = work();
        drop(done);
        result
    })
}

/// The first damage SQLite finds in `table`, or in the whole file. Some
/// damage it tells in the answer, some stops the check with an error.
fn check(conn: &Connection, table: Option<&str>) -> rusqlite::Result<Option<String>> {
    let of = table.map(|name| format!("({})", quoted(name)));
    let found = conn.query_row(
        &format!("PRAGMA quick_check{}", of.unwrap_or_default()),
        [],
        |row| row.get::<_, String>(0),
    );
    match found {
        Ok(answer) => Ok((answer != "ok").then_some(answer)),
        Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseCorrupt) => {
            Ok(Some(error.to_string()))
        }
        Err(error) => Err(error),
    }
}

fn sound(damage: Option<String>) -> Result<()> {
    match damage {
        None => Ok(()),
        Some(damage) => Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some(damage),
        )
        .into()),
    }
}

/// The names of the tables of one kind: "table" for those that hold rows of
/// their own, SQLite's included, "virtual" for the search indexes, whose own
/// storage is of the kind "shadow".
fn tables(conn: &Connection, kind: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = ?1")?
        .query_map([kind], |row| row.get(0))?
        .collect()
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn damage_marker(db_path: &Path) -> PathBuf {
    let mut name = db_path.file_name().unwrap_or_default().to_owned();
    name.push(".damaged");
    db_path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom, Write};

    const ROWS: u32 = 400;

    /// A database of the app's shape: a table and its search index.
    fn database(dir: &Path) -> PathBuf {
        let path = dir.join("library.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE entries (id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL);
             CREATE INDEX by_text ON entries(text);
             CREATE VIRTUAL TABLE entries_fts USING fts5(
                 text, content='entries', content_rowid='id', prefix='2 3'
             );
             CREATE TRIGGER entries_insert AFTER INSERT ON entries BEGIN
                 INSERT INTO entries_fts(rowid, text) VALUES (new.id, new.text);
             END;",
        )
        .unwrap();
        let transaction = conn.unchecked_transaction().unwrap();
        for row in 0..ROWS {
            transaction
                .execute(
                    "INSERT INTO entries(text) VALUES (?1)",
                    [format!(
                        "needle number{row} {}",
                        "words of a dictation ".repeat(5)
                    )],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
        path
    }

    /// Writes over the first page of the table or index `name`.
    fn damage(path: &Path, name: &str) {
        let conn = Connection::open(path).unwrap();
        let size: u32 = conn
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap();
        let page: u32 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_schema WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        drop(conn);
        let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
        let at = u64::from(page - 1) * u64::from(size);
        file.seek(SeekFrom::Start(at)).unwrap();
        file.write_all(&vec![0xA5; size as usize]).unwrap();
    }

    fn launch(path: &Path) -> Result<()> {
        check_tables(&Connection::open(path)?, path)
    }

    fn found(path: &Path, word: &str) -> u32 {
        Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM entries_fts WHERE entries_fts MATCH ?1",
                [word],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn a_sound_database_passes_both_checks() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Sound);
        assert!(!damage_marker(&path).exists());
    }

    #[test]
    fn a_new_database_passes() {
        let dir = tempfile::tempdir().unwrap();
        launch(&dir.path().join("new.db")).unwrap();
    }

    #[test]
    fn a_damaged_table_or_index_fails_the_launch_check() {
        for name in ["entries", "by_text"] {
            let dir = tempfile::tempdir().unwrap();
            let path = database(dir.path());
            damage(&path, name);
            let error = launch(&path).expect_err(name);
            let error = error.downcast_ref::<rusqlite::Error>().expect(name);
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseCorrupt),
                "{name}"
            );
        }
    }

    /// The damage does not hide the library: the launch goes on, and the
    /// search finds everything again.
    #[test]
    fn a_damaged_search_index_is_built_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        let conn = Connection::open(&path).unwrap();
        let block: i64 = conn
            .query_row("SELECT MAX(id) FROM entries_fts_data", [], |row| row.get(0))
            .unwrap();
        conn.execute(
            "UPDATE entries_fts_data SET block = zeroblob(length(block)) WHERE id = ?1",
            [block],
        )
        .unwrap();
        drop(conn);

        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Repaired);
        assert_eq!(found(&path, "needle"), ROWS);
        assert_eq!(found(&path, "number399"), 1);
        assert_eq!(check_rest(&path).unwrap(), Rest::Sound);
        assert!(!damage_marker(&path).exists());
    }

    /// Damage that no rebuild repairs and the launch check does not see is
    /// left to the next launch, which then checks the whole file.
    #[test]
    fn other_damage_fails_the_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage(&path, "entries_fts_data");

        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Damaged);
        assert!(damage_marker(&path).exists());
        assert!(launch(&path).is_err());
        // The file that replaces it starts without the marker.
        assert!(!damage_marker(&path).exists());
    }

    /// SQLite cannot even open this index: the check ends with an error.
    #[test]
    fn damage_that_stops_the_check_fails_the_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage(&path, "entries_fts_config");
        let answer = Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0));
        assert!(answer.is_err(), "{answer:?}");

        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Damaged);
        assert!(launch(&path).is_err());
    }

    /// A check never holds the writers back longer than a stretch, and gives
    /// up when no stretch is long enough.
    #[test]
    fn long_work_on_the_database_is_interrupted() {
        let conn = Connection::open_in_memory().unwrap();
        let endless = || {
            conn.query_row(
                "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n)
                 SELECT COUNT(*) FROM n",
                [],
                |row| row.get::<_, i64>(0),
            )
        };
        let cut = interrupted_after(&conn, Duration::from_millis(20), endless);
        assert!(is_interrupted(&cut), "{cut:?}");
        // The connection goes on, and work that is quick enough is not cut.
        let checked = check_in_stretches(&conn, Duration::from_secs(60), Duration::ZERO);
        assert_eq!(checked.unwrap(), None);
    }
}
