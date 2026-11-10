//! Validate immutable bytes and replay local commands and remote observations.
//! Provider credentials are checked as authenticated-encryption envelopes only;
//! restore does not require or attempt to recover the installation key.
use super::super::error::Context as ErrorContext;
use crate::{
    core::identity::valid_id,
    modules::mail::{
        self, Action, Context, Data, Effect, Kind, Mutation, Operation, Provider, Snapshot,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, Row, Rows};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

struct Change {
    sequence: i64,
    device: String,
    snapshot: Snapshot,
}
type Claim = (String, i64, String);

fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn bounded(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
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
        || serde_json::to_string(&snapshot).context("cannot encode mail history")? != encoded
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

struct Replay {
    objects: BTreeMap<String, Snapshot>,
    blobs: BTreeMap<String, u64>,
    claims: BTreeMap<Claim, String>,
    covered: BTreeSet<i64>,
    history_count: usize,
}
impl Replay {
    fn advance(&mut self, change: Change) -> Result<(), String> {
        let s = change.snapshot;
        let old = self.objects.get(&s.id);
        if !valid_id(&change.device)
            || old.is_some_and(|o| o.deleted || o.kind != s.kind)
            || old.map_or(Some(1), |o| o.version.checked_add(1)) != Some(s.version)
            || (old.is_none() && s.deleted)
        {
            return Err("invalid mail version history".into());
        }
        self.references(&s)?;
        if s.version == 1
            && let Some(Data::Operation(op)) = &s.data
            && let Action::Send {
                draft_id,
                draft_version,
                retry_of,
                ..
            } = &op.action
            && self
                .claims
                .insert(
                    (
                        draft_id.clone(),
                        *draft_version,
                        retry_of.clone().unwrap_or_else(|| "initial".into()),
                    ),
                    s.id.clone(),
                )
                .is_some()
        {
            return Err("duplicate mail send claim in history".into());
        }
        self.objects.insert(s.id.clone(), s);
        self.history_count += 1;
        Ok(())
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
        if let Some(Data::Message(m)) = &s.data {
            let provider = self.objects.get(&m.account_id).and_then(|a| match &a.data {
                Some(Data::Account(a)) => Some(a.provider),
                _ => None,
            });
            if m.content_complete
                && (m.attachments.iter().any(|a| a.blob.is_none())
                    || (provider == Some(Provider::Graph) && m.mime.is_none()))
            {
                return Err("mail content is marked complete without saved bytes".into());
            }
        }
        Ok(())
    }
    fn command_context(&self, device: &str, request: &Mutation) -> Context {
        let send_claimed = match &request.operation {
            Operation::Queue {
                action:
                    Action::Send {
                        draft_id,
                        draft_version,
                        retry_of,
                        ..
                    },
                ..
            } => self.claims.contains_key(&(
                draft_id.clone(),
                *draft_version,
                retry_of.clone().unwrap_or_else(|| "initial".into()),
            )),
            _ => false,
        };
        Context {
            objects: self.objects.clone(),
            blobs: self.blobs.clone(),
            actor_id: device.to_owned(),
            send_claimed,
        }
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
        let mut query=c.prepare("SELECT sequence,device_id,mail_id,version,deleted,mail_data FROM sync_changes WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence").context("cannot inspect mail receipt history")?;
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
}

pub(super) fn validate(c: &Connection) -> Result<(), String> {
    let blobs = validate_blobs(c)?;
    let high: i64 = c
        .query_row(
            "SELECT coalesce(max(sequence),0) FROM sync_changes",
            [],
            |r| r.get(0),
        )
        .context("cannot read mail high watermark")?;
    let mut replay = Replay {
        objects: BTreeMap::new(),
        blobs,
        claims: BTreeMap::new(),
        covered: BTreeSet::new(),
        history_count: 0,
    };
    let mut history=c.prepare("SELECT sequence,device_id,mail_id,version,deleted,mail_data FROM sync_changes WHERE entity_type='mail' ORDER BY sequence").context("cannot inspect mail history")?;
    let mut history = history.query([]).context("cannot read mail history")?;
    let mut next = next_change(&mut history)?;
    // Conflicts at a given reference observe the same pre-state as a successful
    // command at that reference. Never advance state merely by reading a receipt.
    let mut receipts=c.prepare("SELECT reference_sequence,0,device_id,request_id,request_json,response_status,response_json,NULL,NULL FROM mail_requests UNION ALL SELECT reference_sequence,1,actor_device_id,id,observation_json,200,response_json,account_id,operation_id FROM mail_effect_receipts ORDER BY 1,2,3,4").context("cannot inspect mail receipts")?;
    let mut receipts = receipts.query([]).context("cannot read mail receipts")?;
    while let Some(row) = receipts.next().context("cannot read mail receipt")? {
        let reference: i64 = row.get(0).context("invalid mail receipt reference")?;
        let effect: bool = row.get(1).context("invalid mail receipt type")?;
        let device: String = row.get(2).context("invalid mail receipt actor")?;
        let key: String = row.get(3).context("invalid mail receipt key")?;
        let encoded: String = row.get(4).context("invalid mail request encoding")?;
        let status: u16 = row.get(5).context("invalid mail response status")?;
        let response: String = row.get(6).context("invalid mail response encoding")?;
        if !valid_id(&device) || !valid_id(&key) || !(0..=high).contains(&reference) {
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
            let operation: Option<String> =
                row.get(8).context("invalid mail observation operation")?;
            if observation.id != key
                || observation.account_id != account
                || observation.operation_id != operation
                || serde_json::to_string(&observation).context("cannot encode mail observation")?
                    != encoded
            {
                return Err("noncanonical or inconsistent mail observation".into());
            }
            mail::validate_effect(&observation, &replay.objects, &replay.blobs)
                .map_err(|_| "invalid mail observation transition")?;
            let changes = replay.check_changes(c, reference, &device, &observation.updates)?;
            json!({"effect_id":key,"changes":changes})
        } else {
            let mut request: Mutation =
                serde_json::from_str(&encoded).context("invalid mail request")?;
            request.normalize().map_err(|_| "invalid mail command")?;
            if request.request_id != key
                || serde_json::to_string(&request).context("cannot encode mail request")? != encoded
            {
                return Err("noncanonical mail request".into());
            }
            let ctx = replay.command_context(&device, &request);
            let current = replay.objects.get(&request.mail_object_id);
            match request.apply(current, &ctx) {
                Ok(candidate) => {
                    if status != 200 {
                        return Err("invalid successful mail receipt status".into());
                    }
                    replay
                        .check_changes(c, reference, &device, &[candidate])?
                        .remove(0)
                }
                Err(code) => {
                    if status != 409
                        || matches!(code, "version_exhausted" | "mail_attachment_unavailable")
                    {
                        return Err("invalid failed mail receipt status".into());
                    }
                    json!({"error":code,"current":current})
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
        let raw: Option<String> = row.get(4).context("invalid mail stored data")?;
        if !snapshot.valid()
            || raw
                != snapshot
                    .data
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .context("cannot encode mail object")?
        {
            return Err("noncanonical mail stored object".into());
        }
        actual.insert(snapshot.id.clone(), snapshot);
    }
    if actual != replay.objects {
        return Err("mail objects differ from final history".into());
    }
    validate_relations(c, &replay)?;
    validate_private(c, &replay.objects)?;
    Ok(())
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
        let bytes: Vec<u8> = row.get(2).context("invalid mail blob bytes")?;
        if length > 32 * 1024 * 1024
            || bytes.len() as u64 != length
            || !hash(&key)
            || Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                != key
        {
            return Err("mail blob bytes, hash or length disagree".into());
        }
        result.insert(key, length);
    }
    Ok(result)
}

fn validate_relations(c: &Connection, replay: &Replay) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    let mut searches = BTreeMap::new();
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
                let body = if let Some(body) = &d.body {
                    let raw =
                        mail::storage::blob(c, &body.hash).map_err(|_| "cannot read mail body")?;
                    serde_json::from_slice::<Value>(&raw).context("invalid stored mail body")?
                } else {
                    Value::Null
                };
                searches.insert(s.id.clone(), mail::storage::search_text(d, &body));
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
    let mut actual = BTreeMap::new();
    let mut query = c
        .prepare("SELECT object_id,text FROM mail_message_search")
        .context("cannot inspect mail search")?;
    let mut rows = query.query([]).context("cannot read mail search")?;
    while let Some(row) = rows.next().context("cannot read mail search row")? {
        actual.insert(
            row.get::<_, String>(0)
                .context("invalid mail search identity")?,
            row.get::<_, String>(1)
                .context("invalid mail search text")?,
        );
    }
    if actual != searches {
        return Err("mail search differs from saved message content".into());
    }
    let mut claims = BTreeMap::new();
    let mut query = c
        .prepare("SELECT draft_id,draft_version,attempt_key,operation_id FROM mail_send_claims")
        .context("cannot inspect mail send claims")?;
    let mut rows = query.query([]).context("cannot read mail send claims")?;
    while let Some(row) = rows.next().context("cannot read mail send claim")? {
        claims.insert(
            (
                row.get::<_, String>(0).context("invalid send draft")?,
                row.get::<_, i64>(1).context("invalid send draft version")?,
                row.get::<_, String>(2).context("invalid send attempt")?,
            ),
            row.get::<_, String>(3).context("invalid send operation")?,
        );
    }
    if claims != replay.claims {
        return Err("mail send claims differ from queued history".into());
    }
    validate_draft_links(c, &replay.objects)?;
    validate_cursors(c, &replay.objects)?;
    Ok(())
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

fn validate_draft_links(
    c: &Connection,
    objects: &BTreeMap<String, Snapshot>,
) -> Result<(), String> {
    let mut query=c.prepare("SELECT draft_id,account_id,remote_id,draft_version,remote_revision FROM mail_draft_links").context("cannot inspect remote draft links")?;
    let mut rows = query.query([]).context("cannot read remote draft links")?;
    while let Some(row) = rows.next().context("cannot read remote draft link")? {
        let draft: String = row.get(0).context("invalid linked draft")?;
        let account_id: String = row.get(1).context("invalid linked draft account")?;
        let remote: String = row.get(2).context("invalid linked remote draft")?;
        let version: i64 = row.get(3).context("invalid linked draft version")?;
        let revision: Option<String> = row.get(4).context("invalid linked draft revision")?;
        if account(objects, &account_id)?.provider != Provider::Graph
            || !bounded(&remote, 4096)
            || revision.as_ref().is_some_and(|s| !bounded(s, 4096))
            || version < 1
            || !objects
                .get(&draft)
                .is_some_and(|s| s.kind == Kind::Draft && s.version >= version)
        {
            return Err("invalid remote draft link".into());
        }
        let matched = objects.values().any(|s| match &s.data {
            Some(Data::Operation(op))
                if op.account_id == account_id && op.remote_draft_id.as_ref() == Some(&remote) =>
            {
                match &op.action {
                    Action::SaveDraft {
                        draft_id,
                        draft_version,
                    }
                    | Action::Send {
                        draft_id,
                        draft_version,
                        ..
                    } => {
                        *draft_id == draft
                            && *draft_version == version
                            && op
                                .frozen_draft
                                .as_ref()
                                .is_some_and(|d| d.account_id == account_id)
                    }
                    _ => false,
                }
            }
            _ => false,
        });
        if !matched {
            return Err("remote draft link has no matching operation evidence".into());
        }
    }
    Ok(())
}

fn validate_cursors(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(deny_unknown_fields)]
    struct Cursor {
        format: u8,
        folder_id: String,
        delta_link: String,
    }
    let mut query = c
        .prepare("SELECT account_id,scope,cursor_json FROM mail_cursors")
        .context("cannot inspect mail cursors")?;
    let mut rows = query.query([]).context("cannot read mail cursors")?;
    while let Some(row) = rows.next().context("cannot read mail cursor")? {
        let id: String = row.get(0).context("invalid mail cursor account")?;
        let scope: String = row.get(1).context("invalid mail cursor scope")?;
        let encoded: String = row.get(2).context("invalid mail cursor encoding")?;
        if account(objects, &id)?.provider != Provider::Graph
            || !bounded(&scope, 4096 + 7)
            || encoded.len() > 32768
        {
            return Err("invalid mail cursor bounds".into());
        }
        let cursor: Cursor = serde_json::from_str(&encoded).context("invalid mail cursor JSON")?;
        if cursor.format!=1||scope!=format!("folder:{}",cursor.folder_id)||!bounded(&cursor.folder_id,4096)||!mail::providers::graph::valid_cursor_shape(&cursor.folder_id,&cursor.delta_link)
            || !objects.values().any(|s|matches!(&s.data,Some(Data::Folder(f)) if f.account_id==id&&f.remote_id==cursor.folder_id)) {return Err("inconsistent mail cursor or folder reference".into());}
    }
    Ok(())
}

fn encrypted_envelope(encoded: &str) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        format: u8,
        iv: String,
        ciphertext: String,
    }
    if encoded.len() > 90 * 1024 {
        return Err("mail credential envelope too large".into());
    }
    let envelope: Envelope =
        serde_json::from_str(encoded).context("invalid encrypted mail credential envelope")?;
    let iv = STANDARD
        .decode(&envelope.iv)
        .context("invalid encrypted mail nonce")?;
    let ciphertext = STANDARD
        .decode(&envelope.ciphertext)
        .context("invalid encrypted mail bytes")?;
    if envelope.format != 1
        || iv.len() != 12
        || !(16..=65_552).contains(&ciphertext.len())
        || STANDARD.encode(&iv) != envelope.iv
        || STANDARD.encode(&ciphertext) != envelope.ciphertext
    {
        return Err("invalid encrypted mail credential bounds".into());
    }
    Ok(())
}

fn validate_private(c: &Connection, objects: &BTreeMap<String, Snapshot>) -> Result<(), String> {
    let mut query = c
        .prepare("SELECT account_id,revision,encrypted_json FROM mail_credentials")
        .context("cannot inspect mail credentials")?;
    let mut rows = query.query([]).context("cannot read mail credentials")?;
    while let Some(row) = rows.next().context("cannot read mail credential")? {
        let id: String = row.get(0).context("invalid credential account")?;
        let revision: i64 = row.get(1).context("invalid credential revision")?;
        account(objects, &id)?;
        if revision < 1 {
            return Err("invalid mail credential revision".into());
        }
        encrypted_envelope(
            &row.get::<_, String>(2)
                .context("invalid credential encoding")?,
        )?;
    }
    let mut query=c.prepare("SELECT state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed FROM mail_authorizations").context("cannot inspect mail authorizations")?;
    let mut rows = query.query([]).context("cannot read mail authorizations")?;
    while let Some(row) = rows.next().context("cannot read mail authorization")? {
        let state: String = row.get(0).context("invalid mail authorization state")?;
        let id: String = row.get(1).context("invalid mail authorization account")?;
        let version: i64 = row.get(2).context("invalid mail authorization version")?;
        let provider: String = row.get(3).context("invalid mail authorization provider")?;
        let session: Vec<u8> = row.get(4).context("invalid mail authorization session")?;
        let device: String = row.get(5).context("invalid mail authorization device")?;
        let generation: String = row
            .get(6)
            .context("invalid mail authorization generation")?;
        let encoded: String = row.get(7).context("invalid mail authorization encoding")?;
        let expires: i64 = row.get(8).context("invalid mail authorization expiry")?;
        let consumed: i64 = row.get(9).context("invalid mail authorization state")?;
        if !hash(&state)
            || account(objects, &id)?.provider.as_str() != provider
            || !objects
                .get(&id)
                .is_some_and(|s| version > 0 && version <= s.version)
            || session.len() != 32
            || !valid_id(&device)
            || !hash(&generation)
            || expires <= 0
            || !matches!(consumed, 0 | 1)
        {
            return Err("invalid mail authorization binding".into());
        }
        encrypted_envelope(&encoded)?;
    }
    Ok(())
}
