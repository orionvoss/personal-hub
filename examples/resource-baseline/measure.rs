use crate::{
    Result,
    fixture::Fixture,
    http::{Api, Response},
    options::Options,
    workload,
};
use serde_json::{Value, json};
use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, time::Instant};

struct Sample {
    milliseconds: f64,
    max_bytes: usize,
    total_bytes: usize,
    requests: usize,
}
impl Sample {
    fn read(start: Instant, response: &Response) -> Self {
        Self {
            milliseconds: start.elapsed().as_secs_f64() * 1000.0,
            max_bytes: response.bytes.len(),
            total_bytes: response.bytes.len(),
            requests: 1,
        }
    }
}

fn summary(mut samples: Vec<Sample>) -> Value {
    samples.sort_by(|a, b| a.milliseconds.total_cmp(&b.milliseconds));
    let n = samples.len();
    let median = if n.is_multiple_of(2) {
        (samples[n / 2 - 1].milliseconds + samples[n / 2].milliseconds) / 2.0
    } else {
        samples[n / 2].milliseconds
    };
    json!({"samples":n,"median_ms":median,"p95_ms":samples[(n*95).div_ceil(100)-1].milliseconds,
        "max_response_bytes":samples.iter().map(|s|s.max_bytes).max().unwrap_or(0),
        "total_response_bytes":samples.iter().map(|s|s.total_bytes).sum::<usize>(),
        "requests":samples.iter().map(|s|s.requests).sum::<usize>()})
}

async fn read(api: &Api, path: &str) -> Result<Sample> {
    let start = Instant::now();
    let response = api.get(path).await?;
    Ok(Sample::read(start, &response))
}

async fn full_sync(api: &Api, fixture: &Fixture, run: usize, objects: usize) -> Result<Sample> {
    let start = Instant::now();
    let mut sample = Sample {
        milliseconds: 0.0,
        max_bytes: 0,
        total_bytes: 0,
        requests: 0,
    };
    let mut cursor = 0i64;
    let mut pages = 0;
    loop {
        let response = api
            .get(&format!("/sync/changes?after={cursor}&limit=200"))
            .await?;
        sample.max_bytes = sample.max_bytes.max(response.bytes.len());
        sample.total_bytes += response.bytes.len();
        sample.requests += 1;
        let changes = response.body["changes"]
            .as_array()
            .ok_or("sync_shape_invalid")?;
        for change in changes {
            cursor += 1;
            if change["sequence"] != cursor {
                return Err("sync_sequence_mismatch");
            }
        }
        let more = response.body["has_more"]
            .as_bool()
            .ok_or("sync_shape_invalid")?;
        if response.body["next_cursor"] != cursor
            || response.body["high_watermark"] != objects as u64
            || (more && changes.is_empty())
        {
            return Err("sync_cursor_mismatch");
        }
        // The measured full-sync path includes a private, durable page before ACK.
        let path = fixture.path().join(format!("sync-{run}-{pages}.json"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|_| "checkpoint_create_failed")?;
        file.write_all(&response.bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| "checkpoint_save_failed")?;
        std::fs::File::open(fixture.path())
            .and_then(|directory| directory.sync_all())
            .map_err(|_| "checkpoint_directory_sync_failed")?;
        let ack = api.post("/sync/ack", &json!({"cursor":cursor})).await?;
        if ack.body["acknowledged_cursor"] != cursor {
            return Err("sync_ack_mismatch");
        }
        sample.max_bytes = sample.max_bytes.max(ack.bytes.len());
        sample.total_bytes += ack.bytes.len();
        sample.requests += 1;
        pages += 1;
        if !more {
            break;
        }
        if pages > objects {
            return Err("sync_page_limit");
        }
    }
    if cursor != objects as i64 {
        return Err("incomplete_sync");
    }
    sample.milliseconds = start.elapsed().as_secs_f64() * 1000.0;
    Ok(sample)
}

pub async fn run(options: &Options, fixture: &Fixture, client: &reqwest::Client) -> Result<Value> {
    let (binary_bytes, binary_sha256) = fixture.binary_identity()?;
    let startup_resources = fixture.resources()?;
    let api = Api::login(client, &fixture.origin, &fixture.key).await?;
    let seed_ms = workload::seed(&api, options.objects).await?;
    let after_seed = fixture.resources()?;
    let notes = options.objects / 2;
    let todos = options.objects.div_ceil(2);
    let todo = format!("/todos/todo-{:06}", todos - 1);
    let reference = format!("/references?kind=material&id=note-{:06}", notes - 1);
    let deep = workload::deep_path(notes);
    let mut metrics = serde_json::Map::new();
    for (name, path) in [
        ("sequential_read", todo.as_str()),
        ("exact_reference", reference.as_str()),
        ("deep_page", deep.as_str()),
    ] {
        // Validate the real response once, outside the measured request loop.
        let warmup = api.get(path).await?;
        workload::check(name, &warmup.body, options.objects)?;
        drop(warmup);
        let mut samples = Vec::new();
        for _ in 0..options.samples {
            samples.push(read(&api, path).await?);
        }
        metrics.insert(name.into(), summary(samples));
    }
    let mut concurrent = Vec::new();
    for _ in 0..options.samples {
        let (a, b, c, d) = tokio::try_join!(
            read(&api, &todo),
            read(&api, &todo),
            read(&api, &todo),
            read(&api, &todo)
        )?;
        concurrent.extend([a, b, c, d]);
    }
    metrics.insert("four_concurrent_reads".into(), summary(concurrent));
    let after_reads = fixture.resources()?;
    let mut sync = Vec::new();
    // Fresh formal clients keep ACK monotonic. Three complete traversals suffice
    // for a small repeatable sample without multiplying setup or storage load.
    for run in 0..options.samples.min(3) {
        let replica = Api::login(client, &fixture.origin, &fixture.key).await?;
        sync.push(full_sync(&replica, fixture, run, options.objects).await?);
    }
    metrics.insert("full_sync_with_durable_pages_and_ack".into(), summary(sync));
    let max_response = metrics
        .values()
        .filter_map(|v| v["max_response_bytes"].as_u64())
        .max()
        .unwrap_or(0);
    Ok(
        json!({"format":1,"binary":options.binary,"binary_bytes":binary_bytes,"binary_sha256":binary_sha256,
        "cpu":options.cpu,"sync_protocol":api.protocol,"objects":{"total":options.objects,"todos":todos,"notes":notes,
            "normal_note_bytes":workload::NORMAL_NOTE_BYTES,"large_note_bytes":workload::LARGE_NOTE_BYTES,
            "large_note_every":workload::LARGE_NOTE_EVERY},
        "startup_ms":fixture.startup_ms,"seed_ms":seed_ms,"max_response_bytes":max_response,
        "measurements":metrics,"resources":{"after_startup":startup_resources,"after_seed":after_seed,
            "after_reads":after_reads,"after_sync":fixture.resources()?},
        "method":{"clock":"client elapsed, response body read and JSON parsed","percentiles":"median and nearest-rank p95",
            "startup":"spawn to first successful health response; initialized empty database",
            "full_sync":"includes private page file and directory fsync then ACK; fresh login excluded",
            "resources":"/proc server PID only; KiB; Threads are point samples, VmHWM is kernel high-water mark",
            "isolation":"fresh private temporary database, loopback HTTP, child-only CPU affinity; no real accounts or external network",
            "scope":"single sample workload, not a capacity or production latency guarantee"}}),
    )
}
