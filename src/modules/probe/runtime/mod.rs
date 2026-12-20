//! Probe background runtime: local VPS self-collection, staggered IP quality checks,
//! periodic rollups/retention, cached config/health, and event-driven task/IP notifications.

mod loops;
mod state;

pub(crate) use state::{ProbeState, empty_report_item, expire_stale_tasks};

use super::storage::{ensure_local_server, load_agent_config};
use probe_core::{PendingTask, TaskType, unix_now_secs};
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;
use tracing::info;

pub(crate) struct ProbeRuntime {
    shutdown_tx: watch::Sender<bool>,
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl ProbeRuntime {
    pub(crate) async fn start(state: Arc<ProbeState>) -> Result<Self, String> {
        let probe_db = state
            .db_opt()
            .ok_or_else(|| "probe database unavailable".to_owned())?;
        let now = unix_now_secs();
        let (cfg, pending_rows) = probe_db
            .call("initialize probe runtime state", move |conn| {
                ensure_local_server(conn)?;
                conn.execute(
                    "UPDATE probe_tasks SET state='failed', message='服务重启，任务已中止', updated_at=?1
                     WHERE state IN ('dispatched','running')
                        OR (state='pending' AND task_json LIKE '%\"type\":\"speedtest\"%')",
                    [now],
                )?;
                let _ = expire_stale_tasks(conn, now)?;
                let cfg = load_agent_config(conn)?;
                let mut stmt = conn.prepare(
                    "SELECT task_id, server_id, task_json, created_at FROM probe_tasks
                     WHERE state='pending' AND task_json NOT LIKE '%\"type\":\"speedtest\"%'
                     ORDER BY created_at ASC",
                )?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((cfg, rows))
            })
            .await?;

        state.set_cached_config(cfg);
        state.refresh_key_health().await;

        for (task_id, server_id, task_json, created_at) in pending_rows {
            if server_id != "local-hub"
                && let Ok(task) = serde_json::from_str::<TaskType>(&task_json)
            {
                state.enqueue_remote_task(
                    &server_id,
                    PendingTask {
                        task_id,
                        task,
                        created_at,
                    },
                );
            }
        }

        let shutdown_tx = state.subscribe_shutdown();
        let mut handles = vec![tokio::spawn(loops::maintenance_loop(
            Arc::clone(&state),
            shutdown_tx.clone(),
        ))];

        if !state.auto_disabled {
            handles.push(tokio::spawn(loops::local_collector_loop(
                Arc::clone(&state),
                shutdown_tx.clone(),
            )));
            handles.push(tokio::spawn(loops::ip_scheduler_loop(
                Arc::clone(&state),
                shutdown_tx,
            )));
        }

        let shutdown_sender = state.shutdown_tx_clone();
        info!("probe runtime started");
        Ok(Self {
            shutdown_tx: shutdown_sender,
            handles,
        })
    }

    pub(crate) async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        for handle in self.handles {
            let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
        }
        info!("probe runtime stopped");
    }
}
