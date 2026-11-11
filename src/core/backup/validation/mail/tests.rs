use super::*;
mod schema;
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
