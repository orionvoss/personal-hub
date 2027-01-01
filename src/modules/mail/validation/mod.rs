//! Validate immutable content bytes, search projections, replay commands and remote observations.
//! Provider credentials are checked as authenticated-encryption envelopes only;
//! restore does not require or attempt to recover the installation key.
mod private;
#[cfg(test)]
mod tests;
mod trash;

use super::{self as mail, Data, Effect, Kind, MessageData, Mutation, Snapshot};
use crate::core::{identity::valid_id, storage::ErrorContext};
use private::validate_private;
use rusqlite::{Connection, Row, Rows, Statement};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const SEARCH_MISMATCH: &str = "mail search differs from saved message content";

struct Change {
    sequence: i64,
    device: String,
    snapshot: Snapshot,
}

fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn bounded(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

struct Replay {
    objects: BTreeMap<String, Snapshot>,
    blobs: BTreeMap<String, u64>,
    covered: BTreeSet<i64>,
    history_count: usize,
    purged: BTreeSet<String>,
}

fn account<'a>(
    objects: &'a BTreeMap<String, Snapshot>,
    id: &str,
) -> Result<&'a mail::AccountData, String> {
    match objects.get(id).and_then(|s| s.data.as_ref()) {
        Some(Data::Account(a)) => Ok(a),
        _ => Err("mail private state references an invalid account".into()),
    }
}

