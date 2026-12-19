//! Manual-only streaming bandwidth speedtest with strict timeout, cancellation, and zero-buffering.
//! Never triggered automatically.

use crate::{
    loopback_test_enabled, parse_loopback_http_url,
    protocol::{SpeedtestPreset, SpeedtestResult},
    sysinfo::round2,
};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const HARD_TIMEOUT: Duration = Duration::from_secs(45);
const UPLOAD_CHUNK_BYTES: usize = 64 * 1024;

fn speedtest_urls(preset: SpeedtestPreset) -> (String, String) {
    if loopback_test_enabled()
        && let Ok(base) = std::env::var("PERSONAL_HUB_PROBE_SPEEDTEST_BASE")
        && let Ok(u) = parse_loopback_http_url(&base)
    {
        let s = u.as_str().trim_end_matches('/');
        return (
            format!("{s}/__down?bytes={}", preset.down_bytes()),
            format!("{s}/__up"),
        );
    }
    (
        format!(
            "https://speed.cloudflare.com/__down?bytes={}",
            preset.down_bytes()
        ),
        "https://speed.cloudflare.com/__up".to_owned(),
    )
}

pub async fn run_manual_speedtest(
    task_id: String,
    preset: SpeedtestPreset,
    mut cancel: watch::Receiver<bool>,
) -> SpeedtestResult {
    let started = Instant::now();
    let (down_url, up_url) = speedtest_urls(preset);
    let mut cb = reqwest::Client::builder()
        .timeout(HARD_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("personal-hub-probe/0.1");
    if loopback_test_enabled() {
        cb = cb.no_proxy();
    }
    let client = match cb.build() {
        Ok(c) => c,
        Err(e) => {
            return SpeedtestResult {
                task_id,
                preset,
                status: "failed".to_owned(),
                download_mbps: None,
                upload_mbps: None,
                bytes_downloaded: 0,
                bytes_uploaded: 0,
                duration_ms: started.elapsed().as_millis() as u64,
                error: Some(format!("client init failed: {e}")),
                provider: "cloudflare".to_owned(),
            };
        }
    };

    let mut bytes_downloaded = 0u64;
    let mut bytes_uploaded = 0u64;
    let mut cancelled = false;
    let mut error_msg: Option<String> = None;

    // 1. Download phase (streaming chunk-by-chunk, zero full-payload RAM buffering).
    let dl_start = Instant::now();
    let dl_res = tokio::select! {
        _ = cancel.changed() => {
            cancelled = true;
            None
        }
        r = tokio::time::timeout(Duration::from_secs(25), client.get(&down_url).send()) => Some(r),
    };
    let mut download_mbps = None;
    if !cancelled {
        match dl_res {
            Some(Ok(Ok(mut resp))) if resp.status().is_success() => {
                loop {
                    let chunk = tokio::select! {
                        _ = cancel.changed() => {
                            cancelled = true;
                            break;
                        }
                        c = tokio::time::timeout(Duration::from_secs(20), resp.chunk()) => c,
                    };
                    match chunk {
                        Ok(Ok(Some(data))) => {
                            bytes_downloaded = bytes_downloaded.saturating_add(data.len() as u64);
                        }
                        Ok(Ok(None)) => break,
                        Ok(Err(e)) => {
                            error_msg = Some(format!("download stream error: {e}"));
                            break;
                        }
                        Err(_) => {
                            error_msg = Some("download timeout".to_owned());
                            break;
                        }
                    }
                }
                let secs = dl_start.elapsed().as_secs_f64();
                if bytes_downloaded > 0 && secs > 0.001 {
                    download_mbps = Some(round2(
                        (bytes_downloaded as f64 * 8.0) / (secs * 1_000_000.0),
                    ));
                }
            }
            Some(Ok(Ok(resp))) => {
                error_msg = Some(format!("download HTTP {}", resp.status().as_u16()));
            }
            Some(Ok(Err(e))) => {
                error_msg = Some(format!("download failed: {e}"));
            }
            Some(Err(_)) => {
                error_msg = Some("download connect timeout".to_owned());
            }
            None => {}
        }
    }

    // 2. Upload phase (bounded chunks; never allocates full 20 MiB buffer in memory).
    let mut upload_mbps = None;
    if !cancelled && error_msg.is_none() {
        let up_target = preset.up_bytes();
        // Use a modest single-buffer POST bounded by preset (10 MiB small / 20 MiB medium)
        // or chunked 64 KiB chunks when streaming isn't enabled in reqwest features.
        let send_bytes = up_target.min(10 * 1024 * 1024) as usize;
        let payload = vec![0x5au8; send_bytes.min(UPLOAD_CHUNK_BYTES * 64)]; // max 4 MiB RAM peak
        let rounds = ((up_target as usize) + payload.len() - 1) / payload.len();
        let up_start = Instant::now();
        for _ in 0..rounds {
            if *cancel.borrow() || up_start.elapsed() >= Duration::from_secs(20) {
                if *cancel.borrow() {
                    cancelled = true;
                }
                break;
            }
            let sent_len = payload.len() as u64;
            let res = tokio::select! {
                _ = cancel.changed() => {
                    cancelled = true;
                    break;
                }
                r = tokio::time::timeout(
                    Duration::from_secs(15),
                    client.post(&up_url).body(payload.clone()).send(),
                ) => r,
            };
            match res {
                Ok(Ok(resp)) if resp.status().is_success() => {
                    bytes_uploaded = bytes_uploaded.saturating_add(sent_len);
                }
                Ok(Ok(resp)) => {
                    error_msg = Some(format!("upload HTTP {}", resp.status().as_u16()));
                    break;
                }
                Ok(Err(e)) => {
                    error_msg = Some(format!("upload failed: {e}"));
                    break;
                }
                Err(_) => {
                    error_msg = Some("upload timeout".to_owned());
                    break;
                }
            }
        }
        let secs = up_start.elapsed().as_secs_f64();
        if bytes_uploaded > 0 && secs > 0.001 {
            upload_mbps = Some(round2((bytes_uploaded as f64 * 8.0) / (secs * 1_000_000.0)));
        }
    }

    let status = if cancelled {
        "cancelled"
    } else if error_msg.is_some() && download_mbps.is_none() && upload_mbps.is_none() {
        "failed"
    } else {
        "completed"
    };

    SpeedtestResult {
        task_id,
        preset,
        status: status.to_owned(),
        download_mbps,
        upload_mbps,
        bytes_downloaded,
        bytes_uploaded,
        duration_ms: started.elapsed().as_millis() as u64,
        error: error_msg,
        provider: "cloudflare".to_owned(),
    }
}
