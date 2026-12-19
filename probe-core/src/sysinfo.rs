//! Linux native system collectors using /proc, /sys, /etc/os-release and statvfs.

use crate::protocol::{
    DiskMount, DiskSample, MAX_DISK_MOUNTS, MAX_NIC_ENTRIES, NicCounter, ResourceMetrics,
    StaticInfo, TrafficSample,
};
use std::{collections::BTreeSet, fs, path::Path, time::Duration};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuSnapshot {
    pub total: u64,
    pub idle: u64,
    pub steal: u64,
}

pub struct CpuSampler {
    prev: Option<CpuSnapshot>,
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuSampler {
    pub fn new() -> Self {
        Self {
            prev: read_cpu_stat(),
        }
    }

    /// Compute CPU utilization and steal percentage since previous sample.
    /// On the very first call with no previous reading, waits 200ms once (never busy-polls).
    pub async fn sample(&mut self) -> (f64, f64) {
        let first = match self.prev {
            Some(s) => s,
            None => {
                let s = read_cpu_stat().unwrap_or_default();
                tokio::time::sleep(Duration::from_millis(200)).await;
                s
            }
        };
        let second = read_cpu_stat().unwrap_or(first);
        self.prev = Some(second);
        compute_cpu_delta(first, second)
    }
}

pub fn read_cpu_stat() -> Option<CpuSnapshot> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_stat(&text)
}

pub fn parse_cpu_stat(content: &str) -> Option<CpuSnapshot> {
    let line = content.lines().find(|l| l.starts_with("cpu "))?;
    let mut parts = line.split_whitespace().skip(1);
    let user: u64 = parts.next()?.parse().ok()?;
    let nice: u64 = parts.next()?.parse().ok()?;
    let system: u64 = parts.next()?.parse().ok()?;
    let idle: u64 = parts.next()?.parse().ok()?;
    let iowait: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let irq: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let softirq: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let steal: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let total = user
        .saturating_add(nice)
        .saturating_add(system)
        .saturating_add(idle)
        .saturating_add(iowait)
        .saturating_add(irq)
        .saturating_add(softirq)
        .saturating_add(steal);
    Some(CpuSnapshot {
        total,
        idle: idle.saturating_add(iowait),
        steal,
    })
}

pub fn compute_cpu_delta(prev: CpuSnapshot, curr: CpuSnapshot) -> (f64, f64) {
    let total_delta = curr.total.saturating_sub(prev.total);
    if total_delta == 0 {
        return (0.0, 0.0);
    }
    let idle_delta = curr.idle.saturating_sub(prev.idle);
    let steal_delta = curr.steal.saturating_sub(prev.steal);
    let busy = total_delta.saturating_sub(idle_delta);
    let cpu_pct = round2((busy as f64 / total_delta as f64) * 100.0).clamp(0.0, 100.0);
    let steal_pct = round2((steal_delta as f64 / total_delta as f64) * 100.0).clamp(0.0, 100.0);
    (cpu_pct, steal_pct)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryInfo {
    pub mem_total_bytes: u64,
    pub mem_avail_bytes: u64,
    pub mem_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_free_bytes: u64,
    pub swap_used_bytes: u64,
}

pub fn collect_memory() -> MemoryInfo {
    fs::read_to_string("/proc/meminfo")
        .map(|s| parse_meminfo(&s))
        .unwrap_or_default()
}

/// Properly accounts for Linux reclaimable page cache via `MemAvailable`,
/// falling back to `MemFree + Buffers + Cached + SReclaimable - Shmem`.
pub fn parse_meminfo(content: &str) -> MemoryInfo {
    let mut total_kb = 0u64;
    let mut free_kb = 0u64;
    let mut avail_kb: Option<u64> = None;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;
    let mut sreclaimable_kb = 0u64;
    let mut shmem_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in content.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        match key.trim() {
            "MemTotal" => total_kb = value,
            "MemFree" => free_kb = value,
            "MemAvailable" => avail_kb = Some(value),
            "Buffers" => buffers_kb = value,
            "Cached" => cached_kb = value,
            "SReclaimable" => sreclaimable_kb = value,
            "Shmem" => shmem_kb = value,
            "SwapTotal" => swap_total_kb = value,
            "SwapFree" => swap_free_kb = value,
            _ => {}
        }
    }

    let computed_avail_kb = avail_kb.unwrap_or_else(|| {
        free_kb
            .saturating_add(buffers_kb)
            .saturating_add(cached_kb)
            .saturating_add(sreclaimable_kb)
            .saturating_sub(shmem_kb)
    });
    let clamped_avail_kb = computed_avail_kb.min(total_kb);
    let mem_total_bytes = total_kb.saturating_mul(1024);
    let mem_avail_bytes = clamped_avail_kb.saturating_mul(1024);
    let mem_used_bytes = mem_total_bytes.saturating_sub(mem_avail_bytes);
    let swap_total_bytes = swap_total_kb.saturating_mul(1024);
    let swap_free_bytes = swap_free_kb.min(swap_total_kb).saturating_mul(1024);
    let swap_used_bytes = swap_total_bytes.saturating_sub(swap_free_bytes);

    MemoryInfo {
        mem_total_bytes,
        mem_avail_bytes,
        mem_used_bytes,
        swap_total_bytes,
        swap_free_bytes,
        swap_used_bytes,
    }
}

