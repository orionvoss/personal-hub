// Sole page lifecycle, unresolved-write queue and cross-form write lock.
import { $ } from "/assets/shared/dom.js";
import { applyChanges, validateLinks } from "/assets/shared/sync.js";
import { createAccess } from "/assets/shared/access.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { failure, status, show, safe, on } from "./ui.js";
export function createFinanceSession({ reset, lockFeatures, refresh, getEditor }) {
  const access = createAccess("finance");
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
    $("login-form").hidden = false;
    for (const id of ["login-username","login-password"]) $(id).parentElement.hidden = false;
    $("connect").hidden = false;
    $("logout").hidden = true;
    reset();
    lock();
    status("已退出登录。未确认操作仍保留，重新登录后可核对和原样重试。");
  }
  async function api(path, method = "GET", body, discovery = false) {
    const own = io.session;
    if (!own) throw failure("cancelled");
    const headers = access.headers();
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
        credentials: "same-origin",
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
      e.data = data;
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
  async function activate(saved) {
    io.session = { controller: new AbortController(), generation: null, baseline: true, cursor: saved.cursor, state: new Map(saved.snapshots) };
    const me = await io.api("/devices/me", "GET", undefined, true);
    if (me.sync_protocol !== 8) throw failure("sync_protocol_upgrade_required");
    if (saved.generation && saved.generation !== me.sync_generation) throw failure("sync_generation_mismatch");
    io.session.generation = me.sync_generation;
    io.session.baseline = me.baseline_required;
    await access.save({ generation: me.sync_generation });
    if (saved.pending) io.pending = { ...saved.pending, own: io.session };
    for (const id of ["login-username","login-password"]) $(id).parentElement.hidden = true;
    $("connect").hidden = true;
    io.session.clientId = me.device_id;
    $("logout").hidden = false;
    io.lock();
    if (!io.pending) await io.refresh();
    else status("上次保存结果尚未确认，请先原样重试。", true);
  }
  async function connect(event) {
    event?.preventDefault();
    const password = $("login-password").value;
    $("login-password").value = "";
    try { await activate(await access.login($("login-username").value, password)); }
    catch (e) { io.disconnect(); show(e); }
  }
  async function baseline() {
    if (!io.session || io.pending || io.busy) return;
    io.busy = true;
    io.lock();
    const own = io.session;
    try {
      let cursor = own.cursor || 0;
      while (true) {
        const page = await io.api("/sync/changes?after=" + cursor + "&limit=200");
        applyChanges(page, own.state, safe, (code) => failure(code), cursor);
        safe(page.next_cursor);
        await access.save({ cursor: page.next_cursor, snapshots: [...own.state] });
        await io.api("/sync/ack", "POST", { cursor: page.next_cursor });
        cursor = page.next_cursor;
        own.cursor = cursor;
        if (!page.has_more) break;
      }
      validateLinks(own.state);
      const me=await io.api("/devices/me","GET",undefined,true);
      if(me.baseline_required)throw failure("baseline_required");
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
      path: "/finance/commands", method: "POST",
      body: JSON.parse(JSON.stringify(request)),
      own: io.session,
      generation: io.session.generation,
    };
    await access.save({ pending: { path: "/finance/commands", method: "POST", body: io.pending.body, generation: io.pending.generation } });
    lock();
    await sendPending();
  }
  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || !io.session || item.own !== io.session) return;
    await access.save({ pending: { path: item.path, method: item.method, body: structuredClone(item.body), generation: item.generation } });
    if (item.generation !== io.session.generation) {
      disconnect();
      status(failure("sync_generation_mismatch").message, true);
      return;
    }
    io.busy = true;
    lock();
    const own = io.session;
    try {
      const result = await api(item.path || "/finance/commands", item.method || "POST", item.body);
      await access.save({ pending: null });
      io.pending = null;
      getEditor().close();
      io.busy = false;
      await refresh();
      status("保存已确认。");
      return result;
    } catch (e) {
      if (own !== io.session) return;
      if (e.status > 0 && e.status < 500 && ![401,408,429].includes(e.status)) { await access.save({ pending: null }); io.pending = null; }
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
  async function commit(path, method, body) {
    if (!io.session || io.pending || io.busy || io.session.baseline) return;
    io.pending = { path, method, body: structuredClone(body), generation: io.session.generation, own: io.session };
    await access.save({ pending: { path, method, body: structuredClone(body), generation: io.session.generation } });
    io.lock(); return sendPending();
  }
  Object.assign(io, { api, lock, disconnect, submit, sendPending, readView, commit });
  on("login-form", "submit", connect);
  on("retained-export", "click", async () => { try { await access.exportRetained(); } catch(e) { show(e); } });
  on("reconnect", "click", async () => { if (!confirm("将保留旧上下文和未确认操作供核对，再建立独立的新同步上下文。旧操作不会在新身份下重发。继续重新接入？")) return; try { io.disconnect(); await activate(await access.reconnect()); } catch(e) { show(e); } });
  on("logout", "click", async () => { try { await access.logout(); disconnect(); } catch (e) { show(e); } });
  on("baseline", "click", baseline);
  on("retry", "click", sendPending);
  on("refresh", "click", refresh);
  window.addEventListener("pagehide", disconnect);
  setTimeout(async () => { mountConflicts(io); try { await activate(await access.restore()); } catch (e) { io.disconnect(); if (e.status !== 401) show(e); } }, 0);
  return io;
}
