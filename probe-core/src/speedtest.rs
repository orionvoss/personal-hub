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
const MAX_UPLOAD_PART_BYTES: usize = 4 * 1024 * 1024;

fn effective_hard_timeout() -> Duration {
    if loopback_test_enabled()
        && let Ok(raw) = std::env::var("PERSONAL_HUB_PROBE_SPEEDTEST_TIMEOUT_MS")
        && let Ok(ms) = raw.parse::<u64>()
        && (100..=60_000).contains(&ms)
    {
        return Duration::from_millis(ms);
    }
    HARD_TIMEOUT
}

fn remaining_time(deadline: Instant) -> Option<Duration> {
    let now = Instant::now();
    if now >= deadline {
        None
    } else {
        Some(deadline - now)
    }
}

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
    cancel: watch::Receiver<bool>,
) -> SpeedtestResult {
    let hard_timeout = effective_hard_timeout();
    let (down_url, up_url) = speedtest_urls(preset);
    run_manual_speedtest_with_urls(
        task_id,
        preset,
        cancel,
        down_url,
        up_url,
        hard_timeout,
        loopback_test_enabled(),
    )
    .await
}

async fn run_manual_speedtest_with_urls(
    task_id: String,
    preset: SpeedtestPreset,
    mut cancel: watch::Receiver<bool>,
    down_url: String,
    up_url: String,
    hard_timeout: Duration,
    no_proxy: bool,
) -> SpeedtestResult {
    let started = Instant::now();
    let deadline = started + hard_timeout;
    let mut cb = reqwest::Client::builder()
        .timeout(hard_timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("personal-hub-probe/0.1");
    if no_proxy {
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
    let mut cancelled = *cancel.borrow();
    let mut error_msg: Option<String> = None;

    // 1. Download phase (streaming chunk-by-chunk, strictly bounded by preset & total deadline).
    let down_cap = preset.down_bytes();
    let dl_start = Instant::now();
    let mut download_mbps = None;
    if !cancelled {
        let Some(dl_budget) = remaining_time(deadline) else {
            return SpeedtestResult {
                task_id,
                preset,
                status: "failed".to_owned(),
                download_mbps: None,
                upload_mbps: None,
                bytes_downloaded: 0,
                bytes_uploaded: 0,
                duration_ms: started.elapsed().as_millis() as u64,
                error: Some("speedtest timeout".to_owned()),
                provider: "cloudflare".to_owned(),
            };
        };
        let dl_res = tokio::select! {
            _ = cancel.changed() => {
                cancelled = true;
                None
            }
            r = tokio::time::timeout(dl_budget.min(Duration::from_secs(25)), client.get(&down_url).send()) => Some(r),
        };
        match dl_res {
            Some(Ok(Ok(mut resp))) if resp.status().is_success() => {
                while bytes_downloaded < down_cap {
                    let Some(rem) = remaining_time(deadline) else {
                        error_msg = Some("download timeout".to_owned());
                        break;
                    };
                    let chunk = tokio::select! {
                        _ = cancel.changed() => {
                            cancelled = true;
                            break;
                        }
                        c = tokio::time::timeout(rem.min(Duration::from_secs(20)), resp.chunk()) => c,
                    };
                    match chunk {
                        Ok(Ok(Some(data))) => {
                            let allow = down_cap.saturating_sub(bytes_downloaded);
                            bytes_downloaded =
                                bytes_downloaded.saturating_add((data.len() as u64).min(allow));
                            if (data.len() as u64) >= allow {
                                break;
                            }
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
                drop(resp);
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
                error_msg = Some("download timeout".to_owned());
            }
            None => {}
        }
    }

    // 2. Upload phase (exact remaining bytes for final chunk; strict total deadline).
    let mut upload_mbps = None;
    if !cancelled && error_msg.is_none() {
        let mut remaining = preset.up_bytes();
        let buf_len = (remaining as usize).min(MAX_UPLOAD_PART_BYTES);
        let template = vec![0x5au8; buf_len]; // max 4 MiB RAM peak
        let up_start = Instant::now();
        while remaining > 0 {
            if *cancel.borrow() {
                cancelled = true;
                break;
            }
            let Some(rem) = remaining_time(deadline) else {
                error_msg = Some("upload timeout".to_owned());
                break;
            };
            let part_len = remaining.min(template.len() as u64) as usize;
            let body = if part_len == template.len() {
                template.clone()
            } else {
                template[..part_len].to_vec()
            };
            let res = tokio::select! {
                _ = cancel.changed() => {
                    cancelled = true;
                    break;
                }
                r = tokio::time::timeout(
                    rem.min(Duration::from_secs(15)),
                    client.post(&up_url).body(body).send(),
                ) => r,
            };
            match res {
                Ok(Ok(resp)) if resp.status().is_success() => {
                    bytes_uploaded = bytes_uploaded.saturating_add(part_len as u64);
                    remaining = remaining.saturating_sub(part_len as u64);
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
    } else if error_msg.is_some() && bytes_uploaded < preset.up_bytes() {
        // Record partial measurement honestly as failed with error when transfer did not complete.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    };

    #[test]
    fn remaining_time_respects_deadline() {
        let past = Instant::now() - Duration::from_millis(5);
        assert!(remaining_time(past).is_none());
        let future = Instant::now() + Duration::from_secs(2);
        assert!(remaining_time(future).is_some());
    }

    #[tokio::test]
    async fn small_preset_uploads_exact_10_mib_and_caps_download() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let up_total = Arc::new(AtomicU64::new(0));
        let up_flag = Arc::clone(&up_total);

        let srv = std::thread::spawn(move || {
            let chunk = vec![0u8; 64 * 1024];
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut req_line = String::new();
                        if reader.read_line(&mut req_line).is_err() {
                            continue;
                        }
                        let mut content_len = 0usize;
                        loop {
                            let mut h = String::new();
                            if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = h.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                        if req_line.starts_with("GET /__down") {
                            let total = 26 * 1024 * 1024usize; // Intentionally larger than 25 MiB cap.
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                            );
                            if stream.write_all(hdr.as_bytes()).is_ok() {
                                let mut left = total;
                                while left > 0 {
                                    let n = left.min(chunk.len());
                                    if stream.write_all(&chunk[..n]).is_err() {
                                        break;
                                    }
                                    left -= n;
                                }
                            }
                        } else if req_line.starts_with("POST /__up") {
                            let mut left = content_len;
                            let mut buf = vec![0u8; 64 * 1024];
                            while left > 0 {
                                let to_read = left.min(buf.len());
                                match reader.read(&mut buf[..to_read]) {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => {
                                        up_flag.fetch_add(n as u64, Ordering::Relaxed);
                                        left -= n;
                                    }
                                }
                            }
                            let _ = stream.write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                            );
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let base = format!("http://{addr}");
        let res = run_manual_speedtest_with_urls(
            "t-exact".to_owned(),
            SpeedtestPreset::Small,
            watch::channel(false).1,
            format!(
                "{base}/__down?bytes={}",
                SpeedtestPreset::Small.down_bytes()
            ),
            format!("{base}/__up"),
            Duration::from_secs(15),
            true,
        )
        .await;
        stop.store(true, Ordering::Relaxed);
        let _ = srv.join();

        assert_eq!(res.status, "completed");
        assert_eq!(res.bytes_downloaded, SpeedtestPreset::Small.down_bytes());
        assert_eq!(res.bytes_uploaded, SpeedtestPreset::Small.up_bytes());
        assert_eq!(
            up_total.load(Ordering::Relaxed),
            SpeedtestPreset::Small.up_bytes()
        );
    }
}
