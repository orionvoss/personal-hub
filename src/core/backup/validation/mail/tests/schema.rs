use super::*;

fn fixture(provider: &str) -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut c).unwrap();
    c.execute(
        "INSERT INTO devices(id,token_hash) VALUES('test-client',zeroblob(32))",
        [],
    )
    .unwrap();
    command(
        &mut c,
        &request(
            "account",
            json!({"type":"create_account","provider":provider,"config_id":provider,"label":"test"}),
        ),
        if provider == "hosted" {
            RuleVersion::MultiProvider
        } else {
            RuleVersion::AnyRecipient
        },
        true,
    );
    c
}
fn observe(c: &mut Connection, key: &str, kind: &str, operation: Option<&str>, snapshot: Snapshot) {
    let tx = c.transaction().unwrap();
    mail::effects::apply_effect(
        &tx,
        "test-client",
        Effect {
            id: key.into(),
            account_id: "account".into(),
            operation_id: operation.map(str::to_owned),
            kind: kind.into(),
            updates: vec![snapshot],
        },
    )
    .unwrap_or_else(|_| panic!("valid fixture observation"));
    tx.commit().unwrap();
}
fn message() -> Snapshot {
    serde_json::from_value(json!({"id":mail::storage::source_id("message","account","remote"),
        "kind":"message","version":1,"deleted":false,"data":{
        "account_id":"account","remote_id":"remote","folder_ids":[],"remote_revision":null,
        "subject":"fixture","from":null,"to":[],"cc":[],"reply_to":[],
        "received_at":null,"sent_at":null,"is_read":false,"is_draft":false,"remote_missing":false,
        "body":null,"raw":null,"mime":null,"attachments":[],"content_complete":false,"content_error":null,
        "local":{"tags":[],"archived":false,"links":[]}
    }})).unwrap()
}
#[test]
fn mail_backup_rejects_schema23_fields_hidden_only_in_older_observations() {
    for field in ["thread_id", "bcc"] {
        let mut c = fixture("graph");
        let mut first = message();
        let Some(Data::Message(m)) = &mut first.data else {
            unreachable!()
        };
        if field == "thread_id" {
            m.thread_id = Some("thread".into());
        } else {
            m.bcc.push(mail::Address {
                name: "Secret recipient".into(),
                address: "bcc@example.test".into(),
            });
        }
        observe(&mut c, "new-field", "source", None, first);
        let mut cleared = message();
        cleared.version = 2;
        observe(&mut c, "old-shape-again", "source", None, cleared);
        validate(&c).unwrap();
        c.pragma_update(None, "user_version", 22).unwrap();
        assert!(
            validate(&c).is_err(),
            "old schema accepted historical {field} after current value cleared"
        );
    }
}
#[test]
fn mail_backup_rejects_smtp_phase_and_new_rejected_commands_in_old_contract() {
    let mut c = fixture("graph");
    let mut authorized = mail::storage::load(&c, "account")
        .unwrap_or_else(|_| panic!("fixture"))
        .unwrap();
    let Some(Data::Account(a)) = &mut authorized.data else {
        unreachable!()
    };
    a.status = "ready".into();
    a.remote_id = Some("remote-account".into());
    a.address = Some("owner@example.test".into());
    authorized.version += 1;
    observe(&mut c, "authorize", "authorization", None, authorized);
    command(
        &mut c,
        &request(
            "sync",
            json!({"type":"queue","account_id":"account","action":{"type":"sync"}}),
        ),
        RuleVersion::AnyRecipient,
        true,
    );
    let execute:Mutation=serde_json::from_value(json!({"request_id":"execute","mail_object_id":"sync","base_version":1,"operation":{"type":"execute"}})).unwrap();
    command(&mut c, &execute, RuleVersion::AnyRecipient, true);
    let mut smtp = mail::storage::load(&c, "sync")
        .unwrap_or_else(|_| panic!("fixture"))
        .unwrap();
    let Some(Data::Operation(o)) = &mut smtp.data else {
        unreachable!()
    };
    o.phase = "smtp_queued".into();
    smtp.version += 1;
    observe(&mut c, "new-phase", "execution", Some("sync"), smtp.clone());
    let Some(Data::Operation(o)) = &mut smtp.data else {
        unreachable!()
    };
    o.phase = "done".into();
    o.state = mail::OperationState::Confirmed;
    smtp.version += 1;
    observe(&mut c, "old-phase-again", "execution", Some("sync"), smtp);
    c.pragma_update(None, "user_version", 22).unwrap();
    assert!(
        validate(&c).is_err(),
        "old schema accepted SMTP phase only retained in history"
    );

    for operation in [
        json!({"type":"create_account","provider":"gmail","config_id":"gmail","label":"x"}),
        json!({"type":"disconnect_account"}),
    ] {
        let mut c = fixture("graph");
        let request = request("unavailable", operation);
        assert_eq!(
            command(&mut c, &request, RuleVersion::AnyRecipient, true)["error"],
            "mail_capability_unavailable"
        );
        c.pragma_update(None, "user_version", 22).unwrap();
        assert!(
            validate(&c).is_err(),
            "new command vocabulary cannot hide in an old-rule 409"
        );
    }
}
#[test]
fn mail_backup_rejects_unbound_pending_hosted_provision() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let c = fixture("hosted");
    let envelope =
        json!({"format":1,"iv":STANDARD.encode([0u8;12]),"ciphertext":STANDARD.encode([0u8;16])})
            .to_string();
    c.execute("INSERT INTO mail_hosted_provisions VALUES('account','provision','test-client',?1,1,'owner@example.test',?2,'pending',NULL)",("a".repeat(64),envelope)).unwrap();
    validate(&c).unwrap();
    c.execute("INSERT INTO devices(id,token_hash,sync_scope) VALUES('wrong-scope',randomblob(32),'finance')",[]).unwrap();
    for sql in [
        "UPDATE mail_hosted_provisions SET actor_id='missing-client'",
        "UPDATE mail_hosted_provisions SET actor_id='wrong-scope'",
        "UPDATE mail_hosted_provisions SET address='broken@@example.test'",
        "UPDATE mail_hosted_provisions SET base_version=2",
    ] {
        c.execute_batch("SAVEPOINT corrupt").unwrap();
        c.execute(sql, []).unwrap();
        assert!(validate(&c).is_err(), "accepted {sql}");
        c.execute_batch("ROLLBACK TO corrupt; RELEASE corrupt")
            .unwrap();
    }
    let mut old = mail::storage::load(&c, "account")
        .unwrap_or_else(|_| panic!("fixture"))
        .unwrap();
    let Some(Data::Account(a)) = &mut old.data else {
        unreachable!()
    };
    a.enabled = false;
    c.execute(
        "UPDATE sync_changes SET mail_data=?1 WHERE mail_id='account' AND version=1",
        [serde_json::to_string(&old).unwrap()],
    )
    .unwrap();
    let objects = BTreeMap::from([(
        "account".into(),
        mail::storage::load(&c, "account")
            .unwrap_or_else(|_| panic!("fixture"))
            .unwrap(),
    )]);
    assert!(
        private::validate_private(&c, &objects).is_err(),
        "claim must bind an enabled unconnected historical account"
    );
}
