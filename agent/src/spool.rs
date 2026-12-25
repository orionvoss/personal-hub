//! Bounded offline spool for unsent agent report items.
//! Writes to disk ONLY on report failure or shutdown with unsent items (zero steady-state disk churn).

use probe_core::ReportItem;
use rustix::fs::OFlags;
use serde::{Serializer, ser::SerializeSeq};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const MAX_ITEMS: usize = 256;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LOAD_BYTES: u64 = (MAX_BYTES as u64) + 64 * 1024;

#[derive(Default)]
struct ByteCounter(usize);

impl Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encoded_item_len(item: &ReportItem) -> usize {
    let mut counter = ByteCounter::default();
    let _ = serde_json::to_writer(&mut counter, item);
    counter.0
}

struct SpooledEntry {
    item: ReportItem,
    encoded_len: usize,
}

impl SpooledEntry {
    fn new(item: ReportItem) -> Self {
        let encoded_len = encoded_item_len(&item);
        Self { item, encoded_len }
    }
}

pub struct ReportSpool {
    path: PathBuf,
    items: VecDeque<SpooledEntry>,
    total_item_bytes: usize,
    dirty: bool,
}

impl ReportSpool {
    pub fn load(path: PathBuf) -> Self {
        let (items, total_item_bytes) = Self::read_entries(&path);
        Self {
            path,
            items,
            total_item_bytes,
            dirty: false,
        }
    }

