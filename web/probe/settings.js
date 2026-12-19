import { node } from "/assets/shared/dom.js";
import { formatBytes, formatDateTime } from "./format.js";

function numField(labelText, id, value, min, max) {
  const lab = node("label", labelText);
  const input = document.createElement("input");
  input.type = "number";
  input.id = id;
  input.min = String(min);
  input.max = String(max);
  input.value = String(value);
  lab.append(input);
  return { lab, input };
}

export function renderSettingsView(container, data, callbacks) {
  container.replaceChildren();
  const cfg = data.config;
  const iv = cfg.intervals;

  // 1. Collection intervals & allowlist toggles
  const cfgPanel = node("div", undefined, "probe-panel");
  cfgPanel.append(
    node("h2", `采集频率与目标设置（配置版本 v${cfg.config_version}）`),
    node("p", "默认采用低频采集，避免影响 1 核 2GB 服务器稳定性。修改后主服务器与远程 Agent 在下次轮询自动同步。", "meta"),
  );
  const form = document.createElement("form");
  const grid = node("div", undefined, "probe-form-grid");
  const fRes = numField("资源采集间隔 (秒)", "cfg-res", iv.resource_interval_secs, 30, 3600);
  const fTraffic = numField("流量累计间隔 (秒)", "cfg-traffic", iv.traffic_interval_secs, 30, 3600);
  const fHb = numField("状态上报间隔 (秒)", "cfg-hb", iv.heartbeat_interval_secs, 30, 3600);
  const fDisk = numField("磁盘检查间隔 (秒)", "cfg-disk", iv.disk_interval_secs, 60, 86400);
  const fNet = numField("三网测量间隔 (秒)", "cfg-net", iv.net_quality_interval_secs, 300, 86400);
  const fPkt = numField("每目标采样包数", "cfg-pkt", iv.net_quality_packets, 5, 30);
  const fIp = numField("公网 IP 检查 (秒)", "cfg-ip", iv.public_ip_interval_secs, 300, 86400);
  const fSvc = numField("服务可用性 (秒)", "cfg-svc", iv.services_interval_secs, 1800, 604800);
  const fRisk = numField("IP 风险查询 (秒)", "cfg-risk", iv.ip_risk_interval_secs, 3600, 604800);
  const fMeta = numField("IP 基础属性 (秒)", "cfg-meta", iv.ip_meta_interval_secs, 86400, 2592000);
  const fOff = numField("离线判定超时 (秒)", "cfg-off", cfg.offline_timeout_secs, 120, 3600);
  grid.append(fRes.lab, fTraffic.lab, fHb.lab, fDisk.lab, fNet.lab, fPkt.lab, fIp.lab, fSvc.lab, fRisk.lab, fMeta.lab, fOff.lab);
  form.append(grid);

  // Target allowlist toggles
  const netFs = node("fieldset", undefined, "probe-fieldset");
  netFs.append(node("legend", "允许的三网观测点（仅限受控列表，不支持任意目标）"));
  const netGrid = node("div", undefined, "probe-check-grid");
  const enabledNet = new Set(cfg.enabled_net_targets || []);
  const netChecks = [];
  for (const t of data.net_targets || []) {
    const lab = node("label", undefined, "probe-check");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.value = t.id;
    cb.checked = enabledNet.has(t.id);
    netChecks.push(cb);
    lab.append(cb, document.createTextNode(`${t.label} (IPv${t.ip_version})`));
    netGrid.append(lab);
  }
  netFs.append(netGrid);
  form.append(netFs);

  // Service allowlist toggles
  const svcFs = node("fieldset", undefined, "probe-fieldset");
  svcFs.append(node("legend", "允许的互联网服务检测（不含 Steam）"));
  const svcGrid = node("div", undefined, "probe-check-grid");
  const enabledSvc = new Set(cfg.enabled_services || []);
  const svcChecks = [];
  for (const s of data.services || []) {
    const lab = node("label", undefined, "probe-check");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.value = s.id;
    cb.checked = enabledSvc.has(s.id);
    svcChecks.push(cb);
    lab.append(cb, document.createTextNode(s.label));
    svcGrid.append(lab);
  }
  svcFs.append(svcGrid);
  form.append(svcFs);

  const saveBtn = node("button", "保存采集设置", "primary");
  saveBtn.type = "submit";
  form.append(saveBtn);
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    callbacks.onSaveConfig({
      config_version: cfg.config_version,
      intervals: {
        resource_interval_secs: Number(fRes.input.value),
        traffic_interval_secs: Number(fTraffic.input.value),
        heartbeat_interval_secs: Number(fHb.input.value),
        disk_interval_secs: Number(fDisk.input.value),
        net_quality_interval_secs: Number(fNet.input.value),
        public_ip_interval_secs: Number(fIp.input.value),
        services_interval_secs: Number(fSvc.input.value),
        ip_risk_interval_secs: Number(fRisk.input.value),
        ip_meta_interval_secs: Number(fMeta.input.value),
        net_quality_packets: Number(fPkt.input.value),
      },
      enabled_net_targets: netChecks.filter((c) => c.checked).map((c) => c.value),
      enabled_services: svcChecks.filter((c) => c.checked).map((c) => c.value),
      nic_filter: cfg.nic_filter || null,
      offline_timeout_secs: Number(fOff.input.value),
    });
  });
  cfgPanel.append(form);
  container.append(cfgPanel);

  // 2. IP API Keys (AES-GCM encrypted on main server only)
  const keyPanel = node("div", undefined, "probe-panel");
  keyPanel.append(
    node("h2", "IP 质量数据源与免费 API Key"),
    node("p", "密钥仅在主服务器使用独立 .probe.key 加密存储，绝不发送到远程 Agent，也不会回显完整密钥。Scamalytics 格式为「用户名:密钥」。", "probe-disclaimer"),
  );
  const health = data.health;
  if (health && !health.key_ok) {
    const warnMsg = health.undecryptable_keys > 0
      ? `警告：有 ${health.undecryptable_keys} 个已保存的 API Key 无法用当前 .probe.key 解密（常见于恢复 probe.sqlite3 后未同步恢复原 .probe.key）。请恢复原密钥文件或在下方重新保存。`
      : "警告：探针密钥 .probe.key 不可用（请检查文件权限 0600 及属主），当前无法保存或解密第三方 API Key。";
    keyPanel.append(node("p", warnMsg, "probe-disclaimer probe-diff-warn"));
  }
  const kWrap = node("div", undefined, "probe-table-wrap");
  const kTable = node("table");
  kTable.innerHTML = "<thead><tr><th>数据源</th><th>Key 要求</th><th>当前状态</th><th>免费额度说明</th><th>配置 / 更新</th></tr></thead>";
  const kTb = node("tbody");
  for (const p of data.ip_providers || []) {
    const tr = node("tr");
    tr.append(
      node("td", p.label),
      node("td", p.requires_key ? "需免费 Key" : p.supports_optional_key ? "免 Key（可选 Key）" : "免 Key"),
      node("td", p.configured ? `已配置 ${p.hint} (${formatDateTime(p.updated_at)})` : "未配置"),
      node("td", p.free_tier_note),
    );
    const actTd = node("td");
    if (p.requires_key || p.supports_optional_key) {
      const box = node("div", undefined, "probe-inline-actions");
      const inp = document.createElement("input");
      inp.type = "password";
      inp.autocomplete = "off";
      inp.placeholder = p.id === "scamalytics" ? "username:api_key" : "粘贴 API Key";
      inp.className = "probe-api-input";
      const saveK = node("button", "保存");
      saveK.type = "button";
      saveK.onclick = () => {
        const val = inp.value.trim();
        if (!val) return;
        inp.value = "";
        callbacks.onSaveApiKey(p.id, val);
      };
      box.append(inp, saveK);
      if (p.configured) {
        const delK = node("button", "清除", "danger");
        delK.type = "button";
        delK.onclick = () => callbacks.onDeleteApiKey(p.id);
        box.append(delK);
      }
      actTd.append(box);
    } else {
      actTd.textContent = "无需配置";
    }
    tr.append(actTd);
    kTb.append(tr);
  }
  kTable.append(kTb);
  kWrap.append(kTable);
  keyPanel.append(kWrap);
  container.append(keyPanel);

  // 3. Database maintenance
  const dbPanel = node("div", undefined, "probe-panel");
  const st = data.db_stats || {};
  dbPanel.append(
    node("h2", "probe.sqlite3 存储与历史清理"),
    node("p", `文件大小：${formatBytes(st.file_bytes)} · 原始指标：${st.metrics_raw_rows ?? 0} 行 · 三网记录：${st.net_quality_rows ?? 0} 行 · 服务检测：${st.service_checks_rows ?? 0} 行`, "meta"),
    node("p", "清理仅移除指定天数前的监控历史，保留服务器档案、费用信息、设置、加密 API Key 与 IP 变更历史。", "meta"),
  );
  const pruneRow = node("div", undefined, "probe-inline-actions");
  const daysInp = document.createElement("input");
  daysInp.type = "number";
  daysInp.min = "1";
  daysInp.max = "3650";
  daysInp.value = "90";
  const pruneBtn = node("button", "清理早于该天数的历史", "danger");
  pruneBtn.type = "button";
  pruneBtn.onclick = () => {
    const days = Number(daysInp.value);
    if (!confirm(`确定清理早于 ${days} 天的监控历史数据？`)) return;
    callbacks.onPrune(days);
  };
  pruneRow.append(node("span", "保留最近天数："), daysInp, pruneBtn);
  dbPanel.append(pruneRow);
  container.append(dbPanel);
}
