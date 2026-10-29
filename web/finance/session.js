// Sole page lifecycle, unresolved-write queue and cross-form write lock.
import { $ } from "/assets/shared/dom.js";
import { applyChanges } from "/assets/shared/sync.js";
import { failure, status, show, safe, on } from "./ui.js";
export function createFinanceSession({ reset, lockFeatures, refresh, getEditor }) {
  const io = { session: null, pending: null, busy: false, epoch: 0, reference: null, refresh };
  function lock() {
    document
      .querySelectorAll("[data-write]")
      .forEach((n) => (n.disabled = !io.session || io.session.baseline || io.busy || !!io.pending));
    for (const id of ["refresh", "connect"])
      $(id).disabled = io.busy || !!io.pending || (!io.session && id !== "connect");
    $("pending").hidden = !io.pending;
    $("retry").disabled = io.busy || !io.session;
    $("baseline").hidden = !io.session?.baseline;
    $("baseline").disabled = io.busy || !!io.pending;
    lockFeatures();
  }
  function disconnect() {
    io.epoch++;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.reference = null;
    $("credential").value = "";
    reset();
    lock();
    status("已退出连接，内存凭据和未确认请求已清除。");
  }
  async function api(path, method = "GET", body, discovery = false) {
    const own = io.session;
    if (!own) throw failure("cancelled");
    const headers = { Authorization: own.authorization };
    if (!discovery) {
      headers["X-Personal-Hub-Generation"] = own.generation;
      headers["X-Personal-Hub-Sync-Protocol"] = "8";
    }
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let response, data;
    try {
      response = await fetch(path, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        credentials: "omit",
        mode: "same-origin",
        redirect: "error",
        cache: "no-store",
        signal: own.controller.signal,
      });
      data = await response.json();
    } catch (_) {
      if (own !== io.session) throw failure("cancelled");
      throw failure("network");
    }
    if (own !== io.session) throw failure("cancelled");
    if (!response.ok) {
      const e = failure(data.error, response.status);
      if (
        ["unauthorized", "sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(
          e.code,
        )
      ) {
        io.disconnect();
        status(e.message, true);
      }
      if (e.code === "baseline_required" && io.session) io.session.baseline = true;
      throw e;
    }
    return data;
  }
  async function connect() {
    const file = $("credential").files[0];
    if (!file) return;
    io.disconnect();
    const ticket = io.epoch;
    if (file.size > 1024) throw new Error("凭据文件过大。");
    const text = await file.text();
    if (ticket !== io.epoch) return;
    const match = /^Authorization: (Bearer phub1\.[A-Za-z0-9_-]{1,64}\.[0-9a-f]{64})\r?\n?$/.exec(
      text,
    );
    if (!match) throw new Error("请选择本机 device add 生成的凭据文件。");
    io.session = {
      authorization: match[1],
      controller: new AbortController(),
      generation: null,
      baseline: true,
      state: new Map(),
    };
    const own = io.session;
    try {
      const me = await io.api("/devices/me", "GET", undefined, true);
      if (me.sync_protocol !== 8) throw failure("sync_protocol_upgrade_required");
      io.session.generation = me.sync_generation;
      io.session.baseline = me.baseline_required;
      safe(me.acknowledged_cursor);
      $("credential").value = "";
      await io.refresh();
      if (io.session?.baseline) status("恢复后的新设备须先应用并确认完整基线。");
    } catch (e) {
      if (io.session === own) io.disconnect();
      throw e;
    }
  }
  async function baseline() {
    if (!io.session || io.pending || io.busy) return;
    io.busy = true;
    io.lock();
    const own = io.session;
    try {
      let cursor = 0;
      own.state.clear();
      while (true) {
        const page = await io.api("/sync/changes?after=" + cursor + "&limit=200");
        applyChanges(page, own.state, safe, (code) => failure(code));
        safe(page.next_cursor);
        await io.api("/sync/ack", "POST", { cursor: page.next_cursor });
        cursor = page.next_cursor;
        if (!page.has_more) break;
      }
      own.baseline = false;
      status("全部类型基线已应用并确认。");
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  }
  async function submit(operation) {
    const editing = getEditor().current;
    if (!editing || io.pending || io.busy || io.session?.baseline) return;
    const request = {
      request_id: crypto.randomUUID(),
      id:
        editing.mode === "bill-period"
          ? editing.period.id
          : editing.snapshot?.id || crypto.randomUUID(),
      base_version:
        editing.mode === "bill-period" ? editing.period.version : editing.snapshot?.version || 0,
      operation,
    };
    io.pending = {
      body: JSON.parse(JSON.stringify(request)),
      own: io.session,
      generation: io.session.generation,
    };
    lock();
    await sendPending();
  }
  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || !io.session || item.own !== io.session) return;
    if (item.generation !== io.session.generation) {
      disconnect();
      status(failure("sync_generation_mismatch").message, true);
      return;
    }
    io.busy = true;
    lock();
    const own = io.session;
    try {
      await api("/finance/commands", "POST", item.body);
      io.pending = null;
      getEditor().close();
      io.busy = false;
      await refresh();
      status("保存已确认。");
    } catch (e) {
      if (own !== io.session) return;
      if (e.status > 0 && e.status < 500) io.pending = null;
      show(e);
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }
  async function readView(action) {
    if (!io.session || io.busy || io.pending) return;
    const own = io.session;
    io.busy = true;
    lock();
    try {
      await action();
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }
  Object.assign(io, { api, lock, disconnect, submit, sendPending, readView });
  on("connect", "click", connect);
  on("logout", "click", disconnect);
  on("baseline", "click", baseline);
  on("retry", "click", sendPending);
  on("refresh", "click", refresh);
  window.addEventListener("pagehide", disconnect);
  return io;
}
