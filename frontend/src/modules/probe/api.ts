import { requestJSON } from "@/core/api";
import type { ModuleRuntime } from "@/core/module-runtime";
import { HubError, type SyncSession } from "@/core/types";

export function failure(code: string, statusCode = 0) {
  const messages: Record<string, string> = {
    invalid_id: "标识格式无效。",
    invalid_server_id: "节点 ID 无效，请检查长度和字符。",
    invalid_server_name: "请填写有效的服务器名称。",
    invalid_json: "请求格式无效，请核对输入。",
    invalid_query: "查询参数无效。",
    invalid_range: "请选择有效的趋势区间。",
    invalid_ip_version: "请选择 IPv4 或 IPv6。",
    invalid_ip_family: "该地址与所选协议族不符。",
    invalid_traffic_mode: "请选择有效的流量计费口径。",
    invalid_billing_cycle: "请选择有效的费用周期。",
    invalid_speedtest_preset: "请选择轻量或标准测速。",
    cannot_delete_local_server: "不能移除本机节点。",
    unknown_net_target: "观测点已变更，请刷新设置。",
    unknown_service_id: "服务已变更，请刷新列表。",
    unknown_task_type: "不支持此检测任务。",
    task_not_found: "任务已不存在，请刷新。",
    not_found: "请求的记录不存在。",
    unsupported_probe_protocol: "采集端协议版本不支持。",
    invalid_static_info: "采集端硬件信息无效。",
    invalid_report_item: "采集端上报内容无效。",
    batch_too_large: "上报数据量超出限制。",
    cancelled: "请求已取消。",
    unauthorized: "请先登录。",
    invalid_response: statusCode >= 500
      ? `服务暂不可用（HTTP ${statusCode}）。`
      : "响应异常，请重试。",
    service_unavailable: "服务暂不可用（HTTP 503）。",
    network: "网络连接失败。",
    notes_too_long: "备注最多 1502 个字符。",
    already_registered: "设备已接入，重绑前请先撤销旧凭据。",
    server_not_found: "未找到该服务器。",
    server_already_exists: "该服务器 ID 已存在。",
    invalid_price: "价格格式无效（最多 4 位小数）。",
    invalid_date: "日期格式应为 YYYY-MM-DD。",
    invalid_currency: "币种应为 3 位字母代码。",
    invalid_collection_interval: "采集间隔超出允许范围。",
    invalid_sort_order: "排序值必须在 -9999 到 9999 之间。",
    invalid_traffic_quota: "流量额度必须是大于等于 0 的有效数值（不超过 1,000,000 GB）。",
    invalid_traffic_reset_day: "流量重置日必须在 1 到 31 之间。",
    invalid_offline_timeout: "离线超时必须在 120 到 3600 秒之间。",
    invalid_retention_days: "保留天数必须在 1 到 3650 之间。",
    speedtest_confirmation_required: "请先确认带宽测速。",
    speedtest_already_running: "已有测速正在进行。",
    probe_db_unavailable: "探针库不可用（其余模块正常运行），请检查日志或恢复备份。",
  };
  return new HubError(messages[code] ?? "探针请求失败，请刷新后重试。", code, statusCode);
}

export function createProbeApi(runtime: ModuleRuntime, session: SyncSession) {
  return async (path: string, method: string, body: unknown, signal: AbortSignal) => {
    const { access, io } = runtime;
    try {
      await access.assertAccess();
      signal.throwIfAborted();
      const headers = access.headers(session.clientId);
      if (body !== undefined) headers["Content-Type"] = "application/json";
      const data = await requestJSON(path, { method, headers, body, signal }, failure);
      signal.throwIfAborted();
      return data;
    } catch (error) {
      if (signal.aborted) throw Object.assign(failure("cancelled"), { aborted: true });
      if (error instanceof HubError && error.status === 401 && io.session === session) {
        try {
          await access.invalidateLocal("unauthorized");
        } finally {
          if (io.session === session) io.disconnect();
        }
      }
      throw error;
    }
  };
}
