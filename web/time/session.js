// One page-owned lifecycle and write coordinator. Features never hold credentials or a queue.
import { $ } from "/assets/shared/dom.js";
import { applyChanges } from "/assets/shared/sync.js";
import { ApiFailure, safeInteger, message, messages, notice, showError, on } from "./ui.js";
export function createTimeSession({ reset, lockFeatures, refresh, conflict }) {
  const io = {
    session: null,
    pending: null,
    busy: false,
    preparing: false,
    loading: false,
    serial: 0,
    loadSerial: 0,
    editSerial: 0,
    refresh,
  };
  function lock() {
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled =
        !io.session || io.session.baseline || io.busy || io.preparing || io.loading || !!io.pending;
    });
    $("retry-panel").hidden = !io.pending;
    $("retry").disabled = io.busy || !io.session;
    $("baseline").hidden = !io.session || !io.session.baseline;
    $("baseline").disabled = io.busy || io.preparing || io.loading || !!io.pending;
    lockFeatures();
  }
  function disconnect(text = "已退出连接。内存凭据、当前数据和未确认请求已清除。") {
    io.serial++;
    io.loadSerial++;
    io.editSerial++;
    io.preparing = false;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.loading = false;
    io.busy = false;
    reset();
    $("credential-file").value = "";
    $("logout").hidden = true;
    $("connection-label").textContent = "连接你的设备";
    $("connection-help").textContent =
      "选择本机 device add 生成的凭据文件。仅在此页面内存使用，关闭或退出即清除。";
    lock();
    notice(text);
  }
  async function api(path, method = "GET", body, own = io.session, discovery = false) {
    if (!own || io.session !== own) throw new ApiFailure("cancelled");
    const headers = { Authorization: own.authorization };
    if (!discovery) {
      headers["X-Personal-Hub-Generation"] = own.generation;
      headers["X-Personal-Hub-Sync-Protocol"] = "8";
    }
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let response;
    try {
      response = await fetch(path, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        cache: "no-store",
        credentials: "omit",
        redirect: "error",
        mode: "same-origin",
        signal: own.controller.signal,
      });
    } catch (_) {
      if (io.session !== own) throw new ApiFailure("cancelled");
      throw new ApiFailure("network");
    }
    if (io.session !== own) throw new ApiFailure("cancelled");
    let data;
    try {
      data = await response.json();
    } catch (_) {
      throw new ApiFailure("network");
    }
    if (!response.ok) {
      const failure = new ApiFailure(data.error, response.status);
      if (
        ["unauthorized", "sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(
          data.error,
        )
      )
        io.disconnect(message(failure));
      if (data.error === "baseline_required" && io.session) {
        io.session.baseline = true;
        io.lock();
      }
      throw failure;
    }
    return data;
  }
  async function connect() {
    const file = $("credential-file").files[0];
    if (!file) return;
    io.disconnect("正在验证设备…");
    const token = io.serial;
    if (file.size > 1024) throw new Error("凭据文件格式无效。");
    const text = await file.text();
    if (token !== io.serial) return;
    const match = /^Authorization: (Bearer phub1\.[A-Za-z0-9_-]{1,64}\.[0-9a-f]{64})\r?\n?$/.exec(
      text,
    );
    if (!match) throw new Error("凭据文件格式无效。请直接选择 device add 生成的文件。");
    const own = {
      authorization: match[1],
      generation: null,
      baseline: true,
      controller: new AbortController(),
      state: new Map(),
    };
    io.session = own;
    try {
      const me = await io.api("/devices/me", "GET", undefined, own, true);
      if (me.sync_protocol !== 8) throw new ApiFailure("sync_protocol_upgrade_required");
      safeInteger(me.acknowledged_cursor);
      own.generation = me.sync_generation;
      own.baseline = me.baseline_required;
      $("credential-file").value = "";
      $("logout").hidden = false;
      $("connection-label").textContent = "设备 " + me.device_id + " 已连接";
      $("connection-help").textContent =
        "凭据仅保存在本页内存。刷新页面需重新选择文件；退出会清除凭据。";
      io.lock();
      await io.refresh();
      if (own.baseline) notice("这是恢复后的新授权设备。请点“重建恢复基线”，完成后即可保存。");
    } catch (e) {
      if (io.session === own) io.disconnect(message(e));
      throw e;
    }
  }
  async function commit(path, method, body, success) {
    if (!io.session || io.session.baseline || io.pending || io.busy || io.preparing || io.loading)
      return;
    io.pending = {
      path,
      method,
      body: structuredClone(body),
      own: io.session,
      generation: io.session.generation,
      success,
    };
    io.lock();
    await io.sendPending();
  }
  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || io.session !== item.own) return;
    if (item.generation !== io.session.generation) {
      io.disconnect(messages.sync_generation_mismatch);
      return;
    }
    io.busy = true;
    io.lock();
    try {
      const result = await io.api(item.path, item.method, item.body, item.own);
      if (result.sequence !== undefined) safeInteger(result.sequence);
      io.pending = null;
      io.busy = false;
      io.lock();
      const refreshed = await item.success(result);
      notice(
        typeof refreshed === "string"
          ? refreshed
          : refreshed === false
            ? "已保存，但重新加载失败。请点击刷新数据。"
            : "已保存。",
        refreshed === false,
      );
    } catch (e) {
      if (io.session !== item.own) return;
      if (e.status >= 400 && e.status < 500) {
        io.pending = null;
        conflict(e, item);
      }
      io.busy = false;
      io.lock();
      showError(e);
    }
  }
  async function rebuild() {
    if (!io.session || io.busy) return;
    const own = io.session;
    io.busy = true;
    io.lock();
    let cursor = 0;
    try {
      const me = await io.api("/devices/me", "GET", undefined, own, true);
      if (me.sync_generation !== own.generation) throw new ApiFailure("sync_generation_mismatch");
      // Resume only this new device's confirmed baseline pages. The retained map
      // is for this online page, never an offline database or background queue.
      cursor = me.acknowledged_cursor;
      safeInteger(cursor);
      notice("正在读取并确认所有类型的恢复基线…");
      while (true) {
        const page = await io.api(
          "/sync/changes?after=" + cursor + "&limit=200",
          "GET",
          undefined,
          own,
        );
        applyChanges(page, own.state, safeInteger, (code) => new ApiFailure(code));
        safeInteger(page.next_cursor);
        await io.api("/sync/ack", "POST", { cursor: page.next_cursor }, own);
        cursor = page.next_cursor;
        if (!page.has_more) break;
      }
      const after = await io.api("/devices/me", "GET", undefined, own, true);
      own.baseline = after.baseline_required;
      if (own.baseline) throw new ApiFailure("baseline_required");
      await io.refresh();
      notice("恢复基线已重建，可继续保存新的日程。");
    } catch (e) {
      showError(e);
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  }
  Object.assign(io, { api, lock, disconnect, commit, sendPending });
  on("credential-file", "change", connect);
  on("logout", "click", () => disconnect());
  on("baseline", "click", rebuild);
  on("retry", "click", sendPending);
  window.addEventListener("pagehide", () => disconnect());
  return io;
}
