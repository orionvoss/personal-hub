//! Implemented built-in business domains.
pub(crate) mod finance;
pub(crate) mod mail;
pub(crate) mod material;
#[cfg(target_os = "linux")]
pub(crate) mod probe;
#[cfg(test)]
mod query_plans;
pub(crate) mod time;
pub(crate) mod vault;

pub(crate) const SYNC_ENTITIES: &[&crate::core::sync::EntityAdapter] = &[
    &crate::core::sync::RECORD_ENTITY,
    &time::todos::SYNC_ENTITY,
    &time::events::SYNC_ENTITY,
    &time::recurrence::SYNC_ENTITY,
    &time::projects::SYNC_ENTITY,
    &time::todo_series::SYNC_ENTITY,
    &finance::SYNC_ENTITY,
    &material::SYNC_ENTITY,
    &mail::SYNC_ENTITY,
    &vault::SYNC_ENTITY,
];

pub(crate) const SEARCH_SOURCES: &[&crate::core::search::SearchSource] = &[
    &time::events::SEARCH_SOURCE,
    &finance::SEARCH_SOURCE,
    &mail::SEARCH_SOURCE,
    &material::SEARCH_SOURCE,
    &time::projects::SEARCH_SOURCE,
    &time::todos::SEARCH_SOURCE,
];

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAINS: &[&crate::core::backup::BackupDomain] = &[
    &time::BACKUP_DOMAIN,
    &finance::BACKUP_DOMAIN,
    &vault::BACKUP_DOMAIN,
    &material::BACKUP_DOMAIN,
    &mail::BACKUP_DOMAIN,
];

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use rusqlite::Connection;

    fn fixture() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::core::storage::upgrade(&mut c).unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON; INSERT INTO receipt_namespaces(id) VALUES('actor'),('origin');").unwrap();
        c
    }

    fn assert_provenance(c: &Connection) {
        assert!(
            c.execute("DELETE FROM receipt_namespaces WHERE id='actor'", [])
                .is_err()
        );
        assert_eq!(
            c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
    }

    #[test]
    fn failed_requests_keep_their_receipt_namespace_without_a_change() {
        let c = fixture();
        // A rejected request still needs an idempotency receipt.
        for (table, _kind, extra) in [
            ("sync_requests", "all", ""),
            ("todo_requests", "time", ",reference_sequence"),
            ("event_requests", "time", ""),
            ("series_requests", "time", ""),
            ("project_requests", "time", ",reference_sequence"),
            ("todo_series_requests", "time", ",reference_sequence"),
            ("finance_requests", "finance", ",reference_sequence,as_of"),
            ("material_requests", "material", ",reference_sequence"),
            ("vault_requests", "vault", ",reference_sequence"),
            ("mail_requests", "mail", ",reference_sequence"),
        ] {
            c.execute_batch("SAVEPOINT activity").unwrap();
            let values = match extra {
                "" => "",
                ",reference_sequence,as_of" => ",0,'2026-11-11'",
                _ => ",0",
            };
            c.execute_batch(&format!(
                "INSERT INTO {table}(device_id,request_id,request_json,response_status,response_json{extra}) VALUES('actor','rejected','{{}}',409,'{{}}'{values})"
            )).unwrap();
            assert_provenance(&c);
            c.execute_batch("ROLLBACK TO activity; RELEASE activity")
                .unwrap();
        }
    }

    #[test]
    fn mail_authorizations_and_effects_keep_their_receipt_namespace() {
        let c = fixture();
        c.execute_batch("INSERT INTO mail_objects(id,kind,version,deleted,data) VALUES('account','account',1,0,'{}')").unwrap();
        for sql in [
            "INSERT INTO mail_hosted_provisions VALUES('account','provision','actor',lower(hex(zeroblob(32))),1,'owner@example.test','{}','pending',NULL)",
            "INSERT INTO mail_effect_receipts(id,account_id,actor_device_id,reference_sequence,observation_json,response_json) VALUES('effect','account','actor',0,'{}','{}')",
            "INSERT INTO mail_authorizations(state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at) VALUES(lower(hex(zeroblob(32))),'account',1,'graph',zeroblob(32),'actor',lower(hex(zeroblob(32))),'{}',1)",
        ] {
            c.execute_batch("SAVEPOINT activity").unwrap();
            c.execute_batch(sql).unwrap();
            assert_provenance(&c);
            c.execute_batch("ROLLBACK TO activity; RELEASE activity")
                .unwrap();
        }
    }
}
