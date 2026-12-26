import { node } from "./dom.js";
import { formatBytes } from "./format.js";

function numField(labelText, id, value, min, max) {
  const lab = node("label", labelText);
  const input = document.createElement("input");
  input.required = true;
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
  const fMeta = numField("IP 属性 (秒)", "cfg-meta", iv.ip_meta_interval_secs, 86400, 2592000);
  const fOff = numField("离线超时 (秒)", "cfg-off", cfg.offline_timeout_secs, 120, 3600);
  grid.append(fRes.lab, fTraffic.lab, fHb.lab, fDisk.lab, fNet.lab, fPkt.lab, fIp.lab, fSvc.lab, fMeta.lab, fOff.lab);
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
          ip_meta_interval_secs: Number(fMeta.input.value),
          net_quality_packets: Number(fPkt.input.value),
        },
        enabled_net_targets: netChecks.filter((c) => c.checked).map((c) => c.value),
        enabled_services: svcChecks.filter((c) => c.checked).map((c) => c.value),
        nic_filter: cfg.nic_filter || null,
        offline_timeout_secs: Number(fOff.input.value),
      });
    } catch (error) {
      callbacks.show(error);
    } finally {
      if (saveBtn.isConnected) {
        saveBtn.disabled = false;
        saveBtn.textContent = "保存设置";
      }
    }
  });
  cfgPanel.append(form);
  container.append(cfgPanel);

  const dbPanel = node("div", undefined, "probe-panel");
  const st = data.db_stats || {};
  dbPanel.append(
    node("h2", "存储与清理"),
    node("p", `${formatBytes(st.file_bytes)} · 指标 ${st.metrics_raw_rows ?? 0} 行 · 三网 ${st.net_quality_rows ?? 0} 行 · 服务 ${st.service_checks_rows ?? 0} 行`, "meta"),
  );
  const pruneRow = node("div", undefined, "probe-inline-actions");
  const daysInp = document.createElement("input");
  daysInp.required = true;
  daysInp.setAttribute("aria-label", "保留天数");
  daysInp.type = "number";
  daysInp.min = "1";
  daysInp.max = "3650";
  daysInp.value = "90";
  const pruneBtn = node("button", "清理历史", "danger");
  pruneBtn.type = "button";
  pruneBtn.onclick = async () => {
    const days = Number(daysInp.value);
    if (!daysInp.reportValidity()) return;
    if (!await callbacks.ask("清理历史", `清理早于 ${days} 天的监控历史？`)) return;
    if (pruneBtn.disabled) return;
    pruneBtn.disabled = true;
    pruneBtn.textContent = "清理中…";
    try {
      await callbacks.onPrune(days);
    } catch (error) {
      callbacks.show(error);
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
