use super::*;
use crate::modules::mail::{Action, RuleVersion};

fn command(c: &mut Connection, request: &Mutation, rules: RuleVersion, versioned: bool) -> Value {
    let tx = c.transaction().unwrap();
    let current = mail::storage::load(&tx, &request.mail_object_id)
        .unwrap_or_else(|_| panic!("load mail fixture"));
    let ctx = mail::storage::context(&tx, request, current.as_ref(), "test-client")
        .unwrap_or_else(|_| panic!("mail fixture context"));
    let reference = mail::storage::high(&tx).unwrap_or_else(|_| panic!("mail high watermark"));
    let (status, response) = match request.apply_with_rules(current.as_ref(), &ctx.view(), rules) {
        Ok(next) => {
            let sequence = mail::storage::store(&tx, "test-client", &next)
                .unwrap_or_else(|_| panic!("store mail fixture"));
            if let Some(Data::Operation(op)) = &next.data
                && let Action::Send {
                    draft_id,
                    draft_version,
                    retry_of,
                    ..
                } = &op.action
            {
                tx.execute(
                    "INSERT INTO mail_send_claims VALUES(?1,?2,?3,?4)",
                    (
                        draft_id,
                        draft_version,
                        retry_of.as_deref().unwrap_or("initial"),
                        &next.id,
                    ),
                )
                .unwrap();
            }
            (200, json!({"mail":next,"sequence":sequence}))
        }
        Err(code) => (409, json!({"error":code,"current":current})),
    };
    let encoded = serde_json::to_string(request).unwrap();
    if versioned {
        tx.execute("INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence,rule_version) VALUES('test-client',?1,?2,?3,?4,?5,?6)",
            (&request.request_id, encoded, status, response.to_string(), reference, rules as i64)).unwrap();
    } else {
        tx.execute("INSERT INTO mail_requests(device_id,request_id,request_json,response_status,response_json,reference_sequence) VALUES('test-client',?1,?2,?3,?4,?5)",
            (&request.request_id, encoded, status, response.to_string(), reference)).unwrap();
    }
    tx.commit().unwrap();
    response
}

fn request(id: &str, operation: Value) -> Mutation {
    let mut request: Mutation = serde_json::from_value(json!({"request_id":format!("create-{id}"),
        "mail_object_id":id,"base_version":0,"operation":operation}))
    .unwrap();
    request.normalize().unwrap();
    request
}

