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

  const cfgPanel = node("div", undefined, "probe-panel");
  cfgPanel.append(
    node("h2", `采集频率（v${cfg.config_version}）`),
    node("p", "修改后自动同步至主控与远程节点。", "meta"),
  );
  const form = document.createElement("form");
  const grid = node("div", undefined, "probe-form-grid");
  const fRes = numField("资源间隔 (秒)", "cfg-res", iv.resource_interval_secs, 30, 3600);
  const fTraffic = numField("流量间隔 (秒)", "cfg-traffic", iv.traffic_interval_secs, 30, 3600);
  const fHb = numField("心跳间隔 (秒)", "cfg-hb", iv.heartbeat_interval_secs, 30, 3600);
  const fDisk = numField("磁盘间隔 (秒)", "cfg-disk", iv.disk_interval_secs, 60, 86400);
  const fNet = numField("三网间隔 (秒)", "cfg-net", iv.net_quality_interval_secs, 300, 86400);
  const fPkt = numField("每目标包数", "cfg-pkt", iv.net_quality_packets, 5, 30);
  const fIp = numField("公网 IP (秒)", "cfg-ip", iv.public_ip_interval_secs, 300, 86400);
  const fSvc = numField("服务检测 (秒)", "cfg-svc", iv.services_interval_secs, 1800, 604800);
  const fRisk = numField("IP 风险 (秒)", "cfg-risk", iv.ip_risk_interval_secs, 3600, 604800);
  const fMeta = numField("IP 属性 (秒)", "cfg-meta", iv.ip_meta_interval_secs, 86400, 2592000);
  const fOff = numField("离线超时 (秒)", "cfg-off", cfg.offline_timeout_secs, 120, 3600);
  grid.append(fRes.lab, fTraffic.lab, fHb.lab, fDisk.lab, fNet.lab, fPkt.lab, fIp.lab, fSvc.lab, fRisk.lab, fMeta.lab, fOff.lab);
  form.append(grid);

  const netFs = node("fieldset", undefined, "probe-fieldset");
  netFs.append(node("legend", "三网观测点"));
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
    lab.append(cb, document.createTextNode(`${t.label} (v${t.ip_version})`));
    netGrid.append(lab);
  }
  netFs.append(netGrid);
  form.append(netFs);

  const svcFs = node("fieldset", undefined, "probe-fieldset");
  svcFs.append(node("legend", "服务检测列表"));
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

  const saveBtn = node("button", "保存设置", "primary");
  saveBtn.type = "submit";
  form.append(saveBtn);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (saveBtn.disabled) return;
    saveBtn.disabled = true;
    saveBtn.textContent = "保存中…";
    try {
      await callbacks.onSaveConfig({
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
    } finally {
      if (saveBtn.isConnected) {
        saveBtn.disabled = false;
        saveBtn.textContent = "保存设置";
      }
    }
  });
  cfgPanel.append(form);
  container.append(cfgPanel);

  const keyPanel = node("div", undefined, "probe-panel");
  keyPanel.append(node("h2", "IP 数据源 Key"));
  const health = data.health;
  if (health && !health.key_ok) {
    const warnMsg = health.key_status === "check_failed" || health.key_error === "probe_key_health_check_failed"
      ? "无法检查已存 API Key 健康状态，请检查探针库状态与服务日志。"
      : health.undecryptable_keys > 0
      ? `${health.undecryptable_keys} 个已存 Key 无法解密，请恢复原 .probe.key 或重新保存。`
      : ".probe.key 不可用（需 0600 且属主为服务用户），暂无法保存或解密 Key。";
    keyPanel.append(node("p", warnMsg, "probe-disclaimer probe-diff-warn"));
  }
  const kWrap = node("div", undefined, "probe-table-wrap");
  const kTable = node("table");
  kTable.innerHTML = "<thead><tr><th>数据源</th><th>Key</th><th>状态</th><th>额度</th><th>操作</th></tr></thead>";
  const kTb = node("tbody");
  for (const p of data.ip_providers || []) {
    const tr = node("tr");
    const statusText = p.configured ? `已配 ${p.hint}` : "未配";
    const statusTd = node("td", statusText);
    if (p.configured && p.updated_at) statusTd.title = "更新于 " + formatDateTime(p.updated_at);
    tr.append(
      node("td", p.label),
      node("td", p.requires_key ? "必需" : p.supports_optional_key ? "可选" : "免 Key"),
      statusTd,
      node("td", p.free_tier_note),
    );
    const actTd = node("td");
    if (p.requires_key || p.supports_optional_key) {
      const box = node("div", undefined, "probe-inline-actions");
      const inp = document.createElement("input");
      inp.type = "password";
      inp.autocomplete = "off";
      inp.placeholder = p.id === "scamalytics" ? "用户名:密钥" : "API Key";
      inp.className = "probe-api-input";
      const saveK = node("button", "保存");
      saveK.type = "button";
      saveK.onclick = async () => {
        const val = inp.value.trim();
        if (!val || saveK.disabled) return;
        saveK.disabled = true;
        saveK.textContent = "保存中…";
        try {
          inp.value = "";
          await callbacks.onSaveApiKey(p.id, val);
        } finally {
          if (saveK.isConnected) {
            saveK.disabled = false;
            saveK.textContent = "保存";
          }
        }
      };
      box.append(inp, saveK);
      if (p.configured) {
        const delK = node("button", "清除", "danger");
        delK.type = "button";
        delK.onclick = async () => {
          if (delK.disabled) return;
          delK.disabled = true;
          try {
            await callbacks.onDeleteApiKey(p.id);
          } finally {
            if (delK.isConnected) delK.disabled = false;
          }
        };
        box.append(delK);
      }
      actTd.append(box);
    } else {
      actTd.textContent = "—";
    }
    tr.append(actTd);
    kTb.append(tr);
  }
  kTable.append(kTb);
  kWrap.append(kTable);
  keyPanel.append(kWrap);
  container.append(keyPanel);

  const dbPanel = node("div", undefined, "probe-panel");
  const st = data.db_stats || {};
  dbPanel.append(
    node("h2", "存储与清理"),
    node("p", `${formatBytes(st.file_bytes)} · 指标 ${st.metrics_raw_rows ?? 0} 行 · 三网 ${st.net_quality_rows ?? 0} 行 · 服务 ${st.service_checks_rows ?? 0} 行`, "meta"),
  );
  const pruneRow = node("div", undefined, "probe-inline-actions");
  const daysInp = document.createElement("input");
  daysInp.type = "number";
  daysInp.min = "1";
  daysInp.max = "3650";
  daysInp.value = "90";
  const pruneBtn = node("button", "清理历史", "danger");
  pruneBtn.type = "button";
  pruneBtn.onclick = async () => {
    const days = Number(daysInp.value);
    if (!confirm(`清理早于 ${days} 天的监控历史？`)) return;
    if (pruneBtn.disabled) return;
    pruneBtn.disabled = true;
    pruneBtn.textContent = "清理中…";
    try {
      await callbacks.onPrune(days);
    } finally {
      if (pruneBtn.isConnected) {
        pruneBtn.disabled = false;
        pruneBtn.textContent = "清理历史";
      }
    }
  };
  pruneRow.append(node("span", "保留天数"), daysInp, pruneBtn);
  dbPanel.append(pruneRow);
  container.append(dbPanel);
}
