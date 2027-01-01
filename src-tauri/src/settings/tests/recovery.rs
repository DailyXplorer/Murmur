use super::*;
use std::os::unix::fs::MetadataExt;

/// The copy is written for new settings only: each write waits for the disk,
/// and most launches find it up to date.
#[test]
fn a_launch_that_finds_the_good_copy_up_to_date_leaves_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SETTINGS_STORE_PATH);
    let copy = dir.path().join("settings_store.json.bak");
    // Every write replaces the file, and so its inode.
    let inode = || std::fs::metadata(&copy).unwrap().ino();
    let mut chosen = get_default_settings();
    std::fs::write(&path, store_bytes(&chosen)).unwrap();
    assert_eq!(recovered(&path), None);
    let first = inode();
    assert_eq!(recovered(&path), None);
    assert_eq!(inode(), first);

    chosen.history_limit = MAX_HISTORY_LIMIT;
    std::fs::write(&path, store_bytes(&chosen)).unwrap();
    assert_eq!(recovered(&path), None);
    assert_eq!(settings_in(&copy).history_limit, MAX_HISTORY_LIMIT);
}
