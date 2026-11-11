//! Cross-object checks run only after the complete snapshot stream is applied.
use crate::{
    mcp::{client::Fault, session::Session},
    modules::time::todos::Todo,
};
impl Session {
    pub(super) fn check_links(&self) -> Result<(), Fault> {
        let header = self.journal.state.snapshots.get("vault:vault-header");
        for (key, snapshot) in &self.journal.state.snapshots {
            if key.starts_with("vault:")
                && snapshot["kind"] == "item"
                && header.is_none_or(|h| {
                    h["kind"] != "header"
                        || h["deleted"] != false
                        || (snapshot["deleted"] == false
                            && (snapshot["vault_id"] != h["vault_id"]
                                || snapshot["key_id"] != h["key_id"]))
                })
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
        }
        for (key, snapshot) in &self.journal.state.snapshots {
            if !key.starts_with("mail:")
                || snapshot["deleted"] == true
                || snapshot["kind"] == "account"
            {
                continue;
            }
            let data = &snapshot["data"];
            let account_id = data["account_id"]
                .as_str()
                .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
            if self
                .journal
                .state
                .snapshots
                .get(&format!("mail:{account_id}"))
                .is_none_or(|s| s["kind"] != "account" || s["deleted"] != false)
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
        }
        let mut graph = crate::modules::time::relations::Graph::default();
        let mut projects = Vec::new();
        let mut todos = Vec::new();
        let mut todo_series = Vec::new();
        for (key, snapshot) in &self.journal.state.snapshots {
            if key.starts_with("project:") {
                let p: crate::modules::time::projects::Project =
                    serde_json::from_value(snapshot.clone())
                        .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_project(&p);
                if !p.deleted {
                    projects.push(p);
                }
            } else if key.starts_with("todo:") {
                let t: Todo = serde_json::from_value(snapshot.clone())
                    .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_todo(&t);
                if let Some(source) = &t.source
                    && self
                        .journal
                        .state
                        .snapshots
                        .get(&format!("todo_series:{}", source.series_id))
                        .is_none_or(|s| {
                            s["version"]
                                .as_i64()
                                .is_none_or(|v| v < source.series_version)
                        })
                {
                    return Err(Fault::local("incomplete_baseline_links"));
                }
                if !t.deleted {
                    todos.push(t);
                }
            } else if key.starts_with("todo_series:") {
                let series: crate::modules::time::todo_series::TodoSeries =
                    serde_json::from_value(snapshot.clone())
                        .map_err(|_| Fault::local("invalid_baseline_links"))?;
                graph.put_todo_series(&series);
                if !series.deleted {
                    todo_series.push(series);
                }
            }
        }
        for p in &projects {
            graph
                .check_project(p)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }
        for t in &todos {
            graph
                .check_todo(t)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }
        for series in &todo_series {
            graph
                .check_todo_series(series)
                .map_err(|_| Fault::local("invalid_baseline_links"))?;
        }

        for snapshot in self.journal.state.snapshots.values() {
            if snapshot["kind"] != "bill_period" || snapshot["deleted"] == true {
                continue;
            }
            let data = &snapshot["data"];
            let plan = data["plan_id"]
                .as_str()
                .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
            if self
                .journal
                .state
                .snapshots
                .get(&format!("finance:{plan}"))
                .is_none_or(|s| s["kind"] != "bill_plan")
            {
                return Err(Fault::local("incomplete_baseline_links"));
            }
            if data["handling"]["status"] == "confirmed" {
                let id = data["handling"]["transaction_id"]
                    .as_str()
                    .ok_or_else(|| Fault::local("invalid_baseline_links"))?;
                if self
                    .journal
                    .state
                    .snapshots
                    .get(&format!("finance:{id}"))
                    .is_none_or(|s| s["kind"] != "transaction")
                {
                    return Err(Fault::local("incomplete_baseline_links"));
                }
            }
        }
        Ok(())
    }
}