pub(crate) fn validate(c: &Connection) -> Result<(), String> {
    let blobs = validate_blobs(c)?;
    let high: i64 = c
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM object_changes",
            [],
            |r| r.get(0),
        )
        .context("cannot read mail high watermark")?;
    let mut replay = Replay {
        objects: BTreeMap::new(),
        blobs,
        covered: BTreeSet::new(),
        history_count: 0,
        purged: BTreeSet::new(),
    };
    let mut history=c.prepare("SELECT sequence,receipt_namespace,mail_id,version,deleted,mail_data FROM object_changes WHERE entity_type='mail' ORDER BY sequence").context("cannot inspect mail history")?;
    let mut history = history.query([]).context("cannot read mail history")?;
    let floor = crate::core::storage::checkpoint(c).context("cannot inspect mail baseline")?;
    let mut next = next_change(&mut history)?;
    while next.as_ref().is_some_and(|n| n.sequence <= floor) {
        let change = next.take().unwrap();
        let s = change.snapshot;
        if s.deleted
            && c.query_row(
                "SELECT version=?2 FROM mail_objects WHERE id=?1",
                (&s.id, s.version),
                |r| r.get::<_, bool>(0),
            )
            .context("missing purged mail baseline")?
        {
            replay.purged.insert(s.id.clone());
        }
        if !valid_id(&change.device) {
            return Err("invalid mail baseline actor".into());
        }
        replay.objects.insert(s.id.clone(), s);
        next = next_change(&mut history)?;
    }
    for snapshot in replay.objects.values() {
        replay.references(snapshot)?;
    }
    // Conflicts at a given reference observe the same pre-state as a successful
    // command at that reference. Never advance state merely by reading a receipt.
    let mut receipts=c.prepare("SELECT reference_sequence,0,receipt_namespace,request_id,request_json,response_status,response_json,NULL FROM mail_requests UNION ALL SELECT reference_sequence,1,actor_receipt_namespace,id,observation_json,200,response_json,account_id FROM mail_effect_receipts ORDER BY 1,2,3,4").context("cannot inspect mail receipts")?;
    let mut receipts = receipts.query([]).context("cannot read mail receipts")?;
    while let Some(row) = receipts.next().context("cannot read mail receipt")? {
        let reference: i64 = row.get(0).context("invalid mail receipt reference")?;
        let effect: bool = row.get(1).context("invalid mail receipt type")?;
        let device: String = row.get(2).context("invalid mail receipt actor")?;
        let key: String = row.get(3).context("invalid mail receipt key")?;
        let encoded: String = row.get(4).context("invalid mail request encoding")?;
        let status: u16 = row.get(5).context("invalid mail response status")?;
        let response: String = row.get(6).context("invalid mail response encoding")?;
        if !valid_id(&device) || !valid_id(&key) || !(floor..=high).contains(&reference) {
            return Err("invalid mail receipt identity or reference".into());
        }
        while next.as_ref().is_some_and(|n| n.sequence <= reference) {
            replay.advance(next.take().unwrap())?;
            next = next_change(&mut history)?;
        }
        let expected = if effect {
            let observation: Effect =
                serde_json::from_str(&encoded).context("invalid mail observation")?;
            let account: String = row.get(7).context("invalid mail observation account")?;
            if observation.id != key
                || observation.account_id != account
                || !crate::core::storage::same_json(
                    &encoded,
                    &serde_json::to_string(&observation)
                        .context("cannot encode mail observation")?,
                )
            {
                return Err("noncanonical or inconsistent mail observation".into());
            }
            // The same source observation can contain a still-live folder
            // and a since-purged message. Replay every surviving transition.
            if observation.updates.iter().any(|s| s.deleted) {
                let mut live = observation.clone();
                live.updates.retain(|s| !s.deleted);
                if !live.updates.is_empty() {
                    mail::validate_effect(&live, &replay.objects, &replay.blobs)
                        .map_err(|_| "invalid mail observation transition")?;
                }
            } else {
                mail::validate_effect(&observation, &replay.objects, &replay.blobs)
                    .map_err(|_| "invalid mail observation transition")?;
            }
            let changes = replay.check_changes(c, reference, &device, &observation.updates)?;
            json!({"effect_id":key,"changes":changes})
        } else {
            let request: trash::Stored =
                serde_json::from_str(&encoded).context("invalid mail request")?;
            match request {
                trash::Stored::Batch(request) => {
                    if request.request_id != key
                        || !request.batch.valid()
                        || !crate::core::storage::same_json(&encoded, &json!(request).to_string())
                    {
                        return Err("invalid mail batch".into());
                    }
                    if status == 409 {
                        json!({"error":"mail_selection_changed"})
                    } else {
                        replay.batch(c, reference, &device, &request, &response)?
                    }
                }
                trash::Stored::Redacted { redacted } => {
                    if !valid_id(&redacted)
                        || !crate::core::storage::same_json(
                            &encoded,
                            &json!({"redacted":redacted}).to_string(),
                        )
                    {
                        return Err("invalid redacted mail key".into());
                    }
                    if status == 409 {
                        json!({})
                    } else {
                        replay.redacted(c, reference, &device, &redacted)?
                    }
                }
                trash::Stored::Single(mut request) => {
                    request.normalize().map_err(|_| "invalid mail command")?;
                    if request.request_id != key
                        || !crate::core::storage::same_json(
                            &encoded,
                            &serde_json::to_string(&request)
                                .context("cannot encode mail request")?,
                        )
                    {
                        return Err("noncanonical mail request".into());
                    }
                    let current = replay.objects.get(&request.mail_object_id);
                    match request.apply(current) {
                        Ok(candidate) => {
                            if status != 200 {
                                return Err("invalid successful mail receipt status".into());
                            }
                            replay
                                .check_changes(c, reference, &device, &[candidate])?
                                .remove(0)
                        }
                        Err(code) => {
                            if status != 409 || code == "version_exhausted" {
                                return Err("invalid failed mail receipt status".into());
                            }
                            json!({"error":code,"current":current})
                        }
                    }
                }
            }
        };
        if serde_json::from_str::<Value>(&response).context("invalid mail response JSON")?
            != expected
        {
            return Err("mail command and response disagree".into());
        }
    }
    while let Some(change) = next.take() {
        replay.advance(change)?;
        next = next_change(&mut history)?;
    }
    if replay.covered.len() != replay.history_count {
        return Err("mail history lacks exact receipt coverage".into());
    }
    let mut actual = BTreeMap::new();
    let mut objects = c
        .prepare("SELECT id,kind,version,deleted,data FROM mail_objects")
        .context("cannot inspect mail objects")?;
    let mut objects = objects.query([]).context("cannot read mail objects")?;
    while let Some(row) = objects.next().context("cannot read mail object")? {
        let snapshot = Snapshot::from_row(row).context("invalid mail stored object")?;
        if !snapshot.valid() {
            return Err("invalid stored snapshot".into());
        }
        actual.insert(snapshot.id.clone(), snapshot);
    }
    if actual != replay.objects {
        return Err("mail objects differ from final history".into());
    }
    if replay
        .objects
        .values()
        .any(|s| s.deleted && !replay.purged.contains(&s.id))
    {
        return Err("mail tombstone lacks a permanent deletion receipt".into());
    }
    validate_relations(c, &replay)?;
    validate_private(c, &replay.objects)?;
    Ok(())
}

fn decode_change(row: &Row<'_>) -> Result<Change, String> {
    let encoded: String = row.get(5).context("invalid mail history encoding")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).context("invalid mail history snapshot")?;
    let id: String = row.get(2).context("invalid mail history identity")?;
    let version: i64 = row.get(3).context("invalid mail history version")?;
    let deleted: bool = row.get(4).context("invalid mail history deletion")?;
    if !snapshot.valid()
        || snapshot.id != id
        || snapshot.version != version
        || snapshot.deleted != deleted
        || !crate::core::storage::same_json(
            &encoded,
            &serde_json::to_string(&snapshot).context("cannot encode mail history")?,
        )
    {
        return Err("inconsistent mail history snapshot".into());
    }
    Ok(Change {
        sequence: row.get(0).context("invalid mail sequence")?,
        device: row.get(1).context("invalid mail history actor")?,
        snapshot,
    })
}

