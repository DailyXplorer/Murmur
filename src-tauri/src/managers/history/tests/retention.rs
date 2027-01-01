use super::*;

fn delete_entries(
    conn: &Connection,
    recordings_dir: &std::path::Path,
    entries: &[(i64, String)],
) -> anyhow::Result<Vec<i64>> {
    let mut deleted = Vec::new();
    HistoryManager::delete_entries_and_files_with_conn(
        conn,
        recordings_dir,
        entries,
        &mut deleted,
    )?;
    Ok(deleted)
}

#[cfg(unix)]
#[test]
fn retention_with_symlinked_recordings_root_keeps_external_sentinel_and_removes_database_row() {
    let (_temp, recordings_dir, sentinel) = symlinked_recordings_root_with_sentinel();
    let conn = setup_conn();
    let id = insert_entry_with_file_name(&conn, "murmur-100.wav");

    let deleted = delete_entries(
        &conn,
        &recordings_dir,
        &[(id, "murmur-100.wav".to_string())],
    )
    .expect("retain history entry with symlinked recordings root");

    assert_eq!(deleted, vec![id]);
    assert_eq!(
        std::fs::read_to_string(&sentinel).expect("read external sentinel"),
        "sentinel"
    );
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .expect("count history entries");
    assert_eq!(remaining, 0);
}

#[test]
fn retention_of_invalid_recording_keeps_external_sentinel_and_removes_database_row() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let recordings_dir = temp.path().join("recordings");
    std::fs::create_dir(&recordings_dir).expect("create recordings directory");
    let sentinel = temp.path().join("sentinel.wav");
    std::fs::write(&sentinel, "sentinel").expect("write sentinel");
    let conn = setup_conn();
    let id = insert_entry_with_file_name(&conn, "../sentinel.wav");

    let deleted = delete_entries(
        &conn,
        &recordings_dir,
        &[(id, "../sentinel.wav".to_string())],
    )
    .expect("retain invalid history entry");

    assert_eq!(deleted, vec![id]);
    assert_eq!(
        std::fs::read_to_string(&sentinel).expect("read sentinel"),
        "sentinel"
    );
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .expect("count history entries");
    assert_eq!(remaining, 0);
}

#[test]
fn retention_stopped_by_an_error_still_tells_which_rows_it_deleted() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let conn = setup_conn();
    let ids: Vec<i64> = (0..3)
        .map(|index| insert_entry_with_file_name(&conn, &format!("murmur-{index}.wav")))
        .collect();
    conn.execute_batch(&format!(
        "CREATE TRIGGER refuse BEFORE DELETE ON transcription_history WHEN OLD.id = {}
         BEGIN SELECT RAISE(ABORT, 'refused'); END",
        ids[1]
    ))
    .expect("create trigger");
    let entries: Vec<(i64, String)> = ids.iter().map(|id| (*id, String::new())).collect();

    let mut deleted = Vec::new();
    let result = HistoryManager::delete_entries_and_files_with_conn(
        &conn,
        temp.path(),
        &entries,
        &mut deleted,
    );

    assert!(result.is_err());
    assert_eq!(deleted, vec![ids[0]]);
}

/// The rows are deleted in one transaction, and a recording only once its row
/// is gone for good: a transaction that cannot commit keeps both.
#[test]
fn retention_that_cannot_commit_keeps_the_rows_and_their_recordings() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let recording = temp.path().join("murmur-1.wav");
    std::fs::write(&recording, "wav").expect("write recording");
    let conn = setup_conn();
    let id = insert_entry_with_file_name(&conn, "murmur-1.wav");
    // A foreign key checked at the commit, broken by the delete.
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE holder (
             entry INTEGER REFERENCES transcription_history(id) DEFERRABLE INITIALLY DEFERRED
         );",
    )
    .expect("create the holder");
    conn.execute("INSERT INTO holder VALUES (?1)", params![id])
        .expect("hold the entry");

    let mut deleted = Vec::new();
    let result = HistoryManager::delete_entries_and_files_with_conn(
        &conn,
        temp.path(),
        &[(id, "murmur-1.wav".to_string())],
        &mut deleted,
    );

    assert!(result.is_err());
    assert!(deleted.is_empty());
    assert!(recording.exists());
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM transcription_history", [], |row| {
            row.get(0)
        })
        .expect("count history entries");
    assert_eq!(left, 1);
}

#[test]
fn retention_deletes_valid_recording_and_database_row() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let recordings_dir = temp.path().join("recordings");
    std::fs::create_dir(&recordings_dir).expect("create recordings directory");
    let recording = recordings_dir.join("murmur-100.wav");
    std::fs::write(&recording, "wav").expect("write recording");
    let conn = setup_conn();
    let id = insert_entry_with_file_name(&conn, "murmur-100.wav");

    let deleted = delete_entries(
        &conn,
        &recordings_dir,
        &[(id, "murmur-100.wav".to_string())],
    )
    .expect("retain valid history entry");

    assert_eq!(deleted, vec![id]);
    assert!(!recording.exists());
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .expect("count history entries");
    assert_eq!(remaining, 0);
}

#[test]
fn retention_keeps_an_entry_starred_after_it_was_selected() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let recordings_dir = temp.path().join("recordings");
    std::fs::create_dir(&recordings_dir).expect("create recordings directory");
    let recording = recordings_dir.join("murmur-100.wav");
    std::fs::write(&recording, "wav").expect("write recording");
    let conn = setup_conn();
    let id = insert_entry_with_file_name(&conn, "murmur-100.wav");
    // The user stars the entry between the cleanup's SELECT and its DELETE.
    conn.execute(
        "UPDATE transcription_history SET saved = 1 WHERE id = ?1",
        params![id],
    )
    .expect("star history entry");

    let deleted = delete_entries(
        &conn,
        &recordings_dir,
        &[(id, "murmur-100.wav".to_string())],
    )
    .expect("retain history entries");

    assert!(deleted.is_empty());
    assert!(recording.exists());
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .expect("count history entries");
    assert_eq!(remaining, 1);
}

#[test]
fn retention_delete_removes_dictations_from_search() {
    let (directory, conn) = history_db();
    let old = dictate(&conn, 5, "Old budget notes.");
    let kept = dictate(&conn, 9, "New budget notes.");

    let deleted = delete_entries(&conn, directory.path(), &[(old, "a.wav".to_string())]).unwrap();

    assert_eq!(deleted, [old]);
    assert_eq!(found(&conn, "budget"), [kept]);
    let indexed: i64 = conn
        .query_row("SELECT count(*) FROM history_fts_docsize", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(indexed, 1);
}