pub fn collect_load_and_uptime() -> (f64, f64, f64, u64) {
    let (l1, l5, l15) = fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| parse_loadavg(&s))
        .unwrap_or((0.0, 0.0, 0.0));
    let uptime = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| parse_uptime(&s))
        .unwrap_or(0);
    (l1, l5, l15, uptime)
}

pub fn parse_loadavg(content: &str) -> Option<(f64, f64, f64)> {
    let mut parts = content.split_whitespace();
    let l1: f64 = parts.next()?.parse().ok()?;
    let l5: f64 = parts.next()?.parse().ok()?;
    let l15: f64 = parts.next()?.parse().ok()?;
    Some((round2(l1), round2(l5), round2(l15)))
}

pub fn parse_uptime(content: &str) -> Option<u64> {
    let first = content.split_whitespace().next()?;
    let secs: f64 = first.parse().ok()?;
    if secs.is_finite() && secs >= 0.0 {
        Some(secs.floor() as u64)
    } else {
        None
    }
}

pub fn read_boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

pub fn parse_os_release(content: &str) -> (String, String, String) {
    let mut pretty = None;
    let mut name = None;
    let mut id = String::new();
    let mut version_id = String::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let val = raw_val.trim().trim_matches('"').trim_matches('\'');
        match key.trim() {
            "PRETTY_NAME" => pretty = Some(val.to_owned()),
            "NAME" => name = Some(val.to_owned()),
            "ID" => id = val.to_owned(),
            "VERSION_ID" => version_id = val.to_owned(),
            _ => {}
        }
    }
    let os_name = pretty.or(name).unwrap_or_else(|| "Linux".to_owned());
    (os_name, id, version_id)
}

pub fn parse_cpuinfo(content: &str) -> (String, u32, bool) {
    let mut model = String::new();
    let mut cores = 0u32;
    let mut has_hypervisor = false;
    for line in content.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "processor" => cores = cores.saturating_add(1),
            "model name" | "Hardware" if model.is_empty() && !val.is_empty() => {
                model = val.to_owned();
            }
            "flags" if val.split_whitespace().any(|f| f == "hypervisor") => {
                has_hypervisor = true;
            }
            _ => {}
        }
    }
    if cores == 0 {
        cores = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1);
    }
    if model.is_empty() {
        model = std::env::consts::ARCH.to_owned();
    }
    (model, cores, has_hypervisor)
}