fn next_change(rows: &mut Rows<'_>) -> Result<Option<Change>, String> {
    rows.next()
        .context("cannot read mail history")?
        .map(decode_change)
        .transpose()
}

impl Replay {
    fn advance(&mut self, change: Change) -> Result<(), String> {
        let s = change.snapshot;
        let old = self.objects.get(&s.id);
        if !valid_id(&change.device)
            || old.is_some_and(|o| o.deleted != s.deleted || o.kind != s.kind)
            || old.map_or(Some(1), |o| o.version.checked_add(1)) != Some(s.version)
        {
            return Err("invalid mail version history".into());
        }
        self.references(&s)?;
        self.objects.insert(s.id.clone(), s);
        self.history_count += 1;
        Ok(())
    }

    fn check_changes(
        &mut self,
        c: &Connection,
        reference: i64,
        device: &str,
        updates: &[Snapshot],
    ) -> Result<Vec<Value>, String> {
        let last = reference
            .checked_add(updates.len() as i64)
            .ok_or("mail sequence overflow")?;
        let mut query=c.prepare("SELECT sequence,receipt_namespace,mail_id,version,deleted,mail_data FROM object_changes WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence").context("cannot inspect mail receipt history")?;
        let mut rows = query
            .query((reference, last))
            .context("cannot read mail receipt history")?;
        let mut result = Vec::new();
        for (index, expected) in updates.iter().enumerate() {
            let change = next_change(&mut rows)?.ok_or("mail receipt is missing history")?;
            if change.sequence != reference + index as i64 + 1
                || change.device != device
                || change.snapshot != *expected
                || !self.covered.insert(change.sequence)
            {
                return Err("mail receipt differs from history or duplicates a change".into());
            }
            result.push(json!({"mail":expected,"sequence":change.sequence}));
        }
        Ok(result)
    }

    fn references(&self, s: &Snapshot) -> Result<(), String> {
        if s.blob_refs()
            .iter()
            .any(|r| self.blobs.get(&r.hash) != Some(&r.bytes))
        {
            return Err("mail snapshot references missing or inconsistent content".into());
        }
        if let Some(account) = s.account_id().filter(|_| s.kind != Kind::Account)
            && !matches!(
                self.objects.get(account).and_then(|a| a.data.as_ref()),
                Some(Data::Account(_))
            )
        {
            return Err("mail snapshot references an invalid account".into());
        }
        if let Some(Data::Message(m)) = &s.data
            && m.content_complete
            && (m.attachments.iter().any(|a| a.blob.is_none()) || m.mime.is_none())
        {
            return Err("mail content is marked complete without saved bytes".into());
        }
        Ok(())
    }
}

fn validate_blobs(c: &Connection) -> Result<BTreeMap<String, u64>, String> {
    let mut result = BTreeMap::new();
    let mut statement = c
        .prepare("SELECT hash,byte_length,bytes FROM mail_blobs")
        .context("cannot inspect mail blobs")?;
    let mut rows = statement.query([]).context("cannot read mail blobs")?;
    while let Some(row) = rows.next().context("cannot read mail blob")? {
        let key: String = row.get(0).context("invalid mail blob hash")?;
        let length = u64::try_from(row.get::<_, i64>(1).context("invalid mail blob length")?)
            .map_err(|_| "invalid mail blob length")?;
        let bytes = row
            .get_ref(2)
            .context("invalid mail blob bytes")?
            .as_blob()
            .context("invalid mail blob bytes")?;
        if length > 32 * 1024 * 1024
            || bytes.len() as u64 != length
            || !hash(&key)
            || Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                != key
        {
            return Err("mail blob bytes, hash or length disagree".into());
        }
        result.insert(key, length);
    }
    if c.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
        .context("cannot inspect mail schema")?
        > 30
    {
        let mut sources=c.prepare("SELECT hash,bytes FROM mail_blobs WHERE hash IN (SELECT mime_hash FROM mail_parts)").context("cannot inspect MIME sources")?;
        let mut parts = c
            .prepare("SELECT hash,byte_length,part_index FROM mail_parts WHERE mime_hash=?1")
            .context("cannot inspect MIME references")?;
        let mut sources = sources.query([]).context("cannot read MIME sources")?;
        while let Some(row) = sources.next().context("cannot read MIME source")? {
            let raw = row
                .get_ref(1)
                .context("missing MIME")?
                .as_blob()
                .context("invalid MIME")?;
            let message = mail_parser::MessageParser::default()
                .parse(raw)
                .ok_or("invalid MIME source")?;
            let attachments = message.attachments().collect::<Vec<_>>();
            let mut rows = parts
                .query([row.get::<_, String>(0).context("invalid MIME hash")?])
                .context("cannot read MIME references")?;
            while let Some(row) = rows.next().context("cannot read MIME reference")? {
                let key: String = row.get(0).context("invalid part hash")?;
                let length = row.get::<_, u32>(1).context("invalid part length")? as u64;
                let index = row.get::<_, u32>(2).context("invalid part index")? as usize;
                let (bytes, errors) = attachments
                    .get(index)
                    .ok_or("missing MIME part")?
                    .decoded_checked();
                if !errors.is_empty()
                    || bytes.len() as u64 != length
                    || mail::storage::hash_bytes(&bytes) != key
                {
                    return Err("invalid derived attachment".into());
                }
                result.insert(key, length);
            }
        }
    }
    Ok(result)
}

