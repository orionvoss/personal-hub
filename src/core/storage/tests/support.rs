use super::*;

pub(super) fn fixture() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested data/hub.sqlite3");
    (directory, path)
}

pub(super) fn version(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

pub(super) fn identity(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .unwrap()
}

pub(super) fn old_database(path: &Path) -> Connection {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut connection = Connection::open(path).unwrap();
    migrate(&mut connection, &MIGRATIONS[..1]).unwrap();
    connection
        .execute(
            "INSERT INTO _storage_probe (id, value) VALUES (17, 'old fixture')",
            [],
        )
        .unwrap();
    connection
}

pub(super) fn rows(connection: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    connection
        .prepare("SELECT id, value, revision FROM _storage_probe ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}
