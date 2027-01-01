use super::{Connection, ErrorContext, Kind, Mutation, Replay, Value, json, mail, next_change};
use mail::trash::{Action, Request};

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Stored {
    Single(Mutation),
    Batch(Request),
    Redacted { redacted: String },
}

impl Replay {
    pub(super) fn redacted(
        &mut self,
        c: &Connection,
        reference: i64,
        actor: &str,
        id: &str,
    ) -> Result<Value, String> {
        let seq = reference
            .checked_add(1)
            .ok_or("invalid redacted sequence")?;
        let present:bool = c.query_row("SELECT EXISTS(SELECT 1 FROM object_changes WHERE sequence=?1 AND mail_id=?2 AND deleted=1 AND receipt_namespace=?3)",(seq,id,actor),|r|r.get(0)).context("cannot inspect redacted receipt")?;
        if !present || !self.covered.insert(seq) {
            return Err("redacted receipt differs from mail history".into());
        }
        Ok(json!({"sequence":seq}))
    }

    pub(super) fn batch(
        &mut self,
        c: &Connection,
        reference: i64,
        actor: &str,
        req: &Request,
        response: &str,
    ) -> Result<Value, String> {
        let reply: Value = serde_json::from_str(response).context("invalid mail batch response")?;
        let affected = reply["affected"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("invalid mail batch size")?;
        let at = reply["at"]
            .as_i64()
            .filter(|t| *t > 0)
            .ok_or("invalid mail batch timestamp")?;
        let end = reference
            .checked_add(affected)
            .ok_or("invalid mail batch sequence")?;
        let mut stmt=c.prepare("SELECT sequence,receipt_namespace,mail_id,version,deleted,mail_data FROM object_changes
            WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence").context("cannot inspect mail batch")?;
        let mut rows = stmt
            .query((reference, end))
            .context("cannot read mail batch")?;
        let mut messages = 0;
        for i in 0..affected {
            let change = next_change(&mut rows)?.ok_or("missing mail batch history")?;
            let next = change.snapshot;
            let old = self
                .objects
                .get(&next.id)
                .ok_or("unknown mail batch object")?;
            if change.device != actor
                || change.sequence != reference + i + 1
                || !self.covered.insert(change.sequence)
                || old.kind != next.kind
                || old.version.checked_add(1) != Some(next.version)
            {
                return Err("invalid mail batch history".into());
            }
            if next.kind == Kind::Message {
                messages += 1;
            }
            if let Some(items) = req.batch.selection()
                && (items.len() != affected as usize
                    || next.kind != Kind::Message
                    || items[i as usize].0 != next.id
                    || items[i as usize].1 != old.version)
            {
                return Err("mail selection differs from receipt".into());
            }
            match &req.batch {
                Action::Archive { .. }
                | Action::Unarchive { .. }
                | Action::Trash { .. }
                | Action::Restore { .. } => {
                    if old.deleted {
                        if !next.deleted {
                            return Err("revived mail tombstone".into());
                        }
                    } else if req.batch.transition(old.clone(), at).as_ref() != Some(&next) {
                        return Err("invalid local mail transition".into());
                    }
                }
                action => {
                    if !old.deleted || !next.deleted || !self.purged.insert(next.id.clone()) {
                        return Err("invalid permanent deletion".into());
                    }
                    if let Action::DeleteMailbox {
                        account_id,
                        base_version,
                        ..
                    } = action
                    {
                        if i == affected - 1 {
                            if next.kind != Kind::Account
                                || next.id != *account_id
                                || old.version != *base_version
                            {
                                return Err("invalid mailbox deletion".into());
                            }
                        } else if next.kind == Kind::Account {
                            return Err("unexpected second mailbox".into());
                        }
                    } else if next.kind != Kind::Message {
                        return Err("invalid deleted kind".into());
                    }
                }
            }
        }
        if let Action::DeleteMailbox { messages: n, .. } | Action::Empty { messages: n, .. } =
            &req.batch
            && *n != messages
        {
            return Err("invalid deleted message count".into());
        }
        Ok(json!({"request_id":req.request_id,"sequence":end,"affected":affected,"at":at}))
    }
}
