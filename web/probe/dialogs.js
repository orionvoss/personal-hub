let serverDialogVersion = 0;
let speedtestDialogVersion = 0;

export function openServerDialog(existing = null) {
  serverDialogVersion++;
  const dlg = document.getElementById("server-dialog");
  document.getElementById("server-dialog-title").textContent = existing ? "编辑服务器" : "添加服务器";
  document.getElementById("srv-mode").value = existing ? "edit" : "create";
  document.getElementById("srv-id").value = existing?.id || "";
  document.getElementById("srv-custom-id").value = existing?.id || "";
  document.getElementById("srv-custom-id").disabled = !!existing;
  document.getElementById("srv-name").value = existing?.name || "";
  document.getElementById("srv-region-code").value = existing?.region_code || "";
  document.getElementById("srv-region-label").value = existing?.region_label || "";
  document.getElementById("srv-group").value = existing?.group_name || "";
  document.getElementById("srv-provider").value = existing?.provider || "";
  document.getElementById("srv-plan").value = existing?.plan_name || "";
  document.getElementById("srv-sort").value = String(existing?.sort_order ?? 0);
  document.getElementById("srv-quota-gb").value = existing?.traffic_quota_bytes
    ? String(Math.round((existing.traffic_quota_bytes / (1024 * 1024 * 1024)) * 100) / 100)
    : "";
  document.getElementById("srv-reset-day").value = String(existing?.traffic_reset_day ?? 1);
  document.getElementById("srv-traffic-mode").value = existing?.traffic_mode || "both";
  const b = existing?.billing || {};
  document.getElementById("srv-purchase-price").value = b.purchase_price || "";
  document.getElementById("srv-renewal-price").value = b.renewal_price || "";
  document.getElementById("srv-currency").value = b.currency || "USD";
  document.getElementById("srv-cycle").value = b.cycle || "";
  document.getElementById("srv-purchased-at").value = b.purchased_at || "";
  document.getElementById("srv-expires-at").value = b.expires_at || "";
  document.getElementById("srv-auto-renew").checked = !!b.auto_renew;
  document.getElementById("srv-billing-notes").value = b.notes || "";
  document.getElementById("srv-notes").value = existing?.notes || "";
  document.getElementById("server-form-error").textContent = "";
  dlg.showModal();
}

export function readServerForm() {
  const mode = document.getElementById("srv-mode").value;
  const id = document.getElementById("srv-id").value;
  const quotaRaw = document.getElementById("srv-quota-gb").value.trim();
  const payload = {
    name: document.getElementById("srv-name").value.trim(),
    region_code: document.getElementById("srv-region-code").value.trim(),
    region_label: document.getElementById("srv-region-label").value.trim(),
    group_name: document.getElementById("srv-group").value.trim(),
    provider: document.getElementById("srv-provider").value.trim(),
    plan_name: document.getElementById("srv-plan").value.trim(),
    sort_order: Number(document.getElementById("srv-sort").value || 0),
    traffic_quota_gb: quotaRaw ? Number(quotaRaw) : null,
    traffic_reset_day: Number(document.getElementById("srv-reset-day").value || 1),
    traffic_mode: document.getElementById("srv-traffic-mode").value,
    billing: {
      purchase_price: document.getElementById("srv-purchase-price").value.trim() || null,
      renewal_price: document.getElementById("srv-renewal-price").value.trim() || null,
      currency: document.getElementById("srv-currency").value.trim() || "USD",
      cycle: document.getElementById("srv-cycle").value || null,
      purchased_at: document.getElementById("srv-purchased-at").value || null,
      expires_at: document.getElementById("srv-expires-at").value || null,
      auto_renew: document.getElementById("srv-auto-renew").checked,
      notes: document.getElementById("srv-billing-notes").value.trim(),
    },
    notes: document.getElementById("srv-notes").value.trim(),
  };
  if (mode === "create") {
    const customId = document.getElementById("srv-custom-id").value.trim();
    if (customId) payload.id = customId;
  }
  return { mode, id, payload };
}

export function clearEnrollDialog() {
  document.getElementById("enroll-server-id").value = "";
  document.getElementById("enroll-token").value = "";
  document.getElementById("enroll-command").value = "";
  document.getElementById("enroll-hint").textContent = "";
  document.getElementById("enroll-status").textContent = "";
}

export function clearSpeedtestDialog() {
  document.getElementById("speedtest-server-id").value = "";
  document.getElementById("speedtest-target").textContent = "";
  document.getElementById("speedtest-error").textContent = "";
}

export function openSpeedtestDialog({ id, name }) {
  speedtestDialogVersion++;
  document.getElementById("speedtest-preset").value = "small";
  document.getElementById("speedtest-server-id").value = id || "";
  document.getElementById("speedtest-target").textContent = id
    ? `目标服务器：${name || id}（${id}）`
    : "";
  document.getElementById("speedtest-error").textContent = "";
  document.getElementById("speedtest-dialog").showModal();
}

