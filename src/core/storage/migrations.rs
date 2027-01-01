use super::schema::{APPLICATION_ID, SCHEMA_VERSION, validate_schema};
use rusqlite::{Connection, TransactionBehavior};

pub(super) const INITIAL: &str = include_str!("../../../migrations/initial.sql");

pub(super) const STEPS: &[&str] = &[
    include_str!("../../../migrations/031.sql"),
    include_str!("../../../migrations/032.sql"),
    include_str!("../../../migrations/033.sql"),
    include_str!("../../../migrations/034.sql"),
];

pub(crate) fn upgrade(connection: &mut Connection) -> Result<(), String> {
    initialize(connection, INITIAL)
}

pub(super) fn old_schema_error(version: i32) -> String {
    format!("unsupported database version {version}; supported versions are 30..={SCHEMA_VERSION}")
}

pub(super) fn initialize(connection: &mut Connection, sql: &str) -> Result<(), String> {
    // Check identity while holding the write lock so two first starts cannot race.
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("cannot lock database: {e}"))?;
    let (app, version, populated): (i32,i32,bool) = tx.query_row(
        "SELECT application_id,user_version,EXISTS(SELECT 1 FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*')
         FROM pragma_application_id,pragma_user_version", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
        .map_err(|e| format!("cannot inspect database: {e}"))?;
    let start = match (app, version, populated) {
        (0, 0, false) => {
            tx.execute_batch(sql)
                .and_then(|()| tx.pragma_update(None, "application_id", APPLICATION_ID))
                .and_then(|()| tx.pragma_update(None, "user_version", 30))
                .map_err(|e| format!("cannot initialize database: {e}"))?;
            30
        }
        (APPLICATION_ID, v @ 30..=SCHEMA_VERSION, _) => v,
        (APPLICATION_ID, v, _) if v != 0 => return Err(old_schema_error(v)),
        _ => return Err("unrecognized database identity/schema".into()),
    };
    validate_schema(&tx, start)?;
    for version in start + 1..=SCHEMA_VERSION {
        tx.execute_batch(STEPS[(version - 31) as usize])
            .and_then(|()| tx.pragma_update(None, "user_version", version))
            .map_err(|e| format!("migration to {version} failed: {e}"))?;
        validate_schema(&tx, version)?;
    }
    tx.commit()
        .map_err(|e| format!("cannot commit database initialization: {e}"))
}

#[test]
fn old_databases_pass_startup_and_use_live_indexes() {
    for version in [30, 31, 32, 33] {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(INITIAL).unwrap();
        for sql in &STEPS[..(version - 30) as usize] {
            db.execute_batch(sql).unwrap();
        }
        db.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        upgrade(&mut db).unwrap();
        validate_schema(&db, SCHEMA_VERSION).unwrap();
        for (table, filter, index) in [
            (
                "mail_objects",
                "kind='message' AND json_extract(data,'$.account_id')='a'",
                "mail_live_account",
            ),
            (
                "material_entries",
                "json_extract(data,'$.collection')='c'",
                "material_live_collection",
            ),
            ("material_entries", "kind='note'", "material_live_kind"),
        ] {
            let plan:String=db.query_row(&format!("EXPLAIN QUERY PLAN SELECT id FROM {table} WHERE deleted=0 AND {filter} ORDER BY id"),[],|r|r.get(3)).unwrap();
            assert!(plan.contains(index), "{plan}");
        }
    }
}
