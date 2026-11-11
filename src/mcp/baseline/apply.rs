//! Validate a page against a small overlay before changing the durable state.
use super::{compact_vault, valid};
use crate::mcp::{client::Fault, state::State};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) struct Page {
    pub snapshots: BTreeMap<String, Value>,
    pub cursor: i64,
    pub applied: usize,
    pub has_more: bool,
}

pub(super) fn stage(state: &State, page: &Value) -> Result<Page, Fault> {
    let changes = page["changes"]
        .as_array()
        .ok_or_else(|| Fault::local("invalid_baseline"))?;
    let mut staged = Page {
        snapshots: BTreeMap::new(),
        cursor: state.cursor,
        applied: changes.len(),
        has_more: page["has_more"] == true,
    };
    for change in changes {
        let sequence = change["sequence"]
            .as_i64()
            .ok_or_else(|| Fault::local("invalid_baseline"))?;
        let kind = change["entity_type"]
            .as_str()
            .ok_or_else(|| Fault::local("invalid_baseline"))?;
        let snapshot = &change[kind];
        if Some(sequence) != staged.cursor.checked_add(1) || !valid(kind, snapshot) {
            return Err(Fault::local("invalid_baseline"));
        }
        let key = format!("{kind}:{}", snapshot["id"].as_str().unwrap());
        let expected = staged
            .snapshots
            .get(&key)
            .or_else(|| state.snapshots.get(&key))
            .and_then(|v| v["version"].as_i64())
            .unwrap_or(0)
            .checked_add(1);
        if snapshot["version"].as_i64() != expected {
            return Err(Fault::local("invalid_baseline_version"));
        }
        let checkpoint = if kind == "vault" {
            compact_vault(snapshot).ok_or_else(|| Fault::local("invalid_baseline"))?
        } else {
            snapshot.clone()
        };
        staged.snapshots.insert(key, checkpoint);
        staged.cursor = sequence;
    }
    if page["next_cursor"] != staged.cursor
        || !page["has_more"].is_boolean()
        || !page["high_watermark"]
            .as_i64()
            .is_some_and(|n| n >= staged.cursor)
        || (staged.has_more && changes.is_empty())
        || (!staged.has_more && page["high_watermark"] != staged.cursor)
    {
        return Err(Fault::local("invalid_baseline"));
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_overlay_checks_repeated_versions_without_copying_or_mutating_saved_snapshots() {
        let mut state = State {
            cursor: 1,
            snapshots: BTreeMap::from([(
                "record:old".into(),
                json!({"id":"old","version":1,"deleted":false,"content":"retained"}),
            )]),
            ..State::default()
        };
        let mut page = json!({"changes":[
            {"sequence":2,"entity_type":"record","record":{"id":"new","version":1,"deleted":false,"content":"first"}},
            {"sequence":3,"entity_type":"record","record":{"id":"new","version":2,"deleted":false,"content":"latest"}},
            {"sequence":4,"entity_type":"record","record":{"id":"old","version":2,"deleted":true,"content":null}}
        ],"next_cursor":4,"has_more":false,"high_watermark":4});
        page["changes"][1]["record"]["version"] = json!(3);
        assert_eq!(
            stage(&state, &page).err().unwrap().code,
            "invalid_baseline_version"
        );
        assert_eq!(state.cursor, 1);
        assert_eq!(state.snapshots.len(), 1);
        assert_eq!(state.snapshots["record:old"]["content"], "retained");
        page["changes"][1]["record"]["version"] = json!(2);
        let staged = stage(&state, &page).unwrap_or_else(|fault| panic!("{}", fault.code));
        assert_eq!(staged.applied, 3);
        assert_eq!(staged.snapshots.len(), 2);
        assert_eq!(state.cursor, 1);
        assert_eq!(state.snapshots.len(), 1);
        state.snapshots.extend(staged.snapshots);
        state.cursor = staged.cursor;
        assert_eq!(state.cursor, 4);
        assert_eq!(state.snapshots["record:new"]["content"], "latest");
        assert_eq!(state.snapshots["record:old"]["deleted"], true);
        let empty = json!({"changes":[],"next_cursor":4,"has_more":false,"high_watermark":4});
        assert!(
            stage(&state, &empty)
                .unwrap_or_else(|fault| panic!("{}", fault.code))
                .snapshots
                .is_empty()
        );
    }
}
