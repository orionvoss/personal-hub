//! Local administration only. Never create missing databases or run migrations.
use super::Command;
use crate::core::{config::Config, storage, sync::Module};
use crate::modules::{SYNC_ENTITIES, probe::storage as probe};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde_json::{Value, json};
use std::{error::Error, fs, io, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn size(path: &Path) -> io::Result<u64> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => Ok(m.len()),
        Ok(_) => Err(io::Error::other("expected a regular database file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e),
    }
}

fn scalar(db: &Connection, sql: &str) -> rusqlite::Result<i64> {
    db.query_row(sql, [], |r| r.get(0))
}

fn inspect_mail(db: &Connection) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let mail =
        crate::modules::mail::config::Config::load().map_err(|_| "invalid mail configuration")?;
    println!(
        "gmail_configured={} graph_configured={} mox_configured={}",
        mail.gmail.is_some(),
        mail.graph.is_some(),
        mail.hosted.is_some()
    );
    let needed = mail.gmail.is_some()
        || mail.graph.is_some()
        || mail.hosted.is_some()
        || scalar(db, "SELECT EXISTS(SELECT 1 FROM mail_credentials)")? != 0;
    let status = match mail.key_file {
        None => "not_configured",
        Some(path) => match fs::symlink_metadata(path) {
            Ok(m)
                if m.is_file()
                    && m.len() == 32
                    && m.uid() == rustix::process::geteuid().as_raw()
                    && m.mode() & 0o077 == 0
                    && m.mode() & 0o400 != 0 =>
            {
                "ok"
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => "missing",
            _ => return Err("invalid mail key file or permissions".into()),
        },
    };
    println!("mail_key={status}");
    if needed && status != "ok" {
        return Err("mail key required".into());
    }
    Ok(())
}

fn inspect_probe(path: &Path) -> Result<&'static str> {
    if !path.try_exists()? {
        return Ok("not_initialized");
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if scalar(&db, "PRAGMA application_id")? != i64::from(probe::PROBE_APP_ID)
        || scalar(&db, "PRAGMA user_version")? != i64::from(probe::PROBE_SCHEMA_VERSION)
    {
        return Err("invalid probe database".into());
    }
    probe::validate_probe_schema(&db)?;
    Ok("ok")
}

pub(super) fn run(command: Command) -> Result<()> {
    let cfg = Config::from_env().map_err(|_| "invalid server configuration")?;
    let write = matches!(command, Command::Collect | Command::Prune(_));
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let mut db = Connection::open_with_flags(&cfg.db_path, flags)?;
    configure(&db)?;
    let tx = db.transaction_with_behavior(if write {
        TransactionBehavior::Immediate
    } else {
        TransactionBehavior::Deferred
    })?;
    if scalar(&tx, "PRAGMA application_id")? != i64::from(storage::APPLICATION_ID) {
        return Err("incorrect application id".into());
    }
    storage::validate_schema(&tx, scalar(&tx, "PRAGMA user_version")?.try_into()?)?;
    if write && scalar(&tx, "PRAGMA user_version")? != i64::from(storage::SCHEMA_VERSION) {
        return Err("upgrade database before maintenance".into());
    }
    match command {
        Command::Prune(keep) => {
            let high = scalar(&tx, "SELECT coalesce(max(sequence),0) FROM object_changes")?;
            let through = storage::boundary(&tx, high - keep)?;
            if through <= storage::checkpoint(&tx)? {
                println!("removed=0");
                return Ok(());
            }
            crate::core::backup::validate_history(
                &tx,
                SYNC_ENTITIES,
                crate::modules::BACKUP_DOMAINS,
            )?;
            let removed = storage::prune(&tx, through)?;
            crate::modules::mail::storage::collect_unreferenced(&tx)?;
            tx.commit()?;
            println!("through={through} removed={removed}");
        }
        Command::Collect => {
            tx.execute("INSERT OR REPLACE INTO collected_files SELECT hash,byte_length FROM unused_material_blobs
              WHERE eligible AND hash IN (SELECT json_extract(material_data,'$.data.file.hash') FROM object_changes WHERE entity_type='material')",[])?;
            let removed = tx.execute(
                "DELETE FROM material_blobs WHERE hash IN
                    (SELECT hash FROM unused_material_blobs WHERE eligible)",
                [],
            )?;
            tx.commit()?;
            shrink(&db, removed)?;
            println!("removed={removed}");
        }
        Command::Inspect => {
            println!("database=ok schema={}", storage::SCHEMA_VERSION);
            inspect_mail(&tx)?;
            let status =
                inspect_probe(&cfg.probe_db_path).map_err(|_| "probe database unavailable")?;
            println!("probe_database={status}");
        }
        Command::Storage => println!("{}", stats(&tx, &cfg)?),
        _ => unreachable!(),
    }
    Ok(())
}

fn stats(db: &Connection, cfg: &Config) -> Result<Value> {
    let mut modules = json!({});
    for &module in Module::ALL {
        let tables: &[&str] = match module {
            Module::Time => &[
                "todos",
                "events",
                "calendar_series",
                "time_projects",
                "todo_series",
            ],
            Module::Finance => &["finance_entries"],
            Module::Material => &["material_entries"],
            Module::Mail => &["mail_objects"],
        };
        let (mut active, mut deleted) = (0i64, 0i64);
        for table in tables {
            let (all, gone): (i64, i64) = db.query_row(
                &format!("SELECT count(*),coalesce(sum(deleted),0) FROM {table}"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            active += all - gone;
            deleted += gone;
        }
        let mut receipts = 0;
        for entity in SYNC_ENTITIES.iter().filter(|e| e.scope == module) {
            receipts += scalar(
                db,
                &format!("SELECT count(*) FROM {}", entity.request_table),
            )?;
        }
        let changes: i64 = db.query_row(
            &format!(
                "SELECT count(*) FROM object_changes WHERE ({})=?1",
                crate::core::sync::MODULE_EXPR
            ),
            [module.as_str()],
            |r| r.get(0),
        )?;
        modules[module.as_str()] =
            json!({"active":active,"deleted":deleted,"receipts":receipts,"changes":changes});
    }
    let unused = db.query_row(
        "SELECT count(*), coalesce(sum(byte_length),0), coalesce(sum(eligible),0),
                coalesce(sum(eligible*byte_length),0) FROM unused_material_blobs",
        [],
        |r| {
            Ok(json!({
                "count": r.get::<_,i64>(0)?,
                "bytes": r.get::<_,i64>(1)?,
                "eligible_count": r.get::<_,i64>(2)?,
                "eligible_bytes": r.get::<_,i64>(3)?
            }))
        },
    )?;
    let page = scalar(db, "PRAGMA page_size")?;
    let mut wal = cfg.db_path.clone().into_os_string();
    wal.push("-wal");
    Ok(json!({
        "main_bytes":size(&cfg.db_path)?,"wal_bytes":size(Path::new(&wal))?,
        "allocated_bytes":page*scalar(db,"PRAGMA page_count")?,
        "reusable_bytes":page*scalar(db,"PRAGMA freelist_count")?,
        "probe_bytes":size(&cfg.probe_db_path)?,
        "modules":modules,"unused_uploads":unused,
        "material_bytes":scalar(db,"SELECT coalesce(sum(byte_length),0) FROM material_blobs")?,
        "mail_bytes":scalar(db,"SELECT coalesce(sum(byte_length),0) FROM mail_blobs")?,
        "mail_effect_receipts":scalar(db,"SELECT count(*) FROM mail_effect_receipts")?
    }))
}

fn configure(db: &Connection) -> rusqlite::Result<()> {
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", true)
}
fn shrink(db: &Connection, removed: usize) -> Result<()> {
    if removed > 0
        || scalar(db, "PRAGMA freelist_count")? * scalar(db, "PRAGMA page_size")? >= 4 * 1024 * 1024
    {
        db.execute_batch("VACUUM")?;
    }
    // A previous run may have completed VACUUM but failed to truncate its WAL.
    if scalar(db, "PRAGMA wal_checkpoint(TRUNCATE)")? != 0 {
        return Err("collection committed; WAL checkpoint still pending".into());
    }
    Ok(())
}
#[test]
fn maintenance_recovers_after_committed_deletion() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Connection::open(dir.path().join("test.db"))?;
    configure(&db)?;
    assert_eq!(scalar(&db, "PRAGMA busy_timeout")?, 5000);
    assert_eq!(scalar(&db, "PRAGMA foreign_keys")?, 1);
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE blobs(data); INSERT INTO blobs VALUES(zeroblob(5242880)); DELETE FROM blobs;")?;
    assert!(scalar(&db, "PRAGMA freelist_count")? > 0);
    shrink(&db, 0)?;
    assert_eq!(scalar(&db, "PRAGMA freelist_count")?, 0);
    Ok(())
}