#[test]
fn mail_backup_replays_each_receipts_exact_recipient_rule_across_schema_upgrade() {
    let mut c = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut c).unwrap();
    // Only the mail validator is exercised at legacy versions here. The migration
    // test separately starts with the exact embedded schema 20 and checks rollback.
    c.execute_batch(
        "DROP TABLE mail_hosted_provisions;
        DROP INDEX sync_changes_module_sequence;
        ALTER TABLE devices DROP COLUMN baseline_target;
        ALTER TABLE devices DROP COLUMN sync_scope;
        ALTER TABLE mail_requests DROP COLUMN rule_version;
        PRAGMA user_version=20;
        INSERT INTO devices(id,token_hash) VALUES('test-client',zeroblob(32));",
    )
    .unwrap();
    let account = request(
        "account",
        json!({"type":"create_account","provider":"graph","config_id":"graph","label":"test"}),
    );
    command(&mut c, &account, RuleVersion::ToRequired, false);
    let tx = c.transaction().unwrap();
    let mut authorized = mail::storage::load(&tx, "account")
        .unwrap_or_else(|_| panic!("account"))
        .unwrap();
    let Some(Data::Account(a)) = &mut authorized.data else {
        panic!("account")
    };
    a.status = "ready".into();
    a.remote_id = Some("remote-account".into());
    a.address = Some("owner@example.test".into());
    authorized.version += 1;
    mail::effects::apply_effect(
        &tx,
        "test-client",
        Effect {
            id: "authorize".into(),
            account_id: "account".into(),
            operation_id: None,
            kind: "authorization".into(),
            updates: vec![authorized],
        },
    )
    .unwrap_or_else(|_| panic!("authorization fixture"));
    tx.commit().unwrap();
    let draft = request(
        "draft",
        json!({"type":"create_draft","data":{"account_id":"account","mode":"new",
        "source_message_id":null,"to":[],"cc":[],"bcc":[{"name":"Test","address":"recipient@example.test"}],
        "subject":"Bcc only","body_text":"synthetic","attachments":[],"tags":[],"links":[]}}),
    );
    command(&mut c, &draft, RuleVersion::ToRequired, false);
    let legacy = request(
        "legacy-send",
        json!({"type":"queue","account_id":"account","action":{"type":"send",
        "draft_id":"draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}}),
    );
    assert_eq!(
        command(&mut c, &legacy, RuleVersion::ToRequired, false)["error"],
        "mail_recipient_required"
    );
    for schema in [19, 20] {
        c.pragma_update(None, "user_version", schema).unwrap();
        validate(&c).unwrap();
    }
    let old_bytes = c.query_row("SELECT request_json,response_json FROM mail_requests WHERE request_id='create-legacy-send'", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap();
    crate::core::storage::upgrade(&mut c).unwrap();
    let migrated = c.query_row("SELECT request_json,response_json,rule_version FROM mail_requests WHERE request_id='create-legacy-send'", [],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).unwrap();
    assert_eq!((migrated.0, migrated.1), old_bytes);
    assert_eq!(migrated.2, 1);
    validate(&c).unwrap();
    let mut current = legacy.clone();
    current.request_id = "new-send".into();
    current.mail_object_id = "new-attempt".into();
    assert_eq!(
        command(&mut c, &current, RuleVersion::CURRENT, true)["mail"]["data"]["state"],
        "queued"
    );
    validate(&c).unwrap();
    c.execute(
        "UPDATE mail_requests SET rule_version=2 WHERE request_id='create-legacy-send'",
        [],
    )
    .unwrap();
    assert!(
        validate(&c)
            .unwrap_err()
            .contains("invalid successful mail receipt status")
    );
    c.execute(
        "UPDATE mail_requests SET rule_version=1 WHERE request_id='create-legacy-send'",
        [],
    )
    .unwrap();
    c.execute(
        "UPDATE mail_requests SET rule_version=1 WHERE request_id='new-send'",
        [],
    )
    .unwrap();
    assert!(
        validate(&c)
            .unwrap_err()
            .contains("invalid failed mail receipt status")
    );
    c.execute(
        "UPDATE mail_requests SET rule_version=2 WHERE request_id='new-send'",
        [],
    )
    .unwrap();
    validate(&c).unwrap();
}

#[test]
fn mail_replay_context_borrows_history_and_preserves_owned_rule_results() {
    let actor = String::from("test-client");
    let mut account = request(
        "account",
        json!({"type":"create_account","provider":"graph",
        "config_id":"graph","label":"test"}),
    )
    .apply(None, &mail::Context::default())
    .unwrap();
    let Some(Data::Account(data)) = &mut account.data else {
        panic!("account")
    };
    data.status = "ready".into();
    data.remote_id = Some("remote-account".into());
    data.address = Some("owner@example.test".into());
    account.version = 2;
    let hash = "a".repeat(64);
    let mut owned = mail::Context {
        objects: BTreeMap::from([(account.id.clone(), account)]),
        blobs: BTreeMap::from([(hash.clone(), 3)]),
        actor_id: actor.clone(),
        send_claimed: false,
    };
    let draft = request(
        "draft",
        json!({"type":"create_draft","data":{"account_id":"account",
        "mode":"new","source_message_id":null,"to":[],"cc":[],
        "bcc":[{"name":"Recipient","address":"recipient@example.test"}],"subject":"Saved history",
        "body_text":"x".repeat(64*1024),"attachments":[{"hash":hash,"name":"fixture.bin",
            "content_type":"application/octet-stream","bytes":3}],"tags":[],"links":[]}}),
    )
    .apply(None, &owned)
    .unwrap();
    owned.objects.insert(draft.id.clone(), draft);
    // The owned context is the runtime comparison; Replay independently owns the
    // historical state that every later receipt must borrow, not clone or rebuild.
    let mut replay = Replay {
        schema: 23,
        objects: owned.objects.clone(),
        blobs: owned.blobs.clone(),
        claims: BTreeMap::new(),
        covered: BTreeSet::new(),
        history_count: 0,
    };
    let send = request(
        "send",
        json!({"type":"queue","account_id":"account","action":{
        "type":"send","draft_id":"draft","draft_version":1,"retry_of":null,"duplicate_warning_ack":false}}),
    );
    let view = replay.command_context(&actor, &send);
    assert!(std::ptr::eq(view.objects, &replay.objects));
    assert!(std::ptr::eq(view.blobs, &replay.blobs));
    assert!(std::ptr::eq(
        view.objects.get("draft").unwrap(),
        &replay.objects["draft"]
    ));
    assert!(std::ptr::eq(view.actor_id.as_ptr(), actor.as_ptr()));
    for rules in [RuleVersion::ToRequired, RuleVersion::AnyRecipient] {
        assert_eq!(
            send.apply_with_rules(None, &view, rules),
            send.apply_with_rules(None, &owned.view(), rules)
        );
    }
    assert_eq!(
        send.apply_with_rules(None, &view, RuleVersion::ToRequired),
        Err("mail_recipient_required")
    );
    assert_eq!(
        send.apply_with_rules(None, &view, RuleVersion::CURRENT)
            .unwrap(),
        send.apply(None, &owned).unwrap()
    );

    let mut updated = replay.objects["draft"].clone();
    updated.version += 1;
    replay
        .advance(Change {
            sequence: 4,
            device: actor.clone(),
            snapshot: updated,
        })
        .unwrap();
    let view = replay.command_context(&actor, &send);
    assert_eq!(view.objects["draft"].version, 2);
    assert!(std::ptr::eq(view.objects, &replay.objects));
    assert_eq!(
        send.apply_with_rules(None, &view, RuleVersion::CURRENT),
        Err("mail_draft_changed")
    );
    replay
        .claims
        .insert(("draft".into(), 1, "initial".into()), "claimed-send".into());
    let view = replay.command_context(&actor, &send);
    assert!(view.send_claimed);
    // A previous send claim still takes precedence over the stale draft version.
    assert_eq!(
        send.apply_with_rules(None, &view, RuleVersion::CURRENT),
        Err("mail_send_already_queued")
    );
}

#[test]
fn mail_search_streaming_validation_keeps_exact_content_and_row_coverage() {
    let mut c = Connection::open_in_memory().unwrap();
    // Permissive fixture columns let the validator encounter invalid SQLite types.
    // Full backup validation additionally checks the production STRICT schema.
    c.execute_batch(
        "CREATE TABLE mail_blobs(hash TEXT PRIMARY KEY,bytes);
        CREATE TABLE mail_message_search(object_id TEXT PRIMARY KEY,text);",
    )
    .unwrap();
    let body = json!({"text": "UPPER Case 中文\\\"\n".repeat(4096), "html":"<p>preserved original HTML</p>"});
    let raw = serde_json::to_vec(&body).unwrap();
    let hash = mail::storage::hash_bytes(&raw);
    c.execute("INSERT INTO mail_blobs VALUES(?1,?2)", (&hash, &raw))
        .unwrap();
    let mut objects = BTreeMap::new();
    let mut eager = BTreeMap::new();
    // Reverse/mixed-case insertion verifies the same binary ID order as BTreeMap.
    for id in ["message-z", "message-a", "message-A"] {
        let body_ref = if id == "message-z" {
            Value::Null
        } else {
            json!({"hash":hash,"bytes":raw.len()})
        };
        let message: MessageData = serde_json::from_value(json!({
            "account_id":"account","remote_id":id,"folder_ids":[],"remote_revision":null,
            "subject":id,"from":{"name":"From Name","address":"Sender@example.test"},
            "to":[{"name":"Receiver","address":"recipient@example.test"}],"cc":[],"reply_to":[],
            "received_at":null,"sent_at":null,"is_read":false,"is_draft":false,"remote_missing":false,
            "body":body_ref,"raw":null,"mime":null,"attachments":[],"content_complete":false,
            "content_error":null,"local":{"tags":["Tag"],"archived":false,"links":[]}
        })).unwrap();
        let text = mail::storage::search_text(
            &message,
            if message.body.is_some() {
                &body
            } else {
                &Value::Null
            },
        );
        c.execute("INSERT INTO mail_message_search VALUES(?1,?2)", (id, &text))
            .unwrap();
        eager.insert(id.to_owned(), text);
        objects.insert(
            id.to_owned(),
            Snapshot {
                id: id.into(),
                kind: mail::Kind::Message,
                version: 1,
                deleted: false,
                data: Some(Data::Message(Box::new(message))),
            },
        );
    }
    let actual: BTreeMap<String, String> = c
        .prepare("SELECT object_id,text FROM mail_message_search")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(eager, actual);
    validate_search(&c, &objects).unwrap();
    for (sql, error) in [
        (
            "DELETE FROM mail_message_search WHERE object_id='message-a'",
            SEARCH_MISMATCH,
        ),
        (
            "INSERT INTO mail_message_search VALUES('zz-extra','unexpected')",
            SEARCH_MISMATCH,
        ),
        (
            "UPDATE mail_message_search SET text='different' WHERE object_id='message-a'",
            SEARCH_MISMATCH,
        ),
        (
            "UPDATE mail_message_search SET text=zeroblob(1) WHERE object_id='message-a'",
            "invalid mail search text",
        ),
        (
            "UPDATE mail_blobs SET bytes=CAST(bytes AS TEXT)",
            "cannot read mail body",
        ),
        (
            "UPDATE mail_blobs SET bytes=x'7b'",
            "invalid stored mail body",
        ),
    ] {
        let tx = c.transaction().unwrap();
        tx.execute(sql, []).unwrap();
        assert!(
            validate_search(&tx, &objects).unwrap_err().contains(error),
            "{sql}"
        );
        tx.rollback().unwrap();
    }
    validate_search(&c, &objects).unwrap();
}

mod schema {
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

    fn observe(
        c: &mut Connection,
        key: &str,
        kind: &str,
        operation: Option<&str>,
        snapshot: Snapshot,
    ) {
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
        let execute: Mutation = serde_json::from_value(json!({"request_id":"execute","mail_object_id":"sync","base_version":1,"operation":{"type":"execute"}})).unwrap();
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
        let envelope = json!({"format":1,"iv":STANDARD.encode([0u8;12]),"ciphertext":STANDARD.encode([0u8;16])})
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
}
