//! Verify immutable file bytes and replay material commands at their original watermarks.
use super::{Mutation, Snapshot};
use crate::core::{identity::valid_id, storage::ErrorContext as Context};
use rusqlite::{Connection, Row, Rows};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

struct Change {
    sequence: i64,
    device: String,
    snapshot: Snapshot,
}

fn blobs(connection: &Connection) -> Result<BTreeMap<String, u64>, String> {
    let mut statement = connection
        .prepare("SELECT hash,byte_length,length(bytes),bytes FROM material_blobs")
        .context("cannot inspect material blobs")?;
    let mut rows = statement.query([]).context("cannot read material blobs")?;
    let mut result = BTreeMap::new();
    while let Some(row) = rows.next().context("cannot read material blob")? {
        let hash: String = row.get(0).context("invalid material blob hash")?;
        let length: i64 = row.get(1).context("invalid material blob length")?;
        let actual: i64 = row.get(2).context("invalid material blob bytes")?;
        if !(0..=32 * 1024 * 1024).contains(&length) || length != actual {
            return Err("material blob length is inconsistent or exceeds limit".into());
        }
        let bytes = row
            .get_ref(3)
            .context("invalid material blob bytes")?
            .as_blob()
            .context("invalid material blob bytes")?;
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if hash != digest {
            return Err("material blob digest differs from actual bytes".into());
        }
        result.insert(hash, length as u64);
    }
    Ok(result)
}

fn decode_change(row: &Row<'_>) -> Result<Change, String> {
    let encoded: String = row.get(5).context("invalid material history encoding")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).context("invalid material history snapshot")?;
    let id: String = row.get(2).context("invalid material history identity")?;
    let version: i64 = row.get(3).context("invalid material history version")?;
    let deleted: bool = row.get(4).context("invalid material history deletion")?;
    if !snapshot.valid()
        || snapshot.id != id
        || snapshot.version != version
        || snapshot.deleted != deleted
        || serde_json::to_string(&snapshot).context("cannot encode material history")? != encoded
    {
        return Err("material history snapshot and metadata disagree".into());
    }
    Ok(Change {
        sequence: row.get(0).context("invalid material sequence")?,
        device: row.get(1).context("invalid material history actor")?,
        snapshot,
    })
}

fn next_change(rows: &mut Rows<'_>) -> Result<Option<Change>, String> {
    rows.next()
        .context("cannot read material history")?
        .map(decode_change)
        .transpose()
}

struct Replay {
    objects: BTreeMap<String, Snapshot>,
    blobs: BTreeMap<String, u64>,
    sequences: BTreeSet<i64>,
}

impl Replay {
    fn advance(&mut self, change: Change) -> Result<(), String> {
        let snapshot = change.snapshot;
        let previous = self.objects.get(&snapshot.id);
        if !valid_id(&change.device)
            || change.sequence < 1
            || previous.is_some_and(|old| old.deleted || old.kind != snapshot.kind)
            || previous.map_or(Some(1), |old| old.version.checked_add(1)) != Some(snapshot.version)
            || (previous.is_none() && snapshot.deleted)
        {
            return Err("invalid material version history".into());
        }
        if let Some(file) = snapshot.data.as_ref().and_then(|data| data.file.as_ref())
            && self.blobs.get(&file.hash) != Some(&file.bytes)
        {
            return Err("material history references missing or inconsistent file bytes".into());
        }
        self.sequences.insert(change.sequence);
        self.objects.insert(snapshot.id.clone(), snapshot);
        Ok(())
    }
}

pub(crate) fn validate(connection: &Connection, schema: i32) -> Result<(), String> {
    if schema < 20 {
        return Ok(());
    }
    let mut replay = Replay {
        objects: BTreeMap::new(),
        blobs: blobs(connection)?,
        sequences: BTreeSet::new(),
    };
    let high: i64 = connection
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |row| row.get(0),
        )
        .context("cannot read material high watermark")?;
    let mut statement = connection.prepare(
        "SELECT sequence,receipt_namespace,material_id,version,deleted,material_data FROM object_changes WHERE entity_type='material' ORDER BY sequence",
    ).context("cannot inspect material history")?;
    let mut history = statement
        .query([])
        .context("cannot read material history")?;
    let mut next = next_change(&mut history)?;
    let mut covered = BTreeSet::new();
    let mut statement = connection.prepare(
        "SELECT receipt_namespace,request_id,request_json,response_status,response_json,reference_sequence FROM material_requests ORDER BY reference_sequence,receipt_namespace,request_id",
    ).context("cannot inspect material receipts")?;
    let mut receipts = statement
        .query([])
        .context("cannot read material receipts")?;
    while let Some(row) = receipts.next().context("cannot read material receipt")? {
        let device: String = row.get(0).context("invalid material device")?;
        let key: String = row.get(1).context("invalid material request identity")?;
        let encoded: String = row.get(2).context("invalid material request encoding")?;
        let status: u16 = row.get(3).context("invalid material response status")?;
        let response: String = row.get(4).context("invalid material response encoding")?;
        let reference: i64 = row.get(5).context("invalid material reference sequence")?;
        if !valid_id(&device) || !(0..=high).contains(&reference) {
            return Err("invalid material request reference".into());
        }
        while next
            .as_ref()
            .is_some_and(|change| change.sequence <= reference)
        {
            replay.advance(next.take().unwrap())?;
            next = next_change(&mut history)?;
        }
        let mut request: Mutation =
            serde_json::from_str(&encoded).context("invalid material request")?;
        request
            .normalize()
            .map_err(|_| "invalid material request")?;
        if request.request_id != key
            || serde_json::to_string(&request).context("cannot encode material request")? != encoded
        {
            return Err("noncanonical material request".into());
        }
        let response: Value =
            serde_json::from_str(&response).context("invalid material response JSON")?;
        let current = replay.objects.get(&request.material_id);
        let expected = match request.apply(current, &replay.blobs) {
            Ok(candidate) => {
                let change = next.as_ref().ok_or("missing material success history")?;
                if status != 200
                    || Some(change.sequence) != reference.checked_add(1)
                    || change.device != device
                    || change.snapshot != candidate
                    || !covered.insert(change.sequence)
                {
                    return Err("material receipt and history disagree".into());
                }
                json!({"material":candidate,"sequence":change.sequence})
            }
            Err(code) => {
                if status != 409
                    || matches!(code, "version_exhausted" | "material_blob_unavailable")
                {
                    return Err("invalid material conflict receipt".into());
                }
                json!({"error":code,"current":current})
            }
        };
        if response != expected {
            return Err("material command and original response disagree".into());
        }
    }
    while let Some(change) = next.take() {
        replay.advance(change)?;
        next = next_change(&mut history)?;
    }
    if covered != replay.sequences {
        return Err("material history lacks unique successful receipts".into());
    }
    let mut actual = BTreeMap::new();
    let mut statement = connection
        .prepare("SELECT id,kind,version,deleted,data FROM material_entries")
        .context("cannot inspect material entries")?;
    let mut entries = statement
        .query([])
        .context("cannot read material entries")?;
    while let Some(row) = entries.next().context("cannot read material entry")? {
        let snapshot = Snapshot::from_row(row).context("invalid stored material snapshot")?;
        let raw: Option<String> = row.get(4).context("invalid material stored data")?;
        let canonical = snapshot
            .data
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .context("cannot encode material data")?;
        if !snapshot.valid() || raw != canonical {
            return Err("noncanonical material stored data".into());
        }
        actual.insert(snapshot.id.clone(), snapshot);
    }
    if actual != replay.objects {
        return Err("material entries differ from final history".into());
    }
    Ok(())
}
