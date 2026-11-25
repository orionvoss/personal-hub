//! Implemented built-in business domains.
pub(crate) mod finance;
pub(crate) mod mail;
pub(crate) mod material;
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
    use super::{BACKUP_DOMAINS, SYNC_ENTITIES};
    use crate::core::backup::validate_clients;
    use rusqlite::Connection;

    fn fixture() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::core::storage::upgrade(&mut c).unwrap();
        c.execute_batch(
            "INSERT INTO devices(id,token_hash) VALUES('actor',zeroblob(32));
             INSERT INTO devices(id,token_hash) VALUES('origin',randomblob(32));",
        )
        .unwrap();
        c
    }

    fn assert_scope(c: &Connection, expected: &str) {
        validate_clients(c, SYNC_ENTITIES, BACKUP_DOMAINS)
            .expect("an all client may own this history");
        c.execute(
            "UPDATE devices SET sync_scope=?1 WHERE id='actor'",
            [expected],
        )
        .unwrap();
        validate_clients(c, SYNC_ENTITIES, BACKUP_DOMAINS)
            .expect("the domain client may own this history");
        let other = if expected == "finance" {
            "time"
        } else {
            "finance"
        };
        c.execute("UPDATE devices SET sync_scope=?1 WHERE id='actor'", [other])
            .unwrap();
        assert!(
            validate_clients(c, SYNC_ENTITIES, BACKUP_DOMAINS).is_err(),
            "accepted {expected} activity from {other}"
        );
    }

    #[test]
    fn scope_validation_includes_failed_requests_without_any_committed_change() {
        let c = fixture();
        // A saved 409 receipt has no sync_change; its request namespace still owns
        // the client's scope, including all five time command families.
        for (table, scope, extra) in [
            ("sync_requests", "all", ""),
            ("todo_requests", "time", ",reference_sequence"),
            ("event_requests", "time", ""),
            ("series_requests", "time", ""),
            ("project_requests", "time", ",reference_sequence"),
            ("todo_series_requests", "time", ",reference_sequence"),
            ("finance_requests", "finance", ",reference_sequence,as_of"),
            ("material_requests", "material", ",reference_sequence"),
            ("vault_requests", "vault", ",reference_sequence"),
            ("mail_requests", "mail", ",reference_sequence,rule_version"),
        ] {
            c.execute_batch("SAVEPOINT activity").unwrap();
            let values = match extra {
                "" => "",
                ",reference_sequence,as_of" => ",0,'2026-11-11'",
                ",reference_sequence,rule_version" => ",0,3",
                _ => ",0",
            };
            c.execute_batch(&format!(
                "INSERT INTO {table}(device_id,request_id,request_json,response_status,response_json{extra}) VALUES('actor','rejected','{{}}',409,'{{}}'{values})"
            )).unwrap();
            assert_scope(&c, scope);
            c.execute_batch("ROLLBACK TO activity; RELEASE activity")
                .unwrap();
        }
    }

    #[test]
    fn scope_validation_checks_conflict_owner_and_separate_decision_actor() {
        let c = fixture();
        c.execute_batch(
            "INSERT INTO sync_conflicts(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason)
             VALUES(lower(hex(zeroblob(32))),'actor','material','one','conflict',lower(hex(zeroblob(32))),0,'{}','{}','{}','{}','version');",
        ).unwrap();
        assert_scope(&c, "material");
        c.execute_batch(
            "UPDATE devices SET sync_scope='all';
             UPDATE sync_conflicts SET client_id='origin';
             INSERT INTO sync_decisions(id,conflict_id,client_id,generation,decision_json)
             VALUES('decision',lower(hex(zeroblob(32))),'actor',lower(hex(zeroblob(32))),'{}');",
        )
        .unwrap();
        assert_scope(&c, "material");
    }

    #[test]
    fn scope_validation_checks_mail_authorization_and_internal_effect_actor() {
        let c = fixture();
        c.execute_batch("INSERT INTO mail_objects(id,kind,version,deleted,data) VALUES('account','account',1,0,'{}')").unwrap();
        for sql in [
            "INSERT INTO mail_hosted_provisions VALUES('account','provision','actor',lower(hex(zeroblob(32))),1,'owner@example.test','{}','pending',NULL)",
            "INSERT INTO mail_effect_receipts(id,account_id,actor_device_id,reference_sequence,observation_json,response_json) VALUES('effect','account','actor',0,'{}','{}')",
            "INSERT INTO mail_authorizations(state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at) VALUES(lower(hex(zeroblob(32))),'account',1,'graph',zeroblob(32),'actor',lower(hex(zeroblob(32))),'{}',1)",
        ] {
            c.execute_batch("SAVEPOINT activity").unwrap();
            c.execute_batch(sql).unwrap();
            assert_scope(&c, "mail");
            c.execute_batch("ROLLBACK TO activity; RELEASE activity")
                .unwrap();
        }
    }
}
