//! Decode history and replay version transitions and receipt coverage.
use super::{Change, ErrorContext, Replay};
use crate::{
    core::identity::valid_id,
    modules::mail::{Action, ContextView, Data, Mutation, Operation, Snapshot},
};
use rusqlite::{Connection, Row, Rows};
use serde_json::{Value, json};
fn decode_change(row: &Row<'_>, schema: i32) -> Result<Change, String> {
    let encoded: String = row.get(5).context("invalid mail history encoding")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).context("invalid mail history snapshot")?;
    let id: String = row.get(2).context("invalid mail history identity")?;
    let version: i64 = row.get(3).context("invalid mail history version")?;
    let deleted: bool = row.get(4).context("invalid mail history deletion")?;
    if !snapshot.valid()
        || !super::supported_snapshot(&snapshot, schema)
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
pub(super) fn next_change(rows: &mut Rows<'_>, schema: i32) -> Result<Option<Change>, String> {
    rows.next()
        .context("cannot read mail history")?
        .map(|row| decode_change(row, schema))
        .transpose()
}

impl Replay {
    pub(super) fn advance(&mut self, change: Change) -> Result<(), String> {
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
    pub(super) fn command_context<'a>(
        &'a self,
        device: &'a str,
        request: &Mutation,
    ) -> ContextView<'a> {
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
        ContextView {
            objects: &self.objects,
            blobs: &self.blobs,
            actor_id: device,
            send_claimed,
        }
    }
    pub(super) fn check_changes(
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
            let change =
                next_change(&mut rows, self.schema)?.ok_or("mail receipt is missing history")?;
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
