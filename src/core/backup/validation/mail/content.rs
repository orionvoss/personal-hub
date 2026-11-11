//! Verify immutable content bytes, snapshot references and derived source mappings.
use super::{ErrorContext, Replay, account, bounded, hash, private::validate_cursors};
use crate::modules::mail::{self, Action, Data, Kind, Provider, Snapshot};
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
impl Replay {
    pub(super) fn references(&self, s: &Snapshot) -> Result<(), String> {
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
}

pub(super) fn validate_blobs(c: &Connection) -> Result<BTreeMap<String, u64>, String> {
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

pub(super) fn validate_relations(c: &Connection, replay: &Replay) -> Result<(), String> {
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