export function closeServerScopedDialogs() {
  const sDlg = document.getElementById("server-dialog");
  if (sDlg?.open && document.getElementById("srv-mode").value === "edit") {
    sDlg.close();
    document.getElementById("server-form").reset();
    document.getElementById("srv-id").value = "";
    document.getElementById("server-form-error").textContent = "";
  }
  const eDlg = document.getElementById("enroll-dialog");
  if (eDlg?.open) eDlg.close();
  clearEnrollDialog();
  const stDlg = document.getElementById("speedtest-dialog");
  if (stDlg?.open) stDlg.close();
  clearSpeedtestDialog();
}

export function clearAllDialogs() {
  for (const id of ["server-dialog", "enroll-dialog", "speedtest-dialog"]) {
    const dlg = document.getElementById(id);
    if (dlg?.open) dlg.close();
  }
  document.getElementById("server-form").reset();
  document.getElementById("srv-id").value = "";
  document.getElementById("server-form-error").textContent = "";
  clearSpeedtestDialog();
  clearEnrollDialog();
}

export function openEnrollDialog(data) {
  document.getElementById("enroll-server-id").value = data.id || "";
  document.getElementById("enroll-token").value = data.enrollment_token || "";
  document.getElementById("enroll-command").value = data.register_command || "";
  document.getElementById("enroll-hint").textContent = data.install_hint || "";
  document.getElementById("enroll-status").textContent = "";
  document.getElementById("enroll-dialog").showModal();
}

export function bindDialogControls({ onSubmitServer, onConfirmSpeedtest }) {
  const sDlg = document.getElementById("server-dialog");
  const submit = document.getElementById("server-dialog-submit");
  document.getElementById("server-dialog-close").onclick = () => sDlg.close();
  document.getElementById("server-dialog-cancel").onclick = () => sDlg.close();
  document.getElementById("server-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    if (submit.disabled) return;
    submit.disabled = true;
    const version = serverDialogVersion;
    const errEl = document.getElementById("server-form-error");
    errEl.textContent = "";
    try {
      const result = await onSubmitServer(readServerForm());
      if (version !== serverDialogVersion) return;
      sDlg.close();
      if (result?.enroll) openEnrollDialog(result.enroll);
    } catch (err) {
      if (sDlg.open && version === serverDialogVersion) errEl.textContent = err.message || "保存失败";
    } finally {
      submit.disabled = false;
    }
  });

  const eDlg = document.getElementById("enroll-dialog");
  eDlg.addEventListener("close", clearEnrollDialog);
  document.getElementById("enroll-dialog-close").onclick = () => eDlg.close();
  document.getElementById("enroll-dialog-done").onclick = () => eDlg.close();
  document.getElementById("enroll-copy-cmd").onclick = async () => {
    try {
      await navigator.clipboard.writeText(document.getElementById("enroll-command").value);
      document.getElementById("enroll-status").textContent = "已复制注册命令。";
    } catch {
      document.getElementById("enroll-status").textContent = "无法自动复制，请手动选择复制。";
    }
  };
  document.getElementById("enroll-copy-token").onclick = async () => {
    try {
      await navigator.clipboard.writeText(document.getElementById("enroll-token").value);
      document.getElementById("enroll-status").textContent = "已复制一次性令牌。";
    } catch {
      document.getElementById("enroll-status").textContent = "无法自动复制，请手动选择复制。";
    }
  };

  const stDlg = document.getElementById("speedtest-dialog");
  stDlg.addEventListener("close", clearSpeedtestDialog);
  document.getElementById("speedtest-dialog-close").onclick = () => stDlg.close();
  document.getElementById("speedtest-cancel").onclick = () => stDlg.close();
  const confirmSpeedtest = document.getElementById("speedtest-confirm");
  confirmSpeedtest.onclick = async () => {
    if (confirmSpeedtest.disabled) return;
    confirmSpeedtest.disabled = true;
    const version = speedtestDialogVersion;
    const errEl = document.getElementById("speedtest-error");
    errEl.textContent = "";
    try {
      const serverId = document.getElementById("speedtest-server-id").value;
      if (!serverId) {
        errEl.textContent = "目标服务器已变更，请重新打开测速弹窗。";
        return;
      }
      const preset = document.getElementById("speedtest-preset").value;
      await onConfirmSpeedtest(preset, serverId);
      if (version === speedtestDialogVersion) stDlg.close();
    } catch (err) {
      if (stDlg.open && version === speedtestDialogVersion) errEl.textContent = err.message || "触发失败";
    } finally {
      confirmSpeedtest.disabled = false;
    }
  };
}
