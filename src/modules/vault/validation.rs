//! Replay ciphertext envelopes and their exact receipts, without decrypting secrets.
use super::{Kind, Mutation, Snapshot, validate_context};
use crate::core::{identity::valid_id, storage::ErrorContext as Context};
use rusqlite::{Connection, Row, Rows};
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct Change {
    sequence: i64,
    device: String,
    snapshot: Snapshot,
}

fn next_change(rows: &mut Rows<'_>) -> Result<Option<Change>, String> {
    rows.next()
        .context("cannot read vault history")?
        .map(decode_change)
        .transpose()
}

fn decode_change(row: &Row<'_>) -> Result<Change, String> {
    let encoded: String = row.get(5).context("invalid vault history encoding")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).context("invalid vault history envelope")?;
    let id: String = row.get(2).context("invalid vault history identity")?;
    let version: i64 = row.get(3).context("invalid vault history version")?;
    let deleted: bool = row.get(4).context("invalid vault history deletion")?;
    if !snapshot.valid()
        || snapshot.id != id
        || snapshot.version != version
        || snapshot.deleted != deleted
        || serde_json::to_string(&snapshot).context("cannot encode vault history")? != encoded
    {
        return Err("vault history metadata or envelope is inconsistent".into());
    }
    Ok(Change {
        sequence: row.get(0).context("invalid vault sequence")?,
        device: row.get(1).context("invalid vault source")?,
        snapshot,
    })
}

#[derive(Default)]
struct Replay {
    objects: BTreeMap<String, Snapshot>,
    active_items: i64,
}

impl Replay {
    fn context(&self, candidate: &Snapshot) -> Result<(), &'static str> {
        validate_context(
            candidate,
            self.objects.get("vault-header"),
            self.active_items,
            self.objects.get(&candidate.id),
        )
    }

    fn advance(&mut self, snapshot: Snapshot) -> Result<(), String> {
        let previous = self.objects.get(&snapshot.id);
        if !snapshot.valid()
            || previous.is_some_and(|old| old.deleted || old.kind != snapshot.kind)
            || previous.map_or(Some(1), |old| old.version.checked_add(1)) != Some(snapshot.version)
            || (snapshot.version == 1 && snapshot.deleted)
        {
            return Err("invalid vault version history".into());
        }
        self.context(&snapshot)
            .map_err(|_| "vault history has inconsistent header references or limits")?;
        if snapshot.kind == Kind::Item {
            if previous.is_none() {
                self.active_items += 1;
            } else if snapshot.deleted {
                self.active_items = self
                    .active_items
                    .checked_sub(1)
                    .ok_or("invalid vault active count")?;
            }
        }
        self.objects.insert(snapshot.id.clone(), snapshot);
        Ok(())
    }
}

pub(crate) fn validate(connection: &Connection, schema: i32) -> Result<(), String> {
    if schema < 18 {
        return Ok(());
    }
    let high: i64 = connection
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |r| r.get(0),
        )
        .context("cannot read vault high watermark")?;
    let mut history = connection.prepare(
        "SELECT sequence,receipt_namespace,vault_id,version,deleted,vault_data FROM object_changes WHERE entity_type='vault' ORDER BY sequence",
    ).context("cannot inspect vault history")?;
    let mut history = history.query([]).context("cannot read vault history")?;
    let mut next = next_change(&mut history)?;
    let mut replay = Replay::default();
    let mut receipts = connection.prepare(
        "SELECT receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence FROM vault_requests ORDER BY reference_sequence,receipt_namespace,request_id",
    ).context("cannot inspect vault receipts")?;
    let mut receipts = receipts.query([]).context("cannot read vault receipts")?;
    while let Some(row) = receipts.next().context("cannot read vault receipt")? {
        let device: String = row.get(0).context("invalid vault device")?;
        let key: String = row.get(1).context("invalid vault request identity")?;
        let encoded: String = row.get(2).context("invalid vault request encoding")?;
        let status: u16 = row.get(3).context("invalid vault response status")?;
        let response: String = row.get(4).context("invalid vault response encoding")?;
        let reference: i64 = row.get(5).context("invalid vault reference sequence")?;
        if !valid_id(&device) || !(0..=high).contains(&reference) {
            return Err("invalid vault request reference".into());
        }
        while next
            .as_ref()
            .is_some_and(|change| change.sequence <= reference)
        {
            replay.advance(next.take().unwrap().snapshot)?;
            next = next_change(&mut history)?;
        }
        let mut request: Mutation =
            serde_json::from_str(&encoded).context("invalid vault request")?;
        request
            .normalize()
            .map_err(|_| "invalid vault request envelope")?;
        if request.request_id != key
            || serde_json::to_string(&request).context("cannot encode vault request")? != encoded
        {
            return Err("noncanonical vault request".into());
        }
        let response: Value =
            serde_json::from_str(&response).context("invalid vault response JSON")?;
        let current = replay.objects.get(&request.vault_object_id);
        let effect = request.apply(current).and_then(|candidate| {
            replay.context(&candidate)?;
            Ok(candidate)
        });
        let expected = match effect {
            Ok(candidate) => {
                let change = next.as_ref().ok_or("missing vault success history")?;
                if status != 200
                    || change.sequence != reference + 1
                    || change.device != device
                    || change.snapshot != candidate
                {
                    return Err("vault receipt and history disagree".into());
                }
                json!({"vault":candidate,"sequence":change.sequence})
            }
            Err(code) => {
                if status != 409 || code == "version_exhausted" {
                    return Err("invalid vault conflict receipt".into());
                }
                json!({"error":code,"current":current})
            }
        };
        if response != expected {
            return Err("vault command and response disagree".into());
        }
    }
    while let Some(change) = next.take() {
        replay.advance(change.snapshot)?;
        next = next_change(&mut history)?;
    }
    let mut actual = BTreeMap::new();
    let mut objects = connection
        .prepare("SELECT id,kind,version,deleted,data FROM vault_objects")
        .context("cannot inspect vault objects")?;
    let mut objects = objects.query([]).context("cannot read vault objects")?;
    while let Some(row) = objects.next().context("cannot read vault object")? {
        let snapshot = Snapshot::from_row(row).context("invalid vault stored envelope")?;
        let raw: Option<String> = row.get(4).context("invalid vault stored data")?;
        let canonical = snapshot
            .data
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .context("cannot encode vault data")?;
        if !snapshot.valid() || raw != canonical {
            return Err("noncanonical vault stored envelope".into());
        }
        actual.insert(snapshot.id.clone(), snapshot);
    }
    if actual != replay.objects {
        return Err("vault objects differ from final history".into());
    }
    Ok(())
}
