//! Persist each validated page before acknowledging its cursor.
use super::apply;
use crate::mcp::{client::Fault, session::Session};
use serde_json::{Value, json};

impl Session {
    pub(in crate::mcp) async fn sync_baseline(
        &mut self,
        arguments: &Value,
    ) -> Result<Value, Fault> {
        let pages = arguments["max_pages"].as_u64().unwrap_or(100);
        let size = arguments["page_size"].as_u64().unwrap_or(100);
        self.journal.state.baseline_complete = false;
        self.save()?;
        let mut applied = 0;
        for page_index in 0..pages {
            let before = self.journal.state.cursor;
            let page = self
                .http(
                    "GET",
                    "/sync/changes",
                    &[
                        ("after".into(), before.to_string()),
                        ("limit".into(), size.to_string()),
                    ],
                    None,
                )
                .await?;
            let staged = apply::stage(&self.journal.state, &page)?;
            // Validation only owns this page's updates. Keep the existing cache
            // in place; no complete-state clone is needed for atomic validation.
            self.journal.state.snapshots.extend(staged.snapshots);
            self.journal.state.cursor = staged.cursor;
            applied += staged.applied;
            // Persist before ACK; reconnect can acknowledge exactly this cursor.
            self.save()?;
            let ack = self
                .http(
                    "POST",
                    "/sync/ack",
                    &[],
                    Some(&json!({"cursor":self.journal.state.cursor}).to_string()),
                )
                .await?;
            if ack["acknowledged_cursor"] != self.journal.state.cursor {
                return Err(Fault::local("invalid_baseline_ack"));
            }
            if page["has_more"] == false {
                self.check_links()?;
                let me = self.connect().await?;
                if me["baseline_required"] != false {
                    return Err(Fault::local("baseline_required"));
                }
                self.journal.state.baseline_complete = true;
                self.save()?;
                return Ok(
                    json!({"complete":true,"pages":page_index+1,"applied":applied,"cursor":self.journal.state.cursor,
                    "snapshot_count":self.journal.state.snapshots.len(),"links_complete":true}),
                );
            }
        }
        Ok(
            json!({"complete":false,"pages":pages,"applied":applied,"cursor":self.journal.state.cursor,
            "snapshot_count":self.journal.state.snapshots.len(),"links_complete":false,"next_tool":"baseline_sync"}),
        )
    }
}
