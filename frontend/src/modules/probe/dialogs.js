import { formatDateTime } from "./format.js";

export function createDialogs($, signal) {
  let serverDialogVersion = 0;
  let speedtestDialogVersion = 0;

  function openServerDialog(existing = null) {
    serverDialogVersion++;
    const dlg = $("server-dialog");
    $("server-dialog-title").textContent = existing ? "编辑服务器" : "添加服务器";
    $("srv-mode").value = existing ? "edit" : "create";
    $("srv-id").value = existing?.id || "";
    $("srv-custom-id").value = existing?.id || "";
    $("srv-custom-id").disabled = !!existing;
    $("srv-name").value = existing?.name || "";
    $("srv-region-code").value = existing?.region_code || "";
    $("srv-region-label").value = existing?.region_label || "";
    $("srv-sort").value = String(existing?.sort_order ?? 0);
    $("srv-quota-gb").value = existing?.traffic_quota_bytes
      ? String(existing.traffic_quota_bytes / 1024 ** 3)
      : "";
    $("srv-reset-day").value = String(existing?.traffic_reset_day ?? 1);
    $("srv-traffic-mode").value = existing?.traffic_mode || "both";
    const b = existing?.billing || {};
    $("srv-price").value = b.price ?? "";
    $("srv-currency").value = b.currency || "USD";
    $("srv-cycle").value = b.cycle || "";
    $("srv-expires-at").value = b.expires_at || "";
    $("srv-notes").value = existing?.notes || "";
    $("server-form-error").textContent = "";
    dlg.showModal();
  }

  function readServerForm() {
    const mode = $("srv-mode").value;
    const id = $("srv-id").value;
    const quotaRaw = $("srv-quota-gb").value.trim();
    if ([...$("srv-notes").value].length > 1502) throw new Error("备注最多 1502 个字符。");
    const payload = {
      name: $("srv-name").value.trim(),
      region_code: $("srv-region-code").value.trim(),
      region_label: $("srv-region-label").value.trim(),
      sort_order: Number($("srv-sort").value || 0),
      traffic_quota_gb: quotaRaw ? Number(quotaRaw) : null,
      traffic_reset_day: Number($("srv-reset-day").value || 1),
      traffic_mode: $("srv-traffic-mode").value,
      billing: {
        price: $("srv-price").value.trim() || null,
        currency: $("srv-currency").value.trim() || "USD",
        cycle: $("srv-cycle").value || null,
        expires_at: $("srv-expires-at").value || null,
      },
      notes: $("srv-notes").value,
    };
    if (mode === "create") {
      const customId = $("srv-custom-id").value.trim();
      if (customId) payload.id = customId;
    }
    return { mode, id, payload };
  }

  function clearEnrollDialog() {
    $("enroll-manual").open = false;
    $("enroll-server-id").value = "";
    $("enroll-token").value = "";
    $("enroll-command").value = "";
    $("enroll-hint").textContent = "";
    $("enroll-status").textContent = "";
  }

  function clearSpeedtestDialog() {
    $("speedtest-server-id").value = "";
    $("speedtest-target").textContent = "";
    $("speedtest-error").textContent = "";
  }

  function openSpeedtestDialog({ id, name }) {
    speedtestDialogVersion++;
    $("speedtest-preset").value = "small";
    $("speedtest-server-id").value = id || "";
    $("speedtest-target").textContent = id
      ? `目标：${name || id}`
      : "";
    $("speedtest-error").textContent = "";
    $("speedtest-dialog").showModal();
  }

  function closeServerScopedDialogs() {
    const sDlg = $("server-dialog");
    if (sDlg?.open && $("srv-mode").value === "edit") {
      sDlg.close();
      $("server-form").reset();
      $("srv-id").value = "";
      $("server-form-error").textContent = "";
    }
    const eDlg = $("enroll-dialog");
    if (eDlg?.open) eDlg.close();
    clearEnrollDialog();
    const stDlg = $("speedtest-dialog");
    if (stDlg?.open) stDlg.close();
    clearSpeedtestDialog();
  }

  function clearAllDialogs() {
    for (const id of ["server-dialog", "enroll-dialog", "speedtest-dialog"]) {
      const dlg = $(id);
      if (dlg?.open) dlg.close();
    }
    $("server-form").reset();
    $("srv-id").value = "";
    $("server-form-error").textContent = "";
    clearSpeedtestDialog();
    clearEnrollDialog();
  }

  function openEnrollDialog(data) {
    $("enroll-server-id").value = data.id || "";
    $("enroll-token").value = data.enrollment_token || "";
    $("enroll-command").value = data.install_command || "";
    $("enroll-quick").hidden = !data.install_command;
    $("enroll-hint").textContent = data.install_command
      ? "10 分钟内有效，截止 " + formatDateTime(data.install_expires_at) + "。"
      : "请将 PERSONAL_HUB_AGENT_ORIGIN 设为私有 IPv4 的 HTTP 地址或独立公网 HTTPS 地址，然后重启服务。";
    $("enroll-status").textContent = "";
    $("enroll-dialog").showModal();
  }

  function bindDialogControls({ onSubmitServer, onConfirmSpeedtest }) {
    const sDlg = $("server-dialog");
    const submit = $("server-dialog-submit");
    $("server-dialog-close").onclick = () => sDlg.close();
    $("server-dialog-cancel").onclick = () => sDlg.close();
    $("server-form").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (submit.disabled) return;
      submit.disabled = true;
      const version = serverDialogVersion;
      const errEl = $("server-form-error");
      errEl.textContent = "";
      try {
        const result = await onSubmitServer(readServerForm());
        if (!sDlg.open || version !== serverDialogVersion) return;
        sDlg.close();
        if (result?.enroll) openEnrollDialog(result.enroll);
      } catch (err) {
        if (sDlg.open && version === serverDialogVersion) errEl.textContent = err.message || "保存失败";
      } finally {
        submit.disabled = false;
      }
    }, { signal });

    const eDlg = $("enroll-dialog");
    const closeEnroll = () => {
      clearEnrollDialog();
      eDlg.close();
    };
    eDlg.addEventListener("cancel", clearEnrollDialog, { signal });
    $("enroll-dialog-close").onclick = closeEnroll;
    $("enroll-dialog-done").onclick = closeEnroll;
    $("enroll-copy-cmd").onclick = async () => {
      try {
        await navigator.clipboard.writeText($("enroll-command").value);
        if (!eDlg.open || signal.aborted) return;
        $("enroll-status").textContent = "已复制安装命令。";
      } catch {
        if (!eDlg.open || signal.aborted) return;
        $("enroll-command").select();
        $("enroll-status").textContent = "请手动复制。";
      }
    };
    $("enroll-copy-token").onclick = async () => {
      try {
        await navigator.clipboard.writeText($("enroll-token").value);
        if (!eDlg.open || signal.aborted) return;
        $("enroll-status").textContent = "已复制令牌。";
      } catch {
        if (!eDlg.open || signal.aborted) return;
        $("enroll-token").select();
        $("enroll-status").textContent = "请手动复制。";
      }
    };

    const stDlg = $("speedtest-dialog");
    stDlg.addEventListener("close", clearSpeedtestDialog, { signal });
    $("speedtest-dialog-close").onclick = () => stDlg.close();
    $("speedtest-cancel").onclick = () => stDlg.close();
    const confirmSpeedtest = $("speedtest-confirm");
    confirmSpeedtest.onclick = async () => {
      if (confirmSpeedtest.disabled) return;
      confirmSpeedtest.disabled = true;
      const version = speedtestDialogVersion;
      const errEl = $("speedtest-error");
      errEl.textContent = "";
      try {
        const serverId = $("speedtest-server-id").value;
        if (!serverId) {
          errEl.textContent = "目标服务器已变更，请重新打开测速弹窗。";
          return;
        }
        const preset = $("speedtest-preset").value;
        await onConfirmSpeedtest(preset, serverId, () => {
          if (stDlg.open && version === speedtestDialogVersion) stDlg.close();
        });
      } catch (err) {
        if (stDlg.open && version === speedtestDialogVersion) errEl.textContent = err.message || "触发失败";
      } finally {
        confirmSpeedtest.disabled = false;
      }
    };
  }
  return { openServerDialog, openSpeedtestDialog, openEnrollDialog, bindDialogControls, clearAllDialogs, closeServerScopedDialogs };
}
