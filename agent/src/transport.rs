//! HTTP transport for uploading agent report batches and long-polling tasks.

use crate::{config::AgentFileConfig, spool::ReportSpool};
use probe_core::{
    AGENT_VERSION, AgentConfig, MAX_REPORT_BATCH_ITEMS, MAX_REPORT_BODY_BYTES, PendingTask,
    ReportAck, ReportItem, TasksPollResponse, read_bounded_body,
};
use serde::Serialize;
use std::time::{Duration, Instant};

const REPORT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Serialize)]
struct ReportBatchRef<'a> {
    server_id: &'a str,
    agent_version: &'a str,
    items: &'a [ReportItem],
}

pub(super) fn build_http_client() -> Result<reqwest::Client, String> {
    let mut cb = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("personal-hub-agent/{AGENT_VERSION}"));
    if crate::config::allow_insecure_loopback() {
        cb = cb.no_proxy();
    }
    cb.build()
        .map_err(|e| format!("cannot initialize HTTP client: {e}"))
}

fn make_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

pub(super) enum FlushOutcome {
    Ok,
    Unauthorized,
    Transient(String),
}

fn validate_report_ack(ack: &ReportAck, expected_items: usize) -> Result<(), String> {
    let total = ack
        .accepted
        .checked_add(ack.deduplicated)
        .ok_or_else(|| "report ack counter overflow".to_owned())?;
    if total != expected_items {
        return Err(format!(
            "report ack count mismatch: expected {expected_items}, got accepted={} deduplicated={}",
            ack.accepted, ack.deduplicated
        ));
    }
    if ack.config_version < 1 || ack.server_time <= 0 {
        return Err(format!(
            "report ack invalid metadata: config_version={} server_time={}",
            ack.config_version, ack.server_time
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn flush_spool(
    client: &reqwest::Client,
    cfg: &AgentFileConfig,
    spool: &mut ReportSpool,
    runtime_cfg: &mut AgentConfig,
    on_config_changed: &mut impl FnMut(&AgentConfig, Instant),
    out_pending: &mut Vec<PendingTask>,
    out_cancelled: &mut Vec<String>,
    out_server_time: &mut i64,
) -> FlushOutcome {
    let envelope = serde_json::to_vec(&ReportBatchRef {
        server_id: &cfg.server_id,
        agent_version: AGENT_VERSION,
        items: &[],
    })
    .expect("serializable report header")
    .len();
    let mut limit = MAX_REPORT_BATCH_ITEMS;
    while !spool.is_empty() {
        let url = format!(
            "{}?config_version={}",
            make_url(&cfg.server_url, "/probe/agent/report"),
            runtime_cfg.config_version
        );
        let items = spool.take_batch(limit, MAX_REPORT_BODY_BYTES.saturating_sub(envelope));
        if items.is_empty() {
            continue;
        }
        let expected_items = items.len();
        let batch = ReportBatchRef {
            server_id: &cfg.server_id,
            agent_version: AGENT_VERSION,
            items: &items,
        };
        let resp = match client
            .post(&url)
            .timeout(REPORT_TIMEOUT)
            .bearer_auth(&cfg.device_token)
            .json(&batch)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(e.to_string());
            }
        };
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            spool.push_front_batch(items);
            return FlushOutcome::Unauthorized;
        }
        if matches!(status.as_u16(), 400 | 413) {
            if items.len() == 1 {
                spool.quarantine(&items[0], status.as_u16());
            } else {
                limit = items.len() / 2;
                spool.push_front_batch(items);
            }
            continue;
        }
        if !status.is_success() {
            spool.push_front_batch(items);
            return FlushOutcome::Transient(format!("HTTP {}", status.as_u16()));
        }
        let (body, truncated) = match read_bounded_body(resp, MAX_REPORT_BODY_BYTES).await {
            Ok(v) => v,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(format!("invalid report ack body: {e}"));
            }
        };
        if truncated {
            spool.push_front_batch(items);
            return FlushOutcome::Transient("report ack body exceeded limit".to_owned());
        }
        let ack = match serde_json::from_slice::<ReportAck>(&body) {
            Ok(a) => a,
            Err(e) => {
                spool.push_front_batch(items);
                return FlushOutcome::Transient(format!("invalid report ack json: {e}"));
            }
        };
        if let Err(err) = validate_report_ack(&ack, expected_items) {
            spool.push_front_batch(items);
            return FlushOutcome::Transient(err);
        }
        *out_server_time = ack.server_time;
        if let Some(new_cfg) = ack.config {
            let changed = new_cfg.config_version != runtime_cfg.config_version;
            *runtime_cfg = new_cfg;
            if changed {
                on_config_changed(runtime_cfg, Instant::now());
            }
        }
        out_pending.extend(ack.pending_tasks);
        out_cancelled.extend(ack.cancelled_task_ids);
    }
    FlushOutcome::Ok
}