fn validate_relations(c: &Connection, replay: &Replay) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    for s in replay.objects.values() {
        match &s.data {
            Some(Data::Folder(d)) => {
                expected.insert(
                    (
                        d.account_id.clone(),
                        "folder".to_owned(),
                        d.remote_id.clone(),
                    ),
                    s.id.clone(),
                );
            }
            Some(Data::Message(d)) => {
                expected.insert(
                    (
                        d.account_id.clone(),
                        "message".to_owned(),
                        d.remote_id.clone(),
                    ),
                    s.id.clone(),
                );
                for folder in &d.folder_ids {
                    if !matches!(replay.objects.get(folder).and_then(|s|s.data.as_ref()),Some(Data::Folder(f)) if f.account_id==d.account_id)
                    {
                        return Err("mail message belongs to an invalid folder".into());
                    }
                }
            }
            _ => {}
        }
    }
    let mut actual = BTreeMap::new();
    let mut query = c
        .prepare("SELECT account_id,kind,remote_id,object_id FROM mail_remote_ids")
        .context("cannot inspect mail source identities")?;
    let mut rows = query
        .query([])
        .context("cannot read mail source identities")?;
    while let Some(row) = rows.next().context("cannot read mail source identity")? {
        let account: String = row.get(0).context("invalid mail source account")?;
        let kind: String = row.get(1).context("invalid mail source kind")?;
        let remote: String = row.get(2).context("invalid mail source identity")?;
        let id: String = row.get(3).context("invalid mail source object")?;
        if id != mail::storage::source_id(&kind, &account, &remote) {
            return Err("mail source identity hash differs".into());
        }
        actual.insert((account, kind, remote), id);
    }
    if actual != expected {
        return Err("mail source mappings differ from objects".into());
    }
    validate_search(c, &replay.objects)?;
    private::validate_cursors(c, &replay.objects)?;
    Ok(())
}

// Rebuild and compare one search projection at a time, without retaining mailbox bodies.
fn validate_search(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    // SQLite BINARY ordering matches the BTreeMap's UTF-8 byte ordering.
    let mut query = c
        .prepare("SELECT object_id,text FROM mail_message_search ORDER BY object_id COLLATE BINARY")
        .context("cannot inspect mail search")?;
    let mut rows = query.query([]).context("cannot read mail search")?;
    let mut bodies = c
        .prepare("SELECT bytes FROM mail_blobs WHERE hash=?1")
        .context("cannot read mail body")?;
    for (id, snapshot) in objects {
        let Some(Data::Message(message)) = &snapshot.data else {
            continue;
        };
        let row = rows
            .next()
            .context("cannot read mail search row")?
            .ok_or(SEARCH_MISMATCH)?;
        let actual_id = row
            .get_ref(0)
            .context("invalid mail search identity")?
            .as_str()
            .context("invalid mail search identity")?;
        let actual_text = row
            .get_ref(1)
            .context("invalid mail search text")?
            .as_str()
            .context("invalid mail search text")?;
        let expected = search_projection(&mut bodies, message)?;
        if actual_id != id || actual_text != expected {
            return Err(SEARCH_MISMATCH.into());
        }
    }
    if rows
        .next()
        .context("cannot read mail search row")?
        .is_some()
    {
        return Err(SEARCH_MISMATCH.into());
    }
    Ok(())
}

fn search_projection(bodies: &mut Statement<'_>, message: &MessageData) -> Result<String, String> {
    let body = if let Some(body) = &message.body {
        let mut rows = bodies
            .query([&body.hash])
            .context("cannot read mail body")?;
        let row = rows
            .next()
            .context("cannot read mail body")?
            .ok_or("cannot read mail body")?;
        let bytes = row
            .get_ref(0)
            .context("cannot read mail body")?
            .as_blob()
            .context("cannot read mail body")?;
        serde_json::from_slice::<Value>(bytes).context("invalid stored mail body")?
    } else {
        Value::Null
    };
    Ok(mail::storage::search_text(message, &body))
}
