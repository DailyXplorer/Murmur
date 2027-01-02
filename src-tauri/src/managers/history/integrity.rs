//! What a launch checks of a database, `history.db` and `meetings.db` alike.
//!
//! The tables are checked before anything reads them, since a damaged one
//! sets the file aside. The search indexes hold nothing of their own and take
//! most of the time a whole check needs (85 % with a year of meetings), so
//! they are checked behind the launch, with what else the first check left
//! out, and damaged ones are made again. The launch only tries whether each
//! still takes a row: one that does not would refuse every row saved.

use anyhow::Result;
use log::{error, info, warn};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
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
    /// The search indexes were damaged and are made again.
    Repaired,
    /// Damaged beyond the indexes: the next launch checks everything first.
    Damaged,
}

/// An error of SQLite's `SQLITE_CORRUPT` kind when a table of the database is
/// damaged, or the file is no database at all. A search index that takes no
/// more rows is repaired here.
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
    if let Err(error) = try_indexes(conn) {
        warn!("A search index takes no more rows: {error}");
        match repair(conn) {
            Ok(()) => info!("Made the search indexes again"),
            Err(error) if is_corrupt(&error) => return Err(error.into()),
            // A full disk, say: the check behind the launch tries again.
            Err(error) => warn!("Cannot make the search indexes again: {error}"),
        }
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
                Ok(Rest::Repaired) => info!("Made the damaged search indexes of {name} again"),
                Ok(Rest::Damaged) => {
                    error!("Database {name} is damaged; the next launch sets it aside")
                }
                Err(error) => warn!("Cannot check or repair {name}: {error:#}"),
            }
        });
    if let Err(error) = spawned {
        warn!("Cannot start the database check: {error}");
    }
}

fn check_rest(db_path: &Path) -> Result<Rest> {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let Some(damage) = check_in_stretches(&conn)? else {
        return Ok(Rest::Sound);
    };
    warn!("Database damage: {damage}");
    match repair(&conn) {
        Ok(()) if check_in_stretches(&conn)?.is_none() => return Ok(Rest::Repaired),
        Ok(()) => {}
        Err(error) if is_corrupt(&error) => warn!("Cannot repair it: {error}"),
        // A full disk or a busy database says nothing of the damage: the
        // next launch finds it again and tries again.
        Err(error) => return Err(error.into()),
    }
    fs::write(damage_marker(db_path), b"")?;
    Ok(Rest::Damaged)
}

/// Adds a row to every search index, as each row saved does, and takes it
/// back.
fn try_indexes(conn: &Connection) -> rusqlite::Result<()> {
    // Rolled back when dropped.
    let _transaction = conn.unchecked_transaction()?;
    for index in tables(conn, "virtual")? {
        let column: String =
            conn.query_row("SELECT name FROM pragma_table_info(?1)", [&index], |row| {
                row.get(0)
            })?;
        let (index, column) = (quoted(&index), quoted(&column));
        conn.execute(
            &format!("INSERT INTO {index}(rowid, {column}) VALUES (?1, 'word')"),
            [i64::MAX],
        )?;
    }
    // FTS5 keeps new rows in memory until here.
    conn.execute_batch("SAVEPOINT written")
}

/// Makes the search indexes again, from the tables they index. A row saved
/// meanwhile waits, and gives up after 5 s: a library of 120,000 dictations or
/// 360,000 turns takes longer than that.
fn repair(conn: &Connection) -> rusqlite::Result<()> {
    make_indexes_again(conn)?;
    // Leaves out the pages of the old indexes, which nothing names any more.
    conn.execute_batch("VACUUM")?;
    // It may number the rows of a table without a key of its own again.
    for index in tables(conn, "virtual")? {
        fill(conn, &index)?;
    }
    Ok(())
}

