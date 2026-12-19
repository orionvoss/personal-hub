//! Storage connection safety and migration regressions.
use super::*;
use super::{
    migrations::{MIGRATIONS, Migration, migrate},
    open_file,
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

fn fixture() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested data/hub.sqlite3");
    (directory, path)
}

fn version(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn identity(connection: &Connection) -> i32 {
    connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .unwrap()
}

fn old_database(path: &Path) -> Connection {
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

fn rows(connection: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    connection
        .prepare("SELECT id, value, revision FROM _storage_probe ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

#[tokio::test]
async fn initializes_an_empty_file_database_and_parent_directories() {
    let (_directory, path) = fixture();
    let database = Database::open(path.clone()).await.unwrap();
    assert!(path.is_file());
    database
        .call("inspect initialized schema", |connection| {
            assert_eq!(version(connection), SCHEMA_VERSION);
            assert_eq!(identity(connection), APPLICATION_ID);
            assert!(rows(connection)?.is_empty());
            assert!(
                connection.pragma_query_value(None, "foreign_keys", |row| row.get::<_, bool>(0))?
            );
            assert_eq!(
                connection.pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                connection
                    .pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))?,
                "delete"
            );
            Ok(())
        })
        .await
        .unwrap();
    Arc::new(database).close().await.unwrap();
}

#[test]
fn rejects_future_negative_foreign_and_unversioned_schemas_without_changing_files() {
    for sql in [
        format!("PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version=99;"),
        format!("PRAGMA application_id={APPLICATION_ID}; PRAGMA user_version=-1;"),
        "PRAGMA application_id=123; PRAGMA user_version=1;".to_owned(),
        "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('preserved');"
            .to_owned(),
        "PRAGMA user_version=1;".to_owned(),
        format!("PRAGMA application_id={APPLICATION_ID};"),
    ] {
        let (_directory, path) = fixture();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(&sql).unwrap();
        connection.close().unwrap();
        let before = fs::read(&path).unwrap();
        let error = open_file(&path).unwrap_err();
        assert!(
            error.contains("unsupported database version")
                || error.contains("unrecognized database"),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn rejects_a_known_version_with_missing_expected_schema() {
    let (_directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "application_id", APPLICATION_ID)
        .unwrap();
    connection.pragma_update(None, "user_version", 2).unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(
        open_file(&path)
            .unwrap_err()
            .contains("requires the schema 23 release")
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn opening_failures_include_path_and_preserve_existing_files() {
    let (directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let corrupt = b"deliberately not a SQLite database";
    fs::write(&path, corrupt).unwrap();
    let error = Database::open(path.clone()).await.err().unwrap();
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(error.contains("not a database"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), corrupt);

    let blocking_file = directory.path().join("parent is a file");
    fs::write(&blocking_file, b"keep").unwrap();
    let error = Database::open(blocking_file.join("hub.db"))
        .await
        .err()
        .unwrap();
    assert!(error.contains("database"), "{error}");
    assert_eq!(fs::read(blocking_file).unwrap(), b"keep");
    let error = Database::open(directory.path().to_owned())
        .await
        .err()
        .unwrap();
    assert!(error.contains("not a regular file"), "{error}");
}

#[tokio::test(flavor = "current_thread")]
async fn sql_runs_on_a_blocking_worker_and_connection_can_be_closed() {
    let (_directory, path) = fixture();
    let runtime_thread = std::thread::current().id();
    let database = Database::open(path).await.unwrap();
    let sql_thread = database
        .call("check SQL thread", |_| Ok(std::thread::current().id()))
        .await
        .unwrap();
    assert_ne!(runtime_thread, sql_thread);
    Arc::new(database).close().await.unwrap();
}

#[test]
fn rejects_current_version_with_missing_sync_schema_without_repairing_it() {
    let (_directory, path) = fixture();
    let connection = open_file(&path).unwrap();
    connection
        .execute_batch("DROP TABLE sync_requests;")
        .unwrap();
    connection.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert!(open_file(&path).unwrap_err().contains(&format!(
        "schema does not match database version {SCHEMA_VERSION}"
    )));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn refuses_initialized_old_databases_without_changing_them() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
    let before = rows(&connection).unwrap();
    connection.close().unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(
        open_file(&path)
            .unwrap_err()
            .contains("requires the schema 23 release")
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(rows(&Connection::open(&path).unwrap()).unwrap(), before);
}

const FAILING_MIGRATION: Migration = Migration {
    version: 3,
    name: "test_only_failure",
    sql: "CREATE TABLE partial_fixture (value TEXT);
          INSERT INTO partial_fixture VALUES ('must roll back');
          UPDATE _storage_probe SET value='must roll back';
          INSERT INTO table_that_does_not_exist VALUES (1);",
};

#[test]
fn failed_migration_rolls_back_all_pending_versions_and_retains_old_data() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    let error = migrate(
        &mut connection,
        &[MIGRATIONS[0], MIGRATIONS[1], FAILING_MIGRATION],
    )
    .unwrap_err();
    assert!(error.contains("test_only_failure"), "{error}");
    assert!(connection.is_autocommit());
    connection.close().unwrap();

    let connection = Connection::open(&path).unwrap();
    assert_eq!(version(&connection), 1);
    assert_eq!(identity(&connection), APPLICATION_ID);
    assert_eq!(
        connection
            .query_row("SELECT value FROM _storage_probe WHERE id=17", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "old fixture"
    );
    assert!(!connection.table_exists(None, "partial_fixture").unwrap());
    assert!(
        !connection
            .column_exists(None, "_storage_probe", "revision")
            .unwrap()
    );
    connection.close().unwrap();
    assert!(
        open_file(&path)
            .unwrap_err()
            .contains("requires the schema 23 release")
    );
}

#[test]
fn failed_first_initialization_leaves_no_schema_or_version_marker() {
    let (_directory, path) = fixture();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut connection = Connection::open(&path).unwrap();
    assert!(
        migrate(
            &mut connection,
            &[MIGRATIONS[0], MIGRATIONS[1], FAILING_MIGRATION]
        )
        .is_err()
    );
    connection.close().unwrap();

    let connection = Connection::open(&path).unwrap();
    assert_eq!(version(&connection), 0);
    assert_eq!(identity(&connection), 0);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(path.is_file());
}

#[test]
fn deadline_migration_failure_rolls_back_all_pending_four_through_eight() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
    connection
        .execute(
            "UPDATE _storage_probe SET value='retained',revision=3 WHERE id=17",
            [],
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    let schema = super::schema::schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[7].sql = Box::leak(
        format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[7].sql).into_boxed_str(),
    );
    let error = migrate(&mut connection, &failing[..23]).unwrap_err();
    assert!(error.contains("0008_todo_deadlines"));
    assert_eq!(version(&connection), 4);
    assert!(fs::read(&path).unwrap() == before);
    assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
    migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
    assert_eq!(version(&connection), 23);
    assert_eq!(
        connection
            .query_row("SELECT revision FROM _storage_probe WHERE id=17", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        3
    );
}

#[test]
fn planning_migration_failure_rolls_back_every_pending_version_four_through_nine() {
    let (_directory, path) = fixture();
    let mut connection = old_database(&path);
    migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
    let before = fs::read(&path).unwrap();
    let schema = super::schema::schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[8].sql = Box::leak(
        format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[8].sql).into_boxed_str(),
    );
    assert!(
        migrate(&mut connection, &failing[..23])
            .unwrap_err()
            .contains("0009_todo_planning")
    );
    assert_eq!(version(&connection), 4);
    assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
    assert!(fs::read(&path).unwrap() == before);
    migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
    assert_eq!(version(&connection), 23);
}

#[test]
fn restoration_marker_failure_rolls_back_all_pending_versions_and_preserves_nine_bytes() {
    for from in 4..=9 {
        let (_directory, path) = fixture();
        let mut connection = old_database(&path);
        migrate(&mut connection, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&connection).unwrap();
        let mut failing = MIGRATIONS;
        failing[9].sql = "SELECT 1; CREATE TABLE todos(conflict TEXT);";
        assert!(
            migrate(&mut connection, &failing[..23])
                .unwrap_err()
                .contains("0010_restore_instance")
        );
        assert_eq!(version(&connection), from as i32);
        assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
        assert_eq!(version(&connection), 23);
    }
}

#[test]
fn finance_migration_eleven_failure_rolls_back_old_schema_four_through_ten() {
    for from in 4..=10 {
        let (_directory, path) = fixture();
        let mut connection = old_database(&path);
        migrate(&mut connection, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&connection).unwrap();
        let mut failing = MIGRATIONS;
        failing[10].sql = Box::leak(
            format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[10].sql).into_boxed_str(),
        );
        assert!(
            migrate(&mut connection, &failing[..23])
                .unwrap_err()
                .contains("0011_finance")
        );
        assert_eq!(version(&connection), from as i32);
        assert_eq!(super::schema::schema_objects(&connection).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
        assert_eq!(version(&connection), 23);
    }
}

#[test]
fn bills_migration_twelve_failure_rolls_back_every_pending_version_four_through_eleven() {
    for from in 4..=11 {
        let (_directory, path) = fixture();
        let mut c = old_database(&path);
        migrate(&mut c, &MIGRATIONS[..from]).unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&c).unwrap();
        let mut failing = MIGRATIONS;
        failing[11].sql = Box::leak(
            format!("{}\nCREATE TABLE todos(conflict TEXT);", MIGRATIONS[11].sql).into_boxed_str(),
        );
        assert!(
            migrate(&mut c, &failing[..23])
                .unwrap_err()
                .contains("0012_recurring_bills")
        );
        assert_eq!(version(&c), from as i32);
        assert_eq!(super::schema::schema_objects(&c).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut c, &MIGRATIONS[..23]).unwrap();
        assert_eq!(version(&c), 23);
    }
}

#[test]
fn owner_migration_thirteen_failure_is_atomic_and_normal_upgrade_keeps_generation_and_devices() {
    for from in 4..=12 {
        let (_directory, path) = fixture();
        let mut c = old_database(&path);
        migrate(&mut c, &MIGRATIONS[..from]).unwrap();
        c.execute("INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('retained',zeroblob(32),0)",[]).unwrap();
        let generation: String = c
            .query_row(
                "SELECT generation FROM sync_history WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let before = fs::read(&path).unwrap();
        let schema = super::schema::schema_objects(&c).unwrap();
        let mut failing = MIGRATIONS;
        failing[12].sql = Box::leak(
            format!(
                "{}\nCREATE TABLE devices(collision TEXT);",
                MIGRATIONS[12].sql
            )
            .into_boxed_str(),
        );
        assert!(
            migrate(&mut c, &failing[..23])
                .unwrap_err()
                .contains("0013_owner_sessions_conflicts")
        );
        assert_eq!(version(&c), from as i32);
        assert_eq!(super::schema::schema_objects(&c).unwrap(), schema);
        assert_eq!(fs::read(&path).unwrap(), before);
        migrate(&mut c, &MIGRATIONS[..13]).unwrap();
        assert_eq!(version(&c), 13);
        assert_eq!(
            c.query_row(
                "SELECT generation FROM sync_history WHERE singleton=1",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            generation
        );
        assert!(
            !c.query_row("SELECT revoked FROM devices WHERE id='retained'", [], |r| r
                .get::<_, bool>(0))
                .unwrap()
        );
        assert_eq!(
            c.query_row("SELECT count(*) FROM owner_account", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn mail_rule_migration_preserves_receipt_bytes_and_tags_existing_rows_as_one() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..20]).unwrap();
    c.execute_batch("INSERT INTO devices(id,token_hash) VALUES('legacy',zeroblob(32));
        INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence)
        VALUES('legacy','old-request','{\"legacy\": true}',409,'{\"error\":\"mail_recipient_required\"}',0);").unwrap();
    let receipt = |c: &Connection| {
        c.query_row(
        "SELECT request_json,response_status,response_json,reference_sequence FROM mail_requests", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))
    ).unwrap()
    };
    let before = receipt(&c);
    let schema = schema_objects(&c).unwrap();
    let mut failing = MIGRATIONS;
    failing[20].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE mail_requests(conflict TEXT);",
            MIGRATIONS[20].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut c, &failing[..23]).is_err());
    assert_eq!(version(&c), 20);
    assert_eq!(schema_objects(&c).unwrap(), schema);
    assert_eq!(receipt(&c), before);
    migrate(&mut c, &MIGRATIONS[..23]).unwrap();
    assert_eq!(version(&c), 23);
    assert_eq!(receipt(&c), before);
    assert_eq!(
        c.query_row("SELECT rule_version FROM mail_requests", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(
        c.execute("UPDATE mail_requests SET rule_version=4", [])
            .is_err()
    );
}

#[test]
fn mail_provider_migration_preserves_oauth_and_rule_receipts_with_atomic_rollback() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection
        .pragma_update(None, "foreign_keys", true)
        .unwrap();
    migrate(&mut connection, &MIGRATIONS[..22]).unwrap();
    connection.execute_batch(r#"
        INSERT INTO devices(id,token_hash) VALUES('mail-install',zeroblob(32));
        INSERT INTO mail_objects(id,kind,version,deleted,data)
        VALUES('existing-account','account',7,0,'{ "provider": "graph", "kept": true }');
        INSERT INTO mail_credentials(account_id,revision,encrypted_json)
        VALUES('existing-account',4,'{ "format": 1, "synthetic_ciphertext": "unchanged" }');
        INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version)
        VALUES('mail-install','rule-one','{ "request": 1 }',409,'{ "error": "mail_recipient_required" }',0,1),
              ('mail-install','rule-two','{ "request": 2 }',200,'{ "mail": null, "sequence": 0 }',0,2);
        INSERT INTO mail_authorizations(state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed)
        VALUES(printf('%064d',1),'existing-account',7,'graph',zeroblob(32),'mail-install',printf('%064d',9),'{ "format": 1, "encrypted": "unconsumed-pkce" }',2000000000,0),
              (printf('%064d',2),'existing-account',6,'cloud_mail',zeroblob(32),'mail-install',printf('%064d',9),'{ "format": 1, "encrypted": "consumed-selection" }',1999999999,1);
        INSERT INTO mail_blobs(hash,byte_length,bytes) VALUES(printf('%064d',3),5,x'000102ff00');
    "#).unwrap();
    let snapshot = |connection: &Connection| {
        [
            "SELECT json_array(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) FROM mail_requests ORDER BY request_id",
            "SELECT json_array(state_hash,account_id,account_version,provider,hex(owner_session_hash),client_id,generation,private_json,expires_at,consumed) FROM mail_authorizations ORDER BY state_hash",
            "SELECT json_array(id,kind,version,deleted,data) FROM mail_objects ORDER BY id",
            "SELECT json_array(account_id,revision,encrypted_json) FROM mail_credentials ORDER BY account_id",
            "SELECT json_array(hash,byte_length,hex(bytes)) FROM mail_blobs ORDER BY hash",
        ].map(|sql| connection.prepare(sql).unwrap().query_map([],|row|row.get::<_,String>(0)).unwrap().collect::<Result<Vec<_>,_>>().unwrap())
    };
    let before = snapshot(&connection);
    let schema = schema_objects(&connection).unwrap();
    let mut failing = MIGRATIONS;
    failing[22].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE mail_authorizations(conflict TEXT);",
            MIGRATIONS[22].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut connection, &failing[..23]).is_err());
    assert_eq!(version(&connection), 22);
    assert_eq!(schema_objects(&connection).unwrap(), schema);
    assert_eq!(snapshot(&connection), before);
    assert!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='gmail' WHERE consumed=0",
                []
            )
            .is_err()
    );
    assert!(
        connection
            .execute(
                "UPDATE mail_requests SET rule_version=3 WHERE request_id='rule-two'",
                []
            )
            .is_err()
    );

    migrate(&mut connection, &MIGRATIONS[..23]).unwrap();
    assert_eq!(version(&connection), 23);
    assert_eq!(snapshot(&connection), before);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM mail_hosted_provisions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='gmail' WHERE consumed=0",
                []
            )
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .execute(
                "UPDATE mail_requests SET rule_version=3 WHERE request_id='rule-two'",
                []
            )
            .unwrap(),
        1
    );
    assert!(
        connection
            .execute("UPDATE mail_requests SET rule_version=4", [])
            .is_err()
    );
    assert!(
        connection
            .execute(
                "UPDATE mail_authorizations SET provider='untrusted-provider'",
                []
            )
            .is_err()
    );
}

fn retained(c: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,hex(token_hash),revoked,acknowledged_cursor,baseline_required,baseline_seen_cursor) FROM devices ORDER BY id",
        "SELECT json_array(device_id,request_id,request_json,response_status,response_json) FROM sync_requests ORDER BY device_id,request_id",
        "SELECT json_array(sequence,record_id,version,deleted,content,device_id) FROM sync_changes ORDER BY sequence",
        "SELECT json_array(hex(token_hash),client_id,epoch,program,csrf,created_at,last_seen,expires_at,revoked) FROM owner_sessions ORDER BY token_hash",
        "SELECT json_array(generation,restored_from_generation,restored_from_backup,restored_at_utc,baseline_sequence) FROM sync_history",
    ]
    .into_iter()
    .map(|sql| {
        c.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    })
    .collect()
}