fn detect_virtualization(has_hypervisor_flag: bool) -> String {
    if let Ok(container) = fs::read_to_string("/run/systemd/container") {
        let c = container.trim();
        if !c.is_empty() {
            return c.to_owned();
        }
    }
    if Path::new("/.dockerenv").exists() {
        return "docker".to_owned();
    }
    if Path::new("/proc/user_beancounters").exists() {
        return "openvz".to_owned();
    }
    if Path::new("/proc/xen").exists() {
        return "xen".to_owned();
    }
    if let Ok(cgroup) = fs::read_to_string("/proc/1/cgroup") {
        if cgroup.contains("/lxc/") || cgroup.contains(":lxc") {
            return "lxc".to_owned();
        }
        if cgroup.contains("/docker/") || cgroup.contains("docker-") {
            return "docker".to_owned();
        }
    }
    for dmi_file in [
        "/sys/class/dmi/id/product_name",
        "/sys/class/dmi/id/sys_vendor",
        "/sys/class/dmi/id/board_vendor",
    ] {
        if let Ok(content) = fs::read_to_string(dmi_file) {
            let lower = content.trim().to_ascii_lowercase();
            if lower.contains("kvm") || lower.contains("qemu") {
                return "kvm".to_owned();
            }
            if lower.contains("vmware") {
                return "vmware".to_owned();
            }
            if lower.contains("microsoft corporation") || lower.contains("virtual machine") {
                return "hyper-v".to_owned();
            }
            if lower.contains("virtualbox") || lower.contains("innotek") {
                return "virtualbox".to_owned();
            }
            if lower.contains("xen") {
                return "xen".to_owned();
            }
            if lower.contains("bochs") {
                return "bochs".to_owned();
            }
            if lower.contains("google") {
                return "gce".to_owned();
            }
            if lower.contains("amazon") {
                return "aws".to_owned();
            }
            if lower.contains("alibaba") || lower.contains("aliyun") {
                return "kvm".to_owned();
            }
        }
    }
    if has_hypervisor_flag {
        "vm".to_owned()
    } else {
        "none".to_owned()
    }
}

pub fn collect_static_info() -> StaticInfo {
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "unknown".to_owned());
    let (os_name, os_id, os_version) = fs::read_to_string("/etc/os-release")
        .map(|s| parse_os_release(&s))
        .unwrap_or_else(|_| ("Linux".to_owned(), "linux".to_owned(), String::new()));
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| "unknown".to_owned());
    let (cpu_model, cpu_cores, has_hv) = fs::read_to_string("/proc/cpuinfo")
        .map(|s| parse_cpuinfo(&s))
        .unwrap_or_else(|_| (std::env::consts::ARCH.to_owned(), 1, false));
    let virtualization = detect_virtualization(has_hv);
    let mem = collect_memory();
    let boot_id = read_boot_id();
    let nics = collect_network(None);
    let primary_nics = nics.into_iter().map(|n| n.name).collect();

    StaticInfo {
        hostname,
        os_name,
        os_id,
        os_version,
        kernel,
        arch: std::env::consts::ARCH.to_owned(),
        virtualization,
        cpu_model,
        cpu_cores,
        mem_total_bytes: mem.mem_total_bytes,
        swap_total_bytes: mem.swap_total_bytes,
        boot_id,
        primary_nics,
    }
}