/// Replaces every search index by a new one, in one transaction. Nothing of
/// the old ones is read, as `DROP TABLE` and even FTS5's 'rebuild' do and
/// fail on a lost page.
fn make_indexes_again(conn: &Connection) -> rusqlite::Result<()> {
    let make = || {
        let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let indexes: Vec<(String, String)> = conn
            .prepare(
                "SELECT name, sql FROM sqlite_schema
                 WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL TABLE%'",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let storage = tables(conn, "shadow")?;
        conn.execute_batch("PRAGMA writable_schema = ON")?;
        for name in indexes.iter().map(|(name, _)| name).chain(&storage) {
            conn.execute("DELETE FROM sqlite_schema WHERE tbl_name = ?1", [name])?;
        }
        conn.execute_batch("PRAGMA writable_schema = RESET")?;
        for (name, sql) in &indexes {
            conn.execute_batch(sql)?;
            fill(conn, name)?;
        }
        transaction.commit()
    };
    let made = make();
    if made.is_err() {
        // The connection may still go by the schema that was rolled back.
        conn.execute_batch("PRAGMA writable_schema = RESET")?;
    }
    made
}

/// Fills a search index from the table it indexes.
fn fill(conn: &Connection, index: &str) -> rusqlite::Result<()> {
    let index = quoted(index);
    conn.execute(
        &format!("INSERT INTO {index}({index}) VALUES ('rebuild')"),
        [],
    )?;
    Ok(())
}

/// `check` of the whole file, never reading longer than `STRETCH`. An error
/// when no stretch was long enough.
fn check_in_stretches(conn: &Connection) -> rusqlite::Result<Option<String>> {
    in_stretches(conn, STRETCH, PAUSE, || check(conn, None))
}

/// Starts `work` on `conn` again each time it took longer than `stretch`.
fn in_stretches<T>(
    conn: &Connection,
    stretch: Duration,
    pause: Duration,
    work: impl Fn() -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let mut found = interrupted_after(conn, stretch, &work);
    for _ in 1..STRETCHES {
        if !is_interrupted(&found) {
            break;
        }
        std::thread::sleep(pause);
        found = interrupted_after(conn, stretch, &work);
    }
    found
}

fn is_corrupt(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseCorrupt)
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
        Err(error) if is_corrupt(&error) => Ok(Some(error.to_string())),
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

    /// A database of the app's shape: a table and its search index, and a
    /// table without a key of its own, some rows of which are gone.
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
             END;
             CREATE TABLE turns (entry INTEGER, text TEXT);
             CREATE VIRTUAL TABLE turns_fts USING fts5(
                 text, content='turns', content_rowid='rowid', prefix='2 3'
             );
             CREATE TRIGGER turns_insert AFTER INSERT ON turns BEGIN
                 INSERT INTO turns_fts(rowid, text) VALUES (new.rowid, new.text);
             END;
             CREATE TRIGGER turns_delete AFTER DELETE ON turns BEGIN
                 INSERT INTO turns_fts(turns_fts, rowid, text)
                 VALUES ('delete', old.rowid, old.text);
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
            transaction
                .execute(
                    "INSERT INTO turns VALUES (?1, ?2)",
                    (row, format!("turn{row}")),
                )
                .unwrap();
        }
        transaction
            .execute("DELETE FROM turns WHERE entry % 3 = 0", [])
            .unwrap();
        transaction.commit().unwrap();
        path
    }

    /// Adds an entry, as a dictation does.
    fn save(path: &Path) -> rusqlite::Result<usize> {
        let conn = Connection::open(path)?;
        conn.execute("INSERT INTO entries(text) VALUES ('new words')", [])
    }

    /// Every row is found, under its own number, and new ones are taken.
    fn assert_whole(path: &Path, case: &str) {
        assert_eq!(launch(path).map_err(|e| e.to_string()), Ok(()), "{case}");
        assert_eq!(check_rest(path).unwrap(), Rest::Sound, "{case}");
        assert!(!damage_marker(path).exists(), "{case}");
        assert_eq!(found(path, "needle"), ROWS, "{case}");
        assert_eq!(found(path, "number399"), 1, "{case}");
        let entry: i64 = Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT entry FROM turns WHERE rowid =
                     (SELECT rowid FROM turns_fts WHERE turns_fts MATCH 'turn398')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(entry, 398, "{case}");
        assert_eq!(save(path), Ok(1), "{case}");
    }

    /// Writes over the first page of the table or index `name`.
    fn damage(path: &Path, name: &str) {
        let page: u32 = Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT rootpage FROM sqlite_schema WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        lose_page(path, page);
    }

    fn lose_page(path: &Path, page: u32) {
        let size: u32 = Connection::open(path)
            .unwrap()
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap();
        let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
        let at = u64::from(page - 1) * u64::from(size);
        file.seek(SeekFrom::Start(at)).unwrap();
        file.write_all(&vec![0xA5; size as usize]).unwrap();
    }

    /// Empties the last list of words of the index.
    fn damage_words(path: &Path) {
        let changed = Connection::open(path)
            .unwrap()
            .execute(
                "UPDATE entries_fts_data SET block = zeroblob(length(block))
                 WHERE id = (SELECT MAX(id) FROM entries_fts_data)",
                [],
            )
            .unwrap();
        assert_eq!(changed, 1);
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
        damage_words(&path);
        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Repaired);
        assert_whole(&path, "a word list of zeros");
    }

    /// Whichever page of an index is lost, the entries saved from the launch
    /// on are kept, and the search finds everything again.
    #[test]
    fn a_lost_page_of_a_search_index_costs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        let conn = Connection::open(&path).unwrap();
        let pages: Vec<(u32, String)> = conn
            .prepare("SELECT pageno, name FROM dbstat WHERE name LIKE '%\\_fts\\_%' ESCAPE '\\'")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(pages.len() > 20, "{pages:?}");
        drop(conn);
        let good = fs::read(&path).unwrap();
        for (page, name) in pages {
            let case = format!("page {page} of {name}");
            fs::write(&path, &good).unwrap();
            lose_page(&path, page);
            launch(&path).expect(&case);
            assert_eq!(save(&path), Ok(1), "{case}");
            assert_ne!(check_rest(&path).unwrap(), Rest::Damaged, "{case}");
            assert_whole(&path, &case);
        }
    }

    /// SQLite cannot even open this index: the launch makes it again before
    /// anything is saved.
    #[test]
    fn an_index_that_takes_no_more_rows_is_made_again_at_launch() {
        for name in ["entries_fts_config", "entries_fts_data", "turns_fts_idx"] {
            let dir = tempfile::tempdir().unwrap();
            let path = database(dir.path());
            damage(&path, name);
            launch(&path).expect(name);
            assert_whole(&path, name);
        }
    }

    /// The library is busy: nothing says that the damage is beyond repair.
    #[test]
    fn a_repair_that_had_to_wait_is_tried_again_at_the_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage_words(&path);
        launch(&path).unwrap();

        let busy = Connection::open(&path).unwrap();
        busy.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(check_rest(&path).is_err());
        assert!(!damage_marker(&path).exists());
        drop(busy);

        launch(&path).unwrap();
        assert_eq!(check_rest(&path).unwrap(), Rest::Repaired);
        assert_whole(&path, "after the wait");
    }

    /// Nor does a launch that cannot repair the indexes lose the library.
    #[test]
    fn a_launch_that_cannot_repair_an_index_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage(&path, "entries_fts_config");

        let busy = Connection::open(&path).unwrap();
        busy.execute_batch("BEGIN IMMEDIATE").unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.busy_timeout(Duration::ZERO).unwrap();
        check_tables(&conn, &path).unwrap();
        drop((busy, conn));

        assert_eq!(check_rest(&path).unwrap(), Rest::Repaired);
        assert_whole(&path, "once it could be repaired");
    }

    /// Damage to a table since the launch is left to the next one, which then
    /// checks the whole file.
    #[test]
    fn a_table_damaged_behind_the_launch_fails_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        launch(&path).unwrap();
        damage(&path, "entries");

        assert_eq!(check_rest(&path).unwrap(), Rest::Damaged);
        assert!(damage_marker(&path).exists());
        assert!(launch(&path).is_err());
        // The file that replaces it starts without the marker.
        assert!(!damage_marker(&path).exists());
    }

    /// The launch check does not look at the words of an index; the marker an
    /// earlier launch left makes it look at the whole file.
    #[test]
    fn the_marker_makes_the_launch_check_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage_words(&path);
        launch(&path).unwrap();

        fs::write(damage_marker(&path), b"").unwrap();
        let error = launch(&path).unwrap_err();
        assert!(is_corrupt(error.downcast_ref().unwrap()), "{error}");
        assert!(!damage_marker(&path).exists());
    }

    /// Saves a dictation while the check behind the launch reads, and returns
    /// what the check found.
    fn check_while_saving(path: &Path) -> Rest {
        // Each of these rows takes milliseconds to check: read in one go, they
        // hold the database for longer than a save waits.
        Connection::open(path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE slow (size INTEGER CHECK (
                     instr(hex(zeroblob(size * 2)), hex(zeroblob(size)) || '1') = 0
                 ));
                 PRAGMA ignore_check_constraints = ON;
                 WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 3000)
                 INSERT INTO slow SELECT 10000 FROM n;",
            )
            .unwrap();
        std::thread::scope(|scope| {
            let check = scope.spawn(|| check_rest(path).unwrap());
            let conn = Connection::open(path).unwrap();
            conn.busy_timeout(Duration::ZERO).unwrap();
            // A reader refuses the second lock only, a repair both.
            let reading = || {
                conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK").is_ok()
                    && conn.execute_batch("BEGIN EXCLUSIVE; ROLLBACK").is_err()
            };
            // Twice in a row: opening the file reads too, for a moment.
            let mut times = 0;
            while times < 2 {
                assert!(!check.is_finished(), "the check read too little");
                std::thread::sleep(Duration::from_millis(20));
                times = if reading() { times + 1 } else { 0 };
            }
            assert_eq!(save(path), Ok(1));
            assert!(!check.is_finished(), "the check was never cut short");
            // Leaves the next stretch little to read.
            Connection::open(path)
                .unwrap()
                .execute("DELETE FROM slow", [])
                .unwrap();
            check.join().unwrap()
        })
    }

    /// A dictation that ends while the check behind the launch reads waits for
    /// the stretch, and is saved before it gives up.
    #[test]
    fn a_row_saved_during_a_stretch_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        assert_eq!(check_while_saving(&path), Rest::Sound);
    }

    /// So is one that ends while the check reads again what it repaired. A
    /// lost page ends the first reading at once.
    #[test]
    fn a_row_saved_after_a_repair_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        damage(&path, "turns_fts_idx");
        assert_eq!(check_while_saving(&path), Rest::Repaired);
    }

    /// A check never holds the writers back longer than a stretch, starts
    /// again after one that was too short, and gives up when all are.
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
        // The connection goes on.
        assert_eq!(check_in_stretches(&conn).unwrap(), None);

        let tries = std::cell::Cell::new(0);
        let work = |quick_from: u32| {
            tries.set(tries.get() + 1);
            if tries.get() < quick_from {
                endless()
            } else {
                Ok(0)
            }
        };
        let stretch = Duration::from_millis(20);
        let done = in_stretches(&conn, stretch, Duration::ZERO, || work(3));
        assert_eq!((done.unwrap(), tries.take()), (0, 3));
        let cut = in_stretches(&conn, stretch, Duration::ZERO, || work(u32::MAX));
        assert!(is_interrupted(&cut), "{cut:?}");
        assert_eq!(tries.get(), STRETCHES);
    }
}
