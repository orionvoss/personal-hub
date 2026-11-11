use crate::modules::mail::model::*;
use serde_json::json;

#[test]
fn mail_unknown_retry_preserves_frozen_content_after_local_draft_changes() {
    let account:Snapshot=serde_json::from_value(json!({"id":"account","kind":"account","version":2,"deleted":false,"data":{"provider":"graph","config_id":"graph","label":"Synthetic","enabled":true,"remote_id":"remote-account","address":"owner@example.test","status":"ready","error":null,"last_sync_at":null}})).unwrap();
    let draft:DraftData=serde_json::from_value(json!({"account_id":"account","mode":"new","source_message_id":null,"to":[{"name":"Test","address":"test@example.test"}],"cc":[],"bcc":[],"subject":"Original frozen content","body_text":"Original body","attachments":[],"tags":[],"links":[]})).unwrap();
    let previous = Snapshot {
        id: "old-attempt".into(),
        kind: Kind::Operation,
        version: 3,
        deleted: false,
        data: Some(Data::Operation(Box::new(OperationData {
            account_id: "account".into(),
            action: Action::Send {
                draft_id: "draft".into(),
                draft_version: 1,
                retry_of: None,
                duplicate_warning_ack: false,
            },
            state: OperationState::Unknown,
            phase: "dispatch".into(),
            actor_id: "client".into(),
            frozen_draft: Some(draft.clone()),
            base_message: None,
            remote_draft_id: Some("old-remote-draft".into()),
            remote_ids: vec![],
            error: Some("mail_remote_response_lost".into()),
        }))),
    };
    let mut edited = draft.clone();
    edited.subject = "Later local edits".into();
    let current = Snapshot {
        id: "draft".into(),
        kind: Kind::Draft,
        version: 2,
        deleted: false,
        data: Some(Data::Draft(edited)),
    };
    let ctx = Context {
        objects: [account, previous.clone(), current]
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect(),
        actor_id: "client".into(),
        ..Context::default()
    };
    let mut request = Mutation {
        request_id: "retry-request".into(),
        mail_object_id: "new-attempt".into(),
        base_version: 0,
        operation: Operation::Queue {
            account_id: "account".into(),
            action: Action::Send {
                draft_id: "draft".into(),
                draft_version: 1,
                retry_of: Some("old-attempt".into()),
                duplicate_warning_ack: false,
            },
        },
    };
    request.normalize().unwrap();
    assert_eq!(
        request.apply(None, &ctx),
        Err("mail_duplicate_warning_required")
    );
    let Operation::Queue {
        action: Action::Send {
            duplicate_warning_ack,
            ..
        },
        ..
    } = &mut request.operation
    else {
        unreachable!()
    };
    *duplicate_warning_ack = true;
    let next = request.apply(None, &ctx).unwrap();
    let Some(Data::Operation(op)) = next.data else {
        unreachable!()
    };
    assert_eq!(op.frozen_draft, Some(draft));
    assert_eq!(op.state, OperationState::Queued);
    assert!(op.remote_draft_id.is_none());
    let execute = Mutation {
        request_id: "no-replay".into(),
        mail_object_id: previous.id.clone(),
        base_version: previous.version,
        operation: Operation::Execute {},
    };
    assert_eq!(
        execute.apply(Some(&previous), &ctx),
        Err("mail_operation_not_queued")
    );
}