pub(super) enum PollOutcome {
    Ok(Box<TasksPollResponse>),
    Unauthorized,
    Transient(String),
}

pub(super) async fn poll_tasks(
    client: &reqwest::Client,
    cfg: &AgentFileConfig,
    config_version: i64,
    heartbeat: bool,
    wait_secs: u64,
) -> PollOutcome {
    let mut url = format!(
        "{}?config_version={config_version}",
        make_url(&cfg.server_url, "/probe/agent/tasks")
    );
    if heartbeat {
        url.push_str("&heartbeat=1");
    }
    if wait_secs > 0 {
        url.push_str(&format!("&wait={wait_secs}"));
    }
    let req_timeout = Duration::from_secs(wait_secs.saturating_add(15));
    let resp = match client
        .get(&url)
        .timeout(req_timeout)
        .bearer_auth(&cfg.device_token)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return PollOutcome::Transient(e.to_string()),
    };
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return PollOutcome::Unauthorized;
    }
    if !status.is_success() {
        return PollOutcome::Transient(format!("HTTP {}", status.as_u16()));
    }
    let (body, truncated) = match read_bounded_body(resp, MAX_REPORT_BODY_BYTES).await {
        Ok(v) => v,
        Err(e) => return PollOutcome::Transient(format!("invalid poll body: {e}")),
    };
    if truncated {
        return PollOutcome::Transient("poll payload exceeded limit".to_owned());
    }
    match serde_json::from_slice::<TasksPollResponse>(&body) {
        Ok(data) if data.config_version >= 1 && data.server_time > 0 => {
            PollOutcome::Ok(Box::new(data))
        }
        Ok(_) => PollOutcome::Transient("invalid poll metadata".to_owned()),
        Err(e) => PollOutcome::Transient(format!("invalid poll payload: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_report_ack_rejects_empty_zero_mismatch_and_bad_metadata() {
        assert!(serde_json::from_slice::<ReportAck>(b"{}").is_err());

        let base = ReportAck {
            accepted: 0,
            deduplicated: 0,
            config_version: 1,
            server_time: 1_766_102_400,
            config: None,
            pending_tasks: Vec::new(),
            cancelled_task_ids: Vec::new(),
        };
        assert!(validate_report_ack(&base, 2).is_err());

        let partial = ReportAck {
            accepted: 1,
            deduplicated: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&partial, 2).is_err());

        let overflow = ReportAck {
            accepted: 2,
            deduplicated: 1,
            ..base.clone()
        };
        assert!(validate_report_ack(&overflow, 2).is_err());

        let bad_ver = ReportAck {
            accepted: 2,
            config_version: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&bad_ver, 2).is_err());

        let bad_ts = ReportAck {
            accepted: 2,
            server_time: 0,
            ..base.clone()
        };
        assert!(validate_report_ack(&bad_ts, 2).is_err());

        let valid_dedup = ReportAck {
            accepted: 1,
            deduplicated: 1,
            ..base
        };
        assert!(validate_report_ack(&valid_dedup, 2).is_ok());
    }
}

#[tokio::test]
async fn rejected_batches_split_and_valid_tail_drains() {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = AgentFileConfig {
        server_url: format!("http://{}", listener.local_addr().unwrap()),
        server_id: "a".into(),
        device_token: "test".into(),
        spool_path: None,
    };
    let peer = std::thread::spawn(move || {
        for (status, count) in [(401, 3), (413, 3), (400, 1), (413, 1), (200, 1), (200, 1)] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut size = 0;
            for line in reader.by_ref().lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                    size = v.parse().unwrap();
                }
            }
            assert!(size <= MAX_REPORT_BODY_BYTES);
            let mut bytes = vec![0; size];
            reader.read_exact(&mut bytes).unwrap();
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(v["items"].as_array().unwrap().len(), count);
            let body = r#"{"accepted":1,"deduplicated":0,"config_version":1,"server_time":1,"pending_tasks":[],"cancelled_task_ids":[]}"#;
            write!(stream,"HTTP/1.1 {status} response\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let path = std::env::temp_dir().join(format!("report-{}.json", std::process::id()));
    let mut spool = ReportSpool::load(path.clone());
    for _ in 0..4 {
        spool.push(crate::runner::empty_item(&"a".repeat(150000), 1));
    }
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for first in [true, false] {
        let result = flush_spool(
            &client,
            &cfg,
            &mut spool,
            &mut AgentConfig::default(),
            &mut |_, _| {},
            &mut vec![],
            &mut vec![],
            &mut 0,
        )
        .await;
        if first {
            assert!(matches!(result, FlushOutcome::Unauthorized));
            assert_eq!(spool.len(), 4);
        } else {
            assert!(matches!(result, FlushOutcome::Ok));
            assert!(spool.is_empty());
        }
    }
    assert_eq!(ReportSpool::load(path.with_extension("dead.json")).len(), 2);
    std::fs::remove_file(path.with_extension("dead.json")).unwrap();
    peer.join().unwrap();
}