/// Filter out pseudo, container, loop, and virtual network interfaces.
pub fn is_virtual_nic_name(name: &str) -> bool {
    if name == "lo" {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "docker",
        "br-",
        "veth",
        "virbr",
        "cni",
        "flannel",
        "cali",
        "tun",
        "tap",
        "wg",
        "tailscale",
        "podman",
        "kube",
        "dummy",
        "sit",
        "gre",
        "ip6tnl",
        "bond",
        "macvlan",
        "ifb",
        "ovs",
        "lxcbr",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_sysfs_virtual_nic(name: &str) -> bool {
    let link = Path::new("/sys/class/net").join(name);
    match fs::canonicalize(link) {
        Ok(resolved) => resolved.to_string_lossy().contains("/devices/virtual/net/"),
        Err(_) => false,
    }
}

pub fn parse_proc_net_dev(content: &str) -> Vec<NicCounter> {
    let mut out = Vec::new();
    for line in content.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let name = iface.trim();
        if name.is_empty() {
            continue;
        }
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let Ok(rx_bytes) = cols[0].parse::<u64>() else {
            continue;
        };
        let Ok(tx_bytes) = cols[8].parse::<u64>() else {
            continue;
        };
        out.push(NicCounter {
            name: name.to_owned(),
            rx_bytes,
            tx_bytes,
        });
    }
    out
}

pub fn select_nics(
    all: Vec<NicCounter>,
    nic_filter: Option<&[String]>,
    virtual_check: impl Fn(&str) -> bool,
) -> Vec<NicCounter> {
    if let Some(filter) = nic_filter {
        let allowed: BTreeSet<&str> = filter.iter().map(String::as_str).collect();
        if !allowed.is_empty() {
            return all
                .into_iter()
                .filter(|n| allowed.contains(n.name.as_str()))
                .take(MAX_NIC_ENTRIES)
                .collect();
        }
    }
    let non_virtual_name: Vec<NicCounter> = all
        .into_iter()
        .filter(|n| !is_virtual_nic_name(&n.name))
        .collect();
    let physical: Vec<NicCounter> = non_virtual_name
        .iter()
        .filter(|n| !virtual_check(&n.name))
        .take(MAX_NIC_ENTRIES)
        .cloned()
        .collect();
    if !physical.is_empty() {
        physical
    } else {
        // Cloud containers (e.g., LXC/OpenVZ/WSL) may only expose non-PCI virtual NICs.
        non_virtual_name.into_iter().take(MAX_NIC_ENTRIES).collect()
    }
}

pub fn collect_network(nic_filter: Option<&[String]>) -> Vec<NicCounter> {
    let Ok(content) = fs::read_to_string("/proc/net/dev") else {
        return Vec::new();
    };
    let all = parse_proc_net_dev(&content);
    select_nics(all, nic_filter, is_sysfs_virtual_nic)
}

#[derive(Debug, Clone)]
struct RawMount {
    device: String,
    mount_point: String,
    fs_type: String,
}

fn unescape_mount_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4])
            && let Ok(val) = u8::from_str_radix(oct, 8)
        {
            out.push(val as char);
            i += 4;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn is_ignored_fs(device: &str, mount_point: &str, fs_type: &str) -> bool {
    const IGNORED_FS: &[&str] = &[
        "tmpfs",
        "devtmpfs",
        "proc",
        "sysfs",
        "cgroup",
        "cgroup2",
        "overlay",
        "squashfs",
        "ramfs",
        "fuse.lxcfs",
        "fuse.gvfsd-fuse",
        "fusectl",
        "debugfs",
        "tracefs",
        "securityfs",
        "configfs",
        "pstore",
        "bpf",
        "mqueue",
        "hugetlbfs",
        "devpts",
        "autofs",
        "rpc_pipefs",
        "binfmt_misc",
        "nsfs",
        "efivarfs",
        "iso9660",
    ];
    if IGNORED_FS.contains(&fs_type) {
        return true;
    }
    if device.starts_with("/dev/loop") {
        return true;
    }
    if mount_point.starts_with("/snap/")
        || mount_point.starts_with("/var/lib/docker/")
        || mount_point.starts_with("/var/lib/containers/")
        || mount_point.starts_with("/proc/")
        || mount_point.starts_with("/sys/")
        || mount_point.starts_with("/dev/")
        || mount_point.starts_with("/run/")
        || mount_point.starts_with("/mnt/wsl")
        || mount_point.starts_with("/usr/lib/wsl")
    {
        return true;
    }
    false
}

fn parse_proc_mounts(content: &str) -> Vec<RawMount> {
    let mut mounts = Vec::new();
    let mut seen_devices = BTreeSet::new();
    let mut seen_mounts = BTreeSet::new();

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let (Some(dev), Some(mp), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let device = unescape_mount_field(dev);
        let mount_point = unescape_mount_field(mp);
        if is_ignored_fs(&device, &mount_point, fstype) {
            continue;
        }
        // Keep root mount even if device name is special in containers (unless pseudo-fs ignored above),
        // otherwise require a real block device path.
        let is_root = mount_point == "/";
        if !is_root && !device.starts_with("/dev/") {
            continue;
        }
        if !seen_mounts.insert(mount_point.clone()) {
            continue;
        }
        if !is_root && !seen_devices.insert(device.clone()) {
            continue;
        }
        if is_root {
            seen_devices.insert(device.clone());
        }
        mounts.push(RawMount {
            device,
            mount_point,
            fs_type: fstype.to_owned(),
        });
    }
    mounts
}

pub fn collect_disks() -> (Vec<DiskMount>, u64, u64, u64, f64) {
    let Ok(content) = fs::read_to_string("/proc/mounts") else {
        return (Vec::new(), 0, 0, 0, 0.0);
    };
    let raw_mounts = parse_proc_mounts(&content);
    let mut disks = Vec::new();
    let mut total_all = 0u64;
    let mut used_all = 0u64;
    let mut avail_all = 0u64;

    for m in raw_mounts.into_iter().take(MAX_DISK_MOUNTS) {
        let Ok(st) = rustix::fs::statvfs(m.mount_point.as_str()) else {
            continue;
        };
        let frsize = if st.f_frsize > 0 {
            st.f_frsize
        } else {
            st.f_bsize
        };
        let total = st.f_blocks.saturating_mul(frsize);
        if total == 0 {
            continue;
        }
        let avail = st.f_bavail.saturating_mul(frsize);
        let free = st.f_bfree.saturating_mul(frsize);
        let used = total.saturating_sub(free);
        let denom = used.saturating_add(avail);
        let usage_pct = if denom > 0 {
            round2((used as f64 / denom as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        total_all = total_all.saturating_add(total);
        used_all = used_all.saturating_add(used);
        avail_all = avail_all.saturating_add(avail);
        disks.push(DiskMount {
            mount: m.mount_point,
            device: m.device,
            fs_type: m.fs_type,
            total_bytes: total,
            used_bytes: used,
            avail_bytes: avail,
            usage_pct,
        });
    }

    // Fallback: if container root uses overlayfs and nothing matched, statvfs("/").
    if disks.is_empty()
        && let Ok(st) = rustix::fs::statvfs("/")
    {
        let frsize = if st.f_frsize > 0 {
            st.f_frsize
        } else {
            st.f_bsize
        };
        let total = st.f_blocks.saturating_mul(frsize);
        if total > 0 {
            let avail = st.f_bavail.saturating_mul(frsize);
            let free = st.f_bfree.saturating_mul(frsize);
            let used = total.saturating_sub(free);
            let denom = used.saturating_add(avail);
            let usage_pct = if denom > 0 {
                round2((used as f64 / denom as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            total_all = total;
            used_all = used;
            avail_all = avail;
            disks.push(DiskMount {
                mount: "/".to_owned(),
                device: "rootfs".to_owned(),
                fs_type: "overlay".to_owned(),
                total_bytes: total,
                used_bytes: used,
                avail_bytes: avail,
                usage_pct,
            });
        }
    }

    let denom_all = used_all.saturating_add(avail_all);
    let pct_all = if denom_all > 0 {
        round2((used_all as f64 / denom_all as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    (disks, total_all, used_all, avail_all, pct_all)
}

pub fn collect_disk_sample() -> DiskSample {
    let (disks, disk_total_bytes, disk_used_bytes, disk_avail_bytes, disk_used_pct) =
        collect_disks();
    DiskSample {
        disk_total_bytes,
        disk_used_bytes,
        disk_avail_bytes,
        disk_used_pct,
        disks,
    }
}

pub fn collect_traffic_sample(nic_filter: Option<&[String]>) -> TrafficSample {
    let nics = collect_network(nic_filter);
    let net_rx_bytes_total = nics
        .iter()
        .fold(0u64, |acc, n| acc.saturating_add(n.rx_bytes));
    let net_tx_bytes_total = nics
        .iter()
        .fold(0u64, |acc, n| acc.saturating_add(n.tx_bytes));
    TrafficSample {
        nics,
        net_rx_bytes_total,
        net_tx_bytes_total,
    }
}

pub async fn collect_resource_metrics(
    cpu_sampler: &mut CpuSampler,
    nic_filter: Option<&[String]>,
    include_disks: bool,
    include_nics: bool,
) -> ResourceMetrics {
    let (cpu_pct, cpu_steal_pct) = cpu_sampler.sample().await;
    let mem = collect_memory();
    let (load1, load5, load15, uptime_secs) = collect_load_and_uptime();
    let mem_used_pct = if mem.mem_total_bytes > 0 {
        round2((mem.mem_used_bytes as f64 / mem.mem_total_bytes as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let swap_used_pct = if mem.swap_total_bytes > 0 {
        round2((mem.swap_used_bytes as f64 / mem.swap_total_bytes as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let (disk_total_bytes, disk_used_bytes, disk_avail_bytes, disk_used_pct, disks) =
        if include_disks {
            let (list, t, u, a, p) = collect_disks();
            (Some(t), Some(u), Some(a), Some(p), Some(list))
        } else {
            (None, None, None, None, None)
        };

    let (nics, net_rx_bytes_total, net_tx_bytes_total) = if include_nics {
        let s = collect_traffic_sample(nic_filter);
        (s.nics, s.net_rx_bytes_total, s.net_tx_bytes_total)
    } else {
        (Vec::new(), 0, 0)
    };

    ResourceMetrics {
        cpu_pct,
        cpu_steal_pct,
        load1,
        load5,
        load15,
        mem_total_bytes: mem.mem_total_bytes,
        mem_avail_bytes: mem.mem_avail_bytes,
        mem_used_bytes: mem.mem_used_bytes,
        mem_used_pct,
        swap_total_bytes: mem.swap_total_bytes,
        swap_free_bytes: mem.swap_free_bytes,
        swap_used_bytes: mem.swap_used_bytes,
        swap_used_pct,
        uptime_secs,
        disk_total_bytes,
        disk_used_bytes,
        disk_avail_bytes,
        disk_used_pct,
        disks,
        nics,
        net_rx_bytes_total,
        net_tx_bytes_total,
    }
}

pub fn round2(v: f64) -> f64 {
    if !v.is_finite() {
        0.0
    } else {
        (v * 100.0).round() / 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_delta_calculates_busy_and_steal() {
        let p = CpuSnapshot {
            total: 1000,
            idle: 800,
            steal: 10,
        };
        let c = CpuSnapshot {
            total: 2000,
            idle: 1500,
            steal: 60,
        };
        assert_eq!(compute_cpu_delta(p, c), (30.0, 5.0));
        assert_eq!(compute_cpu_delta(c, c), (0.0, 0.0));
    }

    #[test]
    fn meminfo_excludes_reclaimable_page_cache() {
        let sample = "\
MemTotal:        2048000 kB
MemFree:          100000 kB
MemAvailable:    1200000 kB
Buffers:          150000 kB
Cached:           900000 kB
SwapTotal:       1048576 kB
SwapFree:         900000 kB
";
        let m = parse_meminfo(sample);
        assert_eq!(m.mem_total_bytes, 2_048_000 * 1024);
        assert_eq!(m.mem_avail_bytes, 1_200_000 * 1024);
        assert_eq!(m.mem_used_bytes, 848_000 * 1024);
        assert_eq!(m.swap_total_bytes, 1_048_576 * 1024);
        assert_eq!(m.swap_used_bytes, 148_576 * 1024);

        let fallback = "\
MemTotal:        1000 kB
MemFree:          200 kB
Buffers:          100 kB
Cached:           300 kB
SReclaimable:      50 kB
Shmem:             50 kB
";
        let f = parse_meminfo(fallback);
        assert_eq!(f.mem_avail_bytes, 600 * 1024);
        assert_eq!(f.mem_used_bytes, 400 * 1024);
    }

    #[test]
    fn network_selection_excludes_loopback_and_virtual_bridges() {
        let raw = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
  eth0: 50000 100 0 0 0 0 0 0 25000 80 0 0 0 0 0 0
docker0: 99999 50 0 0 0 0 0 0 99999 50 0 0 0 0 0 0
vethab12: 88888 50 0 0 0 0 0 0 88888 50 0 0 0 0 0 0
br-12345: 77777 50 0 0 0 0 0 0 77777 50 0 0 0 0 0 0
  wg0: 44444 10 0 0 0 0 0 0 44444 10 0 0 0 0 0 0
";
        let parsed = parse_proc_net_dev(raw);
        let selected = select_nics(parsed, None, |_| false);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].name, "eth0");
        assert_eq!(selected[0].rx_bytes, 50_000);
        assert_eq!(selected[0].tx_bytes, 25_000);
    }

    #[test]
    fn os_release_and_cpuinfo_parse_cleanly() {
        let os = "NAME=\"Debian GNU/Linux\"\nVERSION_ID=\"13\"\nID=debian\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n";
        let (pretty, id, ver) = parse_os_release(os);
        assert_eq!(pretty, "Debian GNU/Linux 13 (trixie)");
        assert_eq!(id, "debian");
        assert_eq!(ver, "13");

        let cpu = "processor\t: 0\nmodel name\t: AMD EPYC 7763\nflags\t: fpu hypervisor\nprocessor\t: 1\nmodel name\t: AMD EPYC 7763\n";
        let (model, cores, hv) = parse_cpuinfo(cpu);
        assert_eq!(model, "AMD EPYC 7763");
        assert_eq!(cores, 2);
        assert!(hv);
    }

    #[test]
    fn proc_mounts_filters_pseudo_and_deduplicates_devices() {
        let sample = "\
/dev/vda1 / ext4 rw,relatime 0 0
tmpfs /run tmpfs rw,nosuid 0 0
proc /proc proc rw 0 0
/dev/vda1 /var/lib/foo ext4 rw 0 0
/dev/loop0 /snap/core/1 squashfs ro 0 0
/dev/vdb1 /data ext4 rw 0 0
";
        let mounts = parse_proc_mounts(sample);
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].mount_point, "/");
        assert_eq!(mounts[1].mount_point, "/data");
    }
}