    fn read_entries(path: &Path) -> (VecDeque<SpooledEntry>, usize) {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
            .open(path)
        else {
            return (VecDeque::new(), 0);
        };
        let Ok(meta) = file.metadata() else {
            return (VecDeque::new(), 0);
        };
        if !meta.is_file() || meta.len() > MAX_LOAD_BYTES {
            return (VecDeque::new(), 0);
        }
        let mut raw = Vec::with_capacity(meta.len() as usize);
        if file.take(MAX_LOAD_BYTES + 1).read_to_end(&mut raw).is_err()
            || raw.len() as u64 > MAX_LOAD_BYTES
        {
            return (VecDeque::new(), 0);
        }
        let Ok(mut parsed) = serde_json::from_slice::<Vec<ReportItem>>(&raw) else {
            return (VecDeque::new(), 0);
        };
        parsed.sort_by_key(|i| i.ts);
        let mut entries = VecDeque::with_capacity(parsed.len());
        let mut total = 0usize;
        for item in parsed {
            let entry = SpooledEntry::new(item);
            total = total.saturating_add(entry.encoded_len);
            entries.push_back(entry);
        }
        (entries, total)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    fn estimated_array_bytes(&self) -> usize {
        // '[' + ']' + commas between items
        2usize
            .saturating_add(self.total_item_bytes)
            .saturating_add(self.items.len().saturating_sub(1))
    }

    fn enforce_limits(&mut self) {
        while self.items.len() > MAX_ITEMS
            || (self.items.len() > 1 && self.estimated_array_bytes() > MAX_BYTES)
        {
            self.drop_lowest_priority();
        }
        if self.items.len() == 1 && self.estimated_array_bytes() > MAX_BYTES {
            self.drop_lowest_priority();
        }
    }

    pub fn push(&mut self, item: ReportItem) {
        let entry = SpooledEntry::new(item);
        self.total_item_bytes = self.total_item_bytes.saturating_add(entry.encoded_len);
        self.items.push_back(entry);
        self.enforce_limits();
        self.dirty = true;
    }

    pub fn push_front_batch(&mut self, batch: Vec<ReportItem>) {
        for item in batch.into_iter().rev() {
            let entry = SpooledEntry::new(item);
            self.total_item_bytes = self.total_item_bytes.saturating_add(entry.encoded_len);
            self.items.push_front(entry);
        }
        self.enforce_limits();
        self.dirty = true;
    }

    // Reuse the same private, bounded, atomic file format without replaying rejects.
    pub fn quarantine(&self, item: &ReportItem, status: u16) {
        let mut dead = Self::load(self.path.with_extension("dead.json"));
        dead.push(item.clone());
        let result = dead.persist_if_dirty();
        tracing::warn!(status,report_id=%item.report_id,error=?result.err(),"isolated rejected report");
    }
    pub fn take_batch(&mut self, limit: usize, mut budget: usize) -> Vec<ReportItem> {
        let mut n = 0;
        for entry in self.items.iter().take(limit) {
            let size = entry.encoded_len + usize::from(n > 0);
            if size > budget {
                break;
            }
            budget -= size;
            n += 1;
        }
        if n == 0
            && let Some(entry) = self.items.pop_front()
        {
            self.total_item_bytes -= entry.encoded_len;
            self.dirty = true;
            self.quarantine(&entry.item, 413);
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            if let Some(entry) = self.items.pop_front() {
                self.total_item_bytes = self.total_item_bytes.saturating_sub(entry.encoded_len);
                out.push(entry.item);
            }
        }
        if n > 0 {
            self.dirty = true;
        }
        out
    }

    fn drop_lowest_priority(&mut self) {
        // Prefer keeping items containing task updates, static info, or net quality/service results.
        let idx = self
            .items
            .iter()
            .position(|entry| {
                let i = &entry.item;
                i.task_update.is_none()
                    && i.speedtest_result.is_none()
                    && i.static_info.is_none()
                    && i.net_quality_round.is_none()
                    && i.service_checks.is_none()
            })
            .unwrap_or(0);
        if let Some(removed) = self.items.remove(idx) {
            self.total_item_bytes = self.total_item_bytes.saturating_sub(removed.encoded_len);
        }
    }

    fn serialize_once(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::with_capacity(self.estimated_array_bytes());
        let mut serializer = serde_json::Serializer::new(&mut bytes);
        let mut seq = serializer
            .serialize_seq(Some(self.items.len()))
            .map_err(|e| format!("cannot encode spool: {e}"))?;
        for entry in &self.items {
            seq.serialize_element(&entry.item)
                .map_err(|e| format!("cannot encode spool: {e}"))?;
        }
        seq.end().map_err(|e| format!("cannot encode spool: {e}"))?;
        Ok(bytes)
    }

    pub fn persist_if_dirty(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        self.enforce_limits();
        if self.items.is_empty() {
            match fs::symlink_metadata(&self.path) {
                Ok(meta) if meta.file_type().is_file() => {
                    let _ = fs::remove_file(&self.path);
                }
                Ok(_) => return Err("spool target is not a regular file".to_owned()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(format!("cannot inspect spool target: {err}")),
            }
            self.dirty = false;
            return Ok(());
        }
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if !meta.file_type().is_file() => {
                return Err("spool target is not a regular file".to_owned());
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("cannot inspect spool target: {err}")),
        }
        let bytes = self.serialize_once()?;
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| format!("cannot create spool dir: {e}"))?;
        let suffix =
            probe_core::random_hex(6).map_err(|e| format!("cannot create spool tmp name: {e}"))?;
        let tmp = parent.join(format!(".spool.tmp.{suffix}"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
            .open(&tmp)
            .map_err(|e| format!("cannot open spool tmp: {e}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("cannot write spool tmp: {e}")
            })?;
        drop(file);
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot set spool tmp permissions: {e}")
        })?;
        fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("cannot publish spool: {e}")
        })?;
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe_core::{TaskState, TaskUpdate};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let suffix = probe_core::random_hex(4).unwrap();
            let path = std::env::temp_dir()
                .join(format!("phub-spool-test-{}-{suffix}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_item(id: &str, ts: i64, with_task: bool, pad: usize) -> ReportItem {
        ReportItem {
            report_id: format!("{id}-{}", "x".repeat(pad)),
            ts,
            boot_id: "boot-1".to_owned(),
            static_info: None,
            metrics: None,
            traffic_sample: None,
            disk_sample: None,
            net_quality_round: None,
            public_ips: None,
            service_checks: None,
            speedtest_result: None,
            task_update: with_task.then(|| TaskUpdate {
                task_id: "t-1".to_owned(),
                state: TaskState::Completed,
                message: None,
            }),
        }
    }

    #[test]
    fn enforces_max_bytes_with_exact_accounting_and_preserves_high_priority_items() {
        let dir = TempDir::new();
        let path = dir.path().join("spool.json");
        let mut spool = ReportSpool::load(path.clone());

        spool.push(make_item("important", 1, true, 16));
        for i in 0..8 {
            spool.push(make_item(&format!("m{i}"), 2 + i, false, 300_000));
        }

        let estimated = spool.estimated_array_bytes();
        let raw = spool.serialize_once().unwrap();
        assert_eq!(estimated, raw.len());
        assert!(raw.len() <= MAX_BYTES);
        assert!(spool.items.iter().any(|e| e.item.task_update.is_some()));

        spool.persist_if_dirty().unwrap();
        let reloaded = ReportSpool::load(path);
        assert_eq!(reloaded.len(), spool.len());
        assert_eq!(reloaded.estimated_array_bytes(), raw.len());
    }

    #[test]
    fn rejects_symlink_target_on_load_and_persist() {
        let dir = TempDir::new();
        let real = dir.path().join("real.json");
        let link = dir.path().join("spool.json");
        fs::write(&real, b"[]").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let mut spool = ReportSpool::load(link);
        spool.push(make_item("a", 1, false, 8));
        assert!(spool.persist_if_dirty().is_err());
    }
}
