use super::*;
use crate::mcp::private_fs;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use sha2::{Digest, Sha256};

fn legacy_digest(state: &State) -> String {
    let mut copy = state.clone();
    copy.integrity.clear();
    Sha256::digest(serde_json::to_vec(&copy).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn streaming_digest_matches_format_one_and_preserves_state() {
    let populated = State {
        format: 1,
        integrity: "previous integrity must not enter the digest".into(),
        binding: "fixture binding / \"资料\"\n".into(),
        generation: Some("fixture-generation".into()),
        device_id: Some("fixture-device".into()),
        stopped: Some("fixture-stop".into()),
        cursor: 42,
        baseline_complete: true,
        snapshots: BTreeMap::from([
            (
                "z:last".into(),
                json!({"nested":[null,false,0,-1,1.25],"escape":"\t\r\n\"\\\u{0000}"}),
            ),
            (
                "a:first".into(),
                json!({"content":"跨过缓冲边界".repeat(16_384)}),
            ),
        ]),
        pending: Some("pending".into()),
        operations: BTreeMap::from([
            (
                "pending".into(),
                Frozen {
                    tool: "record_create".into(),
                    arguments: json!({"request_id":"pending","content":"本机草稿"}),
                    generation: "fixture-generation".into(),
                    method: "POST".into(),
                    path: "/records".into(),
                    body: "{\"request_id\":\"pending\"}".into(),
                    outcome: None,
                },
            ),
            (
                "complete".into(),
                Frozen {
                    tool: "record_create".into(),
                    arguments: json!({"request_id":"complete"}),
                    generation: "fixture-generation".into(),
                    method: "POST".into(),
                    path: "/records".into(),
                    body: "{\"request_id\":\"complete\"}".into(),
                    outcome: Some(json!({"sequence":42,"record":{"id":"first"}})),
                },
            ),
        ]),
        drafts: BTreeMap::from([(
            "draft".into(),
            json!({"tool":"record_create","arguments":{"request_id":"draft","content":"待核对"}}),
        )]),
    };
    for mut state in [State::default(), populated] {
        let before = serde_json::to_vec(&state).unwrap();
        let expected = legacy_digest(&state);
        assert_eq!(state.digest().unwrap(), expected);
        assert_eq!(state.digest().unwrap(), expected);
        assert_eq!(serde_json::to_vec(&state).unwrap(), before);
    }
}

#[test]
fn journal_save_preserves_memory_on_success_and_failure_and_reopens_legacy_bytes() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = temporary.path().join("state");
    private_fs::create_directory(&directory).unwrap();
    let guard = private_fs::lock_directory(&directory, "fixture_in_use").unwrap();
    let binding = "fixture-binding";
    let mut journal = Journal::open(&directory, binding.into(), &guard, "fixture_in_use").unwrap();
    let original: State = serde_json::from_slice(
        &private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
    )
    .unwrap();
    journal.state.integrity = original.integrity;
    journal.state.snapshots.insert(
        "record:ordinary".into(),
        json!({"id":"ordinary","version":1,"deleted":false,"content":"本机内容"}),
    );
    let memory_before = serde_json::to_vec(&journal.state).unwrap();
    let mut expected = journal.state.clone();
    expected.integrity = legacy_digest(&expected);
    let expected_bytes = serde_json::to_vec(&expected).unwrap();

    journal.save().unwrap();
    assert_eq!(serde_json::to_vec(&journal.state).unwrap(), memory_before);
    assert_eq!(
        private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
        expected_bytes
    );

    // Fail publication before it can replace the valid journal. The original
    // digest marker and all caller mutations must remain available to Session.
    journal.state.cursor = 1;
    let memory_before_failure = serde_json::to_vec(&journal.state).unwrap();
    journal.directory = temporary.path().join("missing");
    assert_eq!(journal.save().unwrap_err(), "journal_unavailable");
    assert_eq!(
        serde_json::to_vec(&journal.state).unwrap(),
        memory_before_failure
    );
    assert_eq!(
        private_fs::read(&directory.join("state.json"), 1024 * 1024).unwrap(),
        expected_bytes
    );
    drop(journal);
    let reopened = Journal::open(&directory, binding.into(), &guard, "fixture_in_use").unwrap();
    assert_eq!(serde_json::to_vec(&reopened.state).unwrap(), expected_bytes);
}

#[test]
fn vault_cache_compaction_keeps_wire_validation_separate_and_preserves_other_domains() {
    let header = json!({"id":"vault-header","kind":"header","version":1,"deleted":false,"data":{
        "format":1,"vault_id":"fixture-vault","key_id":"fixture-key",
        "kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([0;16])},
        "wrap":{"iv":STANDARD.encode([1;12]),"ciphertext":STANDARD.encode([2;48])}}});
    let item = json!({"id":"fixture-item","kind":"item","version":1,"deleted":false,"data":{
        "format":1,"vault_id":"fixture-vault","key_id":"fixture-key","revision_id":"fixture-revision",
        "iv":STANDARD.encode([3;12]),"ciphertext":STANDARD.encode(vec![4;65_552])}});
    let record = json!({"id":"ordinary","version":1,"deleted":false,"content":"ordinary domain"});
    let mut state = State {
        snapshots: BTreeMap::from([
            ("vault:vault-header".into(), header.clone()),
            ("vault:fixture-item".into(), item.clone()),
            ("record:ordinary".into(), record.clone()),
        ]),
        ..State::default()
    };
    let old_digest = state.digest().unwrap();
    assert!(state.compact_vault_snapshots().unwrap());
    assert!(state.valid());
    assert_ne!(state.digest().unwrap(), old_digest);
    assert_eq!(state.snapshots["record:ordinary"], record);
    assert!(!state.compact_vault_snapshots().unwrap());
    for id in ["vault:vault-header", "vault:fixture-item"] {
        let metadata = &state.snapshots[id];
        assert!(super::super::baseline::valid_cached("vault", metadata));
        assert!(!super::super::baseline::valid("vault", metadata));
        assert!(metadata.to_string().len() < 512);
        assert!(metadata.get("data").is_none());
        assert_eq!(metadata["vault_id"], "fixture-vault");
        assert_eq!(metadata["key_id"], "fixture-key");
    }
    let mut invalid = item;
    invalid["data"]["iv"] = json!("invalid");
    assert!(super::super::baseline::compact_vault(&invalid).is_none());
    let mut mixed = state.snapshots["vault:fixture-item"].clone();
    mixed["ciphertext"] = json!("not allowed in metadata");
    assert!(!super::super::baseline::valid_cached("vault", &mixed));
    assert!(super::super::baseline::compact_vault(&mixed).is_none());
    let tombstone =
        json!({"id":"removed-item","kind":"item","version":2,"deleted":true,"data":null});
    let metadata = super::super::baseline::compact_vault(&tombstone).unwrap();
    assert!(super::super::baseline::valid_cached("vault", &metadata));
    assert!(metadata["vault_id"].is_null() && metadata["key_id"].is_null());
}
