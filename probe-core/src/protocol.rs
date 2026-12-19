//! Wire protocol shared between Personal Hub server and personal-hub-agent.

use serde::{Deserialize, Serialize};

pub const MAX_REPORT_BATCH_ITEMS: usize = 64;
pub const MAX_REPORT_BODY_BYTES: usize = 512 * 1024;
pub const MAX_NET_SAMPLES_PER_ROUND: usize = 32;
pub const MAX_SERVICE_CHECKS_PER_BATCH: usize = 64;
pub const MAX_NIC_ENTRIES: usize = 32;
pub const MAX_DISK_MOUNTS: usize = 32;

/// Default low-frequency collection intervals (seconds).
pub const DEFAULT_RESOURCE_INTERVAL_SECS: u64 = 120; // 2 min
pub const DEFAULT_TRAFFIC_INTERVAL_SECS: u64 = 120; // 2 min
pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: u64 = 120; // 2 min
pub const DEFAULT_DISK_INTERVAL_SECS: u64 = 900; // 15 min
pub const DEFAULT_NET_QUALITY_INTERVAL_SECS: u64 = 900; // 15 min
pub const DEFAULT_PUBLIC_IP_INTERVAL_SECS: u64 = 3600; // 1 hour
pub const DEFAULT_SERVICES_INTERVAL_SECS: u64 = 43_200; // 12 hours
pub const DEFAULT_IP_RISK_INTERVAL_SECS: u64 = 86_400; // 24 hours
pub const DEFAULT_IP_META_INTERVAL_SECS: u64 = 604_800; // 7 days
pub const DEFAULT_NET_QUALITY_PACKETS: u32 = 20;

/// Safe lower/upper bounds preventing accidental high-frequency polling.
pub const MIN_RESOURCE_INTERVAL_SECS: u64 = 30;
pub const MAX_RESOURCE_INTERVAL_SECS: u64 = 3600;
pub const MIN_DISK_INTERVAL_SECS: u64 = 60;
pub const MAX_DISK_INTERVAL_SECS: u64 = 86_400;
pub const MIN_NET_QUALITY_INTERVAL_SECS: u64 = 300;
pub const MAX_NET_QUALITY_INTERVAL_SECS: u64 = 86_400;
pub const MIN_PUBLIC_IP_INTERVAL_SECS: u64 = 300;
pub const MAX_PUBLIC_IP_INTERVAL_SECS: u64 = 86_400;
pub const MIN_SERVICES_INTERVAL_SECS: u64 = 1800;
pub const MAX_SERVICES_INTERVAL_SECS: u64 = 604_800;
pub const MIN_IP_RISK_INTERVAL_SECS: u64 = 3600;
pub const MAX_IP_RISK_INTERVAL_SECS: u64 = 604_800;
pub const MIN_IP_META_INTERVAL_SECS: u64 = 86_400;
pub const MAX_IP_META_INTERVAL_SECS: u64 = 2_592_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CollectionIntervals {
    pub resource_interval_secs: u64,
    pub traffic_interval_secs: u64,
    pub heartbeat_interval_secs: u64,
    pub disk_interval_secs: u64,
    pub net_quality_interval_secs: u64,
    pub public_ip_interval_secs: u64,
    pub services_interval_secs: u64,
    pub ip_risk_interval_secs: u64,
    pub ip_meta_interval_secs: u64,
    #[serde(default = "default_net_packets")]
    pub net_quality_packets: u32,
}

fn default_net_packets() -> u32 {
    DEFAULT_NET_QUALITY_PACKETS
}

