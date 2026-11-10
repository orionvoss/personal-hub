use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;

fn header_data() -> HeaderData {
    serde_json::from_value(json!({"format":1,"vault_id":"test-vault","key_id":"test-key","kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":STANDARD.encode([0u8;16])},"wrap":{"iv":STANDARD.encode([1u8;12]),"ciphertext":STANDARD.encode([2u8;48])}})).unwrap()
}
fn item_data() -> ItemData {
    serde_json::from_value(json!({"format":1,"vault_id":"test-vault","key_id":"test-key","revision_id":"test-revision","iv":STANDARD.encode([3u8;12]),"ciphertext":STANDARD.encode([4u8;32])})).unwrap()
}
fn mutation(id: &str, base_version: i64, operation: Operation) -> Mutation {
    Mutation {
        request_id: "test-request".into(),
        vault_object_id: id.into(),
        base_version,
        operation,
    }
}
fn header() -> Snapshot {
    mutation(
        HEADER_ID,
        0,
        Operation::Initialize {
            data: header_data(),
        },
    )
    .apply(None)
    .unwrap()
}

#[test]
fn fixed_envelope_parameters_and_canonical_base64_are_required() {
    let mut h = header_data();
    assert!(h.valid());
    h.kdf.iterations = 1;
    assert!(!h.valid());
    h = header_data();
    h.kdf.salt.pop();
    assert!(!h.valid());
    h = header_data();
    // Non-zero pad bits must not admit a second spelling of the same bytes.
    h.kdf.salt = "AAAAAAAAAAAAAAAAAAAAAB==".into();
    assert!(!h.valid());
    h = header_data();
    h.wrap.iv = STANDARD.encode([0u8; 13]);
    assert!(!h.valid());
    h = header_data();
    h.wrap.ciphertext = STANDARD.encode([0u8; 47]);
    assert!(!h.valid());
    let mut item = item_data();
    item.ciphertext = STANDARD.encode(vec![0u8; 65_552]);
    assert!(item.valid());
    item.ciphertext = STANDARD.encode(vec![0u8; 65_553]);
    assert!(!item.valid());
    item = item_data();
    item.ciphertext = STANDARD.encode([0u8; 16]);
    assert!(!item.valid());
    let mut encoded = serde_json::to_value(header_data()).unwrap();
    encoded["master_password"] = json!("test-not-a-real-password");
    assert!(serde_json::from_value::<HeaderData>(encoded).is_err());
    let mut encoded = serde_json::to_value(item_data()).unwrap();
    encoded["title"] = json!("must-be-inside-ciphertext");
    assert!(serde_json::from_value::<Data>(encoded).is_err());
}

#[test]
fn header_identity_is_immutable_and_header_cannot_be_deleted() {
    let h = header();
    assert!(h.valid());
    let mut rewrapped = header_data();
    rewrapped.kdf.salt = STANDARD.encode([7u8; 16]);
    let next = mutation(
        HEADER_ID,
        1,
        Operation::Rewrap {
            data: rewrapped.clone(),
        },
    )
    .apply(Some(&h))
    .unwrap();
    assert_eq!(next.version, 2);
    assert!(next.valid());
    rewrapped.key_id = "replacement-key".into();
    assert_eq!(
        mutation(HEADER_ID, 1, Operation::Rewrap { data: rewrapped }).apply(Some(&h)),
        Err("vault_identity_mismatch")
    );
    assert_eq!(
        mutation(
            HEADER_ID,
            0,
            Operation::Initialize {
                data: header_data()
            }
        )
        .apply(Some(&h)),
        Err("version_conflict")
    );
    assert!(
        mutation(HEADER_ID, 1, Operation::Delete {})
            .normalize()
            .is_err()
    );
    let mut invalid = h;
    invalid.deleted = true;
    invalid.data = None;
    assert!(!invalid.valid());
}

#[test]
fn item_versions_and_tombstones_preserve_independent_identity() {
    let first = mutation("item-a", 0, Operation::Put { data: item_data() })
        .apply(None)
        .unwrap();
    assert_eq!(
        mutation("item-a", 0, Operation::Put { data: item_data() }).apply(Some(&first)),
        Err("version_conflict")
    );
    let mut changed = item_data();
    changed.revision_id = "new-revision".into();
    let second = mutation("item-a", 1, Operation::Put { data: changed })
        .apply(Some(&first))
        .unwrap();
    let deleted = mutation("item-a", 2, Operation::Delete {})
        .apply(Some(&second))
        .unwrap();
    assert!(deleted.valid());
    assert!(deleted.deleted);
    assert!(deleted.data.is_none());
    assert_eq!(
        mutation("item-a", 3, Operation::Put { data: item_data() }).apply(Some(&deleted)),
        Err("vault_item_deleted")
    );
    assert_eq!(
        mutation("item-b", 1, Operation::Put { data: item_data() }).apply(Some(&first)),
        Err("invalid_vault_snapshot")
    );
    let mut changed = item_data();
    changed.vault_id = "other-vault".into();
    assert_eq!(
        mutation("item-a", 1, Operation::Put { data: changed }).apply(Some(&first)),
        Err("vault_identity_mismatch")
    );
}

#[test]
fn items_require_the_confirmed_header_and_limit_only_new_live_objects() {
    let h = header();
    let first = mutation("item-a", 0, Operation::Put { data: item_data() })
        .apply(None)
        .unwrap();
    assert_eq!(
        validate_context(&first, None, 0, None),
        Err("vault_not_initialized")
    );
    assert_eq!(
        validate_context(&first, Some(&h), MAX_ITEMS, None),
        Err("vault_item_limit")
    );
    assert!(validate_context(&first, Some(&h), MAX_ITEMS - 1, None).is_ok());
    let edit = mutation("item-a", 1, Operation::Put { data: item_data() })
        .apply(Some(&first))
        .unwrap();
    assert!(validate_context(&edit, Some(&h), MAX_ITEMS, Some(&first)).is_ok());
    let mut other = header_data();
    other.vault_id = "other-vault".into();
    let other = mutation(HEADER_ID, 0, Operation::Initialize { data: other })
        .apply(None)
        .unwrap();
    assert_eq!(
        validate_context(&first, Some(&other), 0, None),
        Err("vault_identity_mismatch")
    );
    let mut full = first.clone();
    full.version = i64::MAX;
    assert_eq!(
        mutation("item-a", i64::MAX, Operation::Delete {}).apply(Some(&full)),
        Err("version_exhausted")
    );
}