#[test]
fn client_scope_migration_preserves_old_progress_receipts_and_sessions_atomically() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..21]).unwrap();
    c.execute_batch(
        "INSERT INTO devices(id,token_hash,acknowledged_cursor) VALUES('legacy',zeroblob(32),1);
         INSERT INTO devices(id,token_hash,revoked,baseline_required) VALUES('revoked',randomblob(32),1,1);
         INSERT INTO sync_records VALUES('one',1,0,'fixture');
         INSERT INTO sync_changes(record_id,version,deleted,content,device_id) VALUES('one',1,0,'fixture','legacy');
         UPDATE owner_access SET verifier=zeroblob(32),epoch=1;
         INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at)
         VALUES(zeroblob(32),'legacy',1,1,lower(hex(zeroblob(32))),10,11,100);",
    )
    .unwrap();
    c.execute(
        "INSERT INTO sync_requests VALUES('legacy','old-request',?1,200,?2)",
        (
            r#"{ "request_id":"old-request","record_id":"one","base_version":0,"operation":{"type":"put","content":"fixture"} }"#,
            r#"{ "record":{"id":"one","version":1,"deleted":false,"content":"fixture"},"sequence":1 }"#,
        ),
    )
    .unwrap();
    let before = retained(&c);
    let schema = schema_objects(&c).unwrap();
    let mut failing = MIGRATIONS;
    failing[21].sql = Box::leak(
        format!(
            "{}\nCREATE TABLE devices(collision TEXT);",
            MIGRATIONS[21].sql
        )
        .into_boxed_str(),
    );
    assert!(migrate(&mut c, &failing[..23]).is_err());
    assert_eq!(version(&c), 21);
    assert_eq!(schema_objects(&c).unwrap(), schema);
    assert_eq!(retained(&c), before);

    migrate(&mut c, &MIGRATIONS[..23]).unwrap();
    assert_eq!(version(&c), 23);
    assert_eq!(retained(&c), before);
    assert_eq!(
        c.query_row(
            "SELECT count(*) FROM devices WHERE sync_scope='all' AND baseline_target=0",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap(),
        2,
    );
    assert!(
        c.execute("UPDATE devices SET sync_scope='unknown'", [])
            .is_err()
    );
    assert!(
        c.execute("UPDATE devices SET baseline_target=-1", [])
            .is_err()
    );
}

#[test]
fn entry_upgrade_retires_only_previous_browser_sessions() {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c, &MIGRATIONS[..25]).unwrap();
    c.execute_batch(
        "INSERT INTO devices(id, token_hash) VALUES('client', randomblob(32));
         INSERT INTO owner_sessions(token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at)
         SELECT randomblob(32),'client',1,column1,lower(hex(randomblob(32))),1,1,100 FROM (VALUES(0),(1));"
    ).unwrap();
    upgrade(&mut c).unwrap();
    let states: Vec<(bool, bool)> = c
        .prepare("SELECT program,revoked FROM owner_sessions ORDER BY program")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(states, [(false, true), (true, false)]);
}