impl Default for CollectionIntervals {
    fn default() -> Self {
        Self {
            resource_interval_secs: DEFAULT_RESOURCE_INTERVAL_SECS,
            traffic_interval_secs: DEFAULT_TRAFFIC_INTERVAL_SECS,
            heartbeat_interval_secs: DEFAULT_HEARTBEAT_INTERVAL_SECS,
            disk_interval_secs: DEFAULT_DISK_INTERVAL_SECS,
            net_quality_interval_secs: DEFAULT_NET_QUALITY_INTERVAL_SECS,
            public_ip_interval_secs: DEFAULT_PUBLIC_IP_INTERVAL_SECS,
            services_interval_secs: DEFAULT_SERVICES_INTERVAL_SECS,
            ip_risk_interval_secs: DEFAULT_IP_RISK_INTERVAL_SECS,
            ip_meta_interval_secs: DEFAULT_IP_META_INTERVAL_SECS,
            net_quality_packets: DEFAULT_NET_QUALITY_PACKETS,
        }
    }
}

impl CollectionIntervals {
    pub fn clamp(&mut self) {
        self.resource_interval_secs = self
            .resource_interval_secs
            .clamp(MIN_RESOURCE_INTERVAL_SECS, MAX_RESOURCE_INTERVAL_SECS);
        self.traffic_interval_secs = self
            .traffic_interval_secs
            .clamp(MIN_RESOURCE_INTERVAL_SECS, MAX_RESOURCE_INTERVAL_SECS);
        self.heartbeat_interval_secs = self
            .heartbeat_interval_secs
            .clamp(MIN_RESOURCE_INTERVAL_SECS, MAX_RESOURCE_INTERVAL_SECS);
        self.disk_interval_secs = self
            .disk_interval_secs
            .clamp(MIN_DISK_INTERVAL_SECS, MAX_DISK_INTERVAL_SECS);
        self.net_quality_interval_secs = self
            .net_quality_interval_secs
            .clamp(MIN_NET_QUALITY_INTERVAL_SECS, MAX_NET_QUALITY_INTERVAL_SECS);
        self.public_ip_interval_secs = self
            .public_ip_interval_secs
            .clamp(MIN_PUBLIC_IP_INTERVAL_SECS, MAX_PUBLIC_IP_INTERVAL_SECS);
        self.services_interval_secs = self
            .services_interval_secs
            .clamp(MIN_SERVICES_INTERVAL_SECS, MAX_SERVICES_INTERVAL_SECS);
        self.ip_risk_interval_secs = self
            .ip_risk_interval_secs
            .clamp(MIN_IP_RISK_INTERVAL_SECS, MAX_IP_RISK_INTERVAL_SECS);
        self.ip_meta_interval_secs = self
            .ip_meta_interval_secs
            .clamp(MIN_IP_META_INTERVAL_SECS, MAX_IP_META_INTERVAL_SECS);
        self.net_quality_packets = self.net_quality_packets.clamp(5, 30);
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if !(MIN_RESOURCE_INTERVAL_SECS..=MAX_RESOURCE_INTERVAL_SECS)
            .contains(&self.resource_interval_secs)
            || !(MIN_RESOURCE_INTERVAL_SECS..=MAX_RESOURCE_INTERVAL_SECS)
                .contains(&self.traffic_interval_secs)
            || !(MIN_RESOURCE_INTERVAL_SECS..=MAX_RESOURCE_INTERVAL_SECS)
                .contains(&self.heartbeat_interval_secs)
            || !(MIN_DISK_INTERVAL_SECS..=MAX_DISK_INTERVAL_SECS).contains(&self.disk_interval_secs)
            || !(MIN_NET_QUALITY_INTERVAL_SECS..=MAX_NET_QUALITY_INTERVAL_SECS)
                .contains(&self.net_quality_interval_secs)
            || !(MIN_PUBLIC_IP_INTERVAL_SECS..=MAX_PUBLIC_IP_INTERVAL_SECS)
                .contains(&self.public_ip_interval_secs)
            || !(MIN_SERVICES_INTERVAL_SECS..=MAX_SERVICES_INTERVAL_SECS)
                .contains(&self.services_interval_secs)
            || !(MIN_IP_RISK_INTERVAL_SECS..=MAX_IP_RISK_INTERVAL_SECS)
                .contains(&self.ip_risk_interval_secs)
            || !(MIN_IP_META_INTERVAL_SECS..=MAX_IP_META_INTERVAL_SECS)
                .contains(&self.ip_meta_interval_secs)
            || !(5..=30).contains(&self.net_quality_packets)
        {
            return Err("invalid_collection_interval");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub config_version: i64,
    pub intervals: CollectionIntervals,
    pub enabled_net_targets: Vec<String>,
    pub enabled_services: Vec<String>,
    #[serde(default)]
    pub nic_filter: Option<Vec<String>>,
    #[serde(default = "default_offline_timeout")]
    pub offline_timeout_secs: u64,
}

fn default_offline_timeout() -> u64 {
    360
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            config_version: 1,
            intervals: CollectionIntervals::default(),
            enabled_net_targets: crate::net_quality::default_enabled_target_ids(),
            enabled_services: crate::services::default_enabled_service_ids(),
            nic_filter: None,
            offline_timeout_secs: 360,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterRequest {
    pub server_id: String,
    pub enrollment_token: String,
    pub agent_version: String,
    #[serde(default)]
    pub static_info: Option<StaticInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub server_id: String,
    pub device_token: String,
    pub config: AgentConfig,
    pub server_time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StaticInfo {
    pub hostname: String,
    pub os_name: String,
    pub os_id: String,
    pub os_version: String,
    pub kernel: String,
    pub arch: String,
    pub virtualization: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub mem_total_bytes: u64,
    pub swap_total_bytes: u64,
    pub boot_id: String,
    #[serde(default)]
    pub primary_nics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskMount {
    pub mount: String,
    pub device: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
    pub usage_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NicCounter {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrafficSample {
    pub nics: Vec<NicCounter>,
    pub net_rx_bytes_total: u64,
    pub net_tx_bytes_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiskSample {
    pub disk_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub disk_avail_bytes: u64,
    pub disk_used_pct: f64,
    #[serde(default)]
    pub disks: Vec<DiskMount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceMetrics {
    pub cpu_pct: f64,
    pub cpu_steal_pct: f64,
    pub load1: f64,
    pub load5: f64,
    pub load15: f64,
    pub mem_total_bytes: u64,
    pub mem_avail_bytes: u64,
    pub mem_used_bytes: u64,
    pub mem_used_pct: f64,
    pub swap_total_bytes: u64,
    pub swap_free_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_used_pct: f64,
    pub uptime_secs: u64,
    #[serde(default)]
    pub disk_total_bytes: Option<u64>,
    #[serde(default)]
    pub disk_used_bytes: Option<u64>,
    #[serde(default)]
    pub disk_avail_bytes: Option<u64>,
    #[serde(default)]
    pub disk_used_pct: Option<f64>,
    #[serde(default)]
    pub disks: Option<Vec<DiskMount>>,
    #[serde(default)]
    pub nics: Vec<NicCounter>,
    pub net_rx_bytes_total: u64,
    pub net_tx_bytes_total: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetSampleStatus {
    Ok,
    Timeout,
    Refused,
    NetworkError,
    Unsupported,
    NoSamples,
}

impl NetSampleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Timeout => "timeout",
            Self::Refused => "refused",
            Self::NetworkError => "network_error",
            Self::Unsupported => "unsupported",
            Self::NoSamples => "no_samples",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetQualitySample {
    pub target_id: String,
    pub carrier: String, // telecom | unicom | mobile
    pub region: String,  // bj | sh | gd
    pub ip_version: u8,  // 4 | 6
    pub method: String,  // tcping
    pub status: NetSampleStatus,
    pub sent: u32,
    pub received: u32,
    pub loss_pct: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub median_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    #[serde(default)]
    pub timeout_count: u32,
    #[serde(default)]
    pub refused_count: u32,
    #[serde(default)]
    pub error_count: u32,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetQualityRound {
    pub ts: i64,
    pub samples: Vec<NetQualitySample>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PublicIpObservation {
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    #[serde(default)]
    pub ipv4_error: Option<String>,
    #[serde(default)]
    pub ipv6_error: Option<String>,
    /// Usable Linux global unicast addresses, independent of the observed exit IP.
    #[serde(default)]
    pub local_ipv6: Option<Vec<std::net::Ipv6Addr>>,
    /// Kernel route selection to the existing IPv6 trace target (no packet sent).
    #[serde(default)]
    pub ipv6_source: Option<std::net::Ipv6Addr>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceCheckStatus {
    Available,
    Partial,
    RegionBlocked,
    ConnectFailed,
    Uncertain,
}

impl ServiceCheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Partial => "partial",
            Self::RegionBlocked => "region_blocked",
            Self::ConnectFailed => "connect_failed",
            Self::Uncertain => "uncertain",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceCheckResult {
    pub service_id: String,
    pub category: String,
    pub ip_version: u8,
    pub status: ServiceCheckStatus,
    /// Platform-reported region only. Never filled from IP geolocation DB.
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub detail: Option<String>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeedtestPreset {
    Small,  // 25 MiB down + 10 MiB up (~35 MiB)
    Medium, // 50 MiB down + 20 MiB up (~70 MiB)
}

impl SpeedtestPreset {
    pub fn down_bytes(self) -> u64 {
        match self {
            Self::Small => 25 * 1024 * 1024,
            Self::Medium => 50 * 1024 * 1024,
        }
    }

    pub fn up_bytes(self) -> u64 {
        match self {
            Self::Small => 10 * 1024 * 1024,
            Self::Medium => 20 * 1024 * 1024,
        }
    }

    pub fn estimated_mb(self) -> u32 {
        match self {
            Self::Small => 35,
            Self::Medium => 70,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpeedtestResult {
    pub task_id: String,
    pub preset: SpeedtestPreset,
    pub status: String, // completed | cancelled | failed
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
    pub bytes_downloaded: u64,
    pub bytes_uploaded: u64,
    pub duration_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskType {
    CollectMetrics,
    NetQuality,
    ServiceCheck {
        #[serde(default)]
        service_id: Option<String>,
        #[serde(default)]
        ip_version: Option<u8>,
    },
    PublicIp,
    Speedtest {
        preset: SpeedtestPreset,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingTask {
    pub task_id: String,
    pub task: TaskType,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskUpdate {
    pub task_id: String,
    pub state: TaskState,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportItem {
    pub report_id: String,
    pub ts: i64,
    pub boot_id: String,
    #[serde(default)]
    pub static_info: Option<StaticInfo>,
    #[serde(default)]
    pub metrics: Option<ResourceMetrics>,
    #[serde(default)]
    pub traffic_sample: Option<TrafficSample>,
    #[serde(default)]
    pub disk_sample: Option<DiskSample>,
    #[serde(default)]
    pub net_quality_round: Option<NetQualityRound>,
    #[serde(default)]
    pub public_ips: Option<PublicIpObservation>,
    #[serde(default)]
    pub service_checks: Option<Vec<ServiceCheckResult>>,
    #[serde(default)]
    pub speedtest_result: Option<SpeedtestResult>,
    #[serde(default)]
    pub task_update: Option<TaskUpdate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportBatch {
    pub server_id: String,
    pub agent_version: String,
    pub items: Vec<ReportItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportAck {
    pub accepted: usize,
    pub deduplicated: usize,
    pub config_version: i64,
    pub server_time: i64,
    #[serde(default)]
    pub config: Option<AgentConfig>,
    #[serde(default)]
    pub pending_tasks: Vec<PendingTask>,
    #[serde(default)]
    pub cancelled_task_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasksPollResponse {
    pub config_version: i64,
    #[serde(default)]
    pub config: Option<AgentConfig>,
    pub pending_tasks: Vec<PendingTask>,
    #[serde(default)]
    pub cancelled_task_ids: Vec<String>,
    pub server_time: i64,
}
