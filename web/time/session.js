// One page-owned lifecycle and write coordinator. Features never hold credentials or a queue.
import { $ } from "/assets/shared/dom.js";
import { applyChanges, validateLinks } from "/assets/shared/sync.js";
import { createAccess } from "/assets/shared/access.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { ApiFailure, safeInteger, message, messages, notice, showError, on } from "./ui.js";
export function createTimeSession({ reset, lockFeatures, refresh, conflict }) {
  const access = createAccess("time");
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
  function disconnect(text = "已退出登录。未确认操作仍保存在此浏览器，重新登录后可核对和原样重试。") {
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
    $("logout").hidden = true;
    $("login-form").hidden = false;
    for (const id of ["login-username","login-password"]) $(id).parentElement.hidden = false;
    $("connect").hidden = false;
    $("connection-label").textContent = "登录 Personal Hub";
    $("connection-help").textContent =
      "使用你的账号密码。未确认操作和冲突候选会保留。";
    lock();
    notice(text);
  }
  async function api(path, method = "GET", body, own = io.session, discovery = false) {
    if (!own || io.session !== own) throw new ApiFailure("cancelled");
    const headers = access.headers();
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
        credentials: "same-origin",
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
      failure.data = data;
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
  async function activate(saved) {
    const own = { generation: null, baseline: true, controller: new AbortController(), state: new Map(saved.snapshots) };
    io.session = own;
    const me = await io.api("/devices/me", "GET", undefined, own, true);
    if (me.sync_protocol !== 8) throw new ApiFailure("sync_protocol_upgrade_required");
    if (saved.generation && saved.generation !== me.sync_generation) throw new ApiFailure("sync_generation_mismatch");
    own.generation = me.sync_generation;
    own.baseline = me.baseline_required;
    own.cursor = saved.cursor;
    await access.save({ generation: own.generation });
    if (saved.pending) io.pending = { ...saved.pending, own, success: () => io.refresh() };
    $("logout").hidden = false;
    for (const id of ["login-username","login-password"]) $(id).parentElement.hidden = true;
    $("connect").hidden = true;
    own.clientId = me.device_id;
    $("connection-label").textContent = "已登录 Personal Hub";
    $("connection-help").textContent = "日程使用独立同步进度。账号登录状态可跨页面保持。";
    io.lock();
    if (!io.pending) await io.refresh();
    else notice("上次保存结果尚未确认，请先原样重试。", true);
  }
  async function connect(event) {
    event?.preventDefault();
    const password = $("login-password").value;
    $("login-password").value = "";
    try { await activate(await access.login($("login-username").value, password)); }
    catch (e) { io.disconnect(message(e)); showError(e); }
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
    await access.save({ pending: { path, method, body: structuredClone(body), generation: io.session.generation } });
    io.lock();
    return io.sendPending();
  }
  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || io.session !== item.own) return;
    await access.save({ pending: { path: item.path, method: item.method, body: structuredClone(item.body), generation: item.generation } });
    if (item.generation !== io.session.generation) {
      io.disconnect(messages.sync_generation_mismatch);
      return;
    }
    io.busy = true;
    io.lock();
    try {
      const result = await io.api(item.path, item.method, item.body, item.own);
      if (result.sequence !== undefined) safeInteger(result.sequence);
      await access.save({ pending: null });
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
      return result;
    } catch (e) {
      if (io.session !== item.own) return;
      if (e.status >= 400 && e.status < 500 && ![401,408,429].includes(e.status)) {
        await access.save({ pending: null });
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
      cursor = own.cursor || 0;
      if (me.acknowledged_cursor > cursor) throw new Error("服务端进度领先本地状态；请恢复原状态或明确重新接入。");
      safeInteger(cursor);
      notice("正在读取并确认所有类型的恢复基线…");
      while (true) {
        const page = await io.api(
          "/sync/changes?after=" + cursor + "&limit=200",
          "GET",
          undefined,
          own,
        );
        applyChanges(page, own.state, safeInteger, (code) => new ApiFailure(code), cursor);
        safeInteger(page.next_cursor);
        await access.save({ cursor: page.next_cursor, snapshots: [...own.state] });
        await io.api("/sync/ack", "POST", { cursor: page.next_cursor }, own);
        cursor = page.next_cursor;
        own.cursor = cursor;
        if (!page.has_more) break;
      }
      validateLinks(own.state);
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
  on("login-form", "submit", connect);
  on("retained-export", "click", async () => { try { await access.exportRetained(); } catch(e) { showError(e); } });
  on("reconnect", "click", async () => { if (!confirm("将保留旧上下文和未确认操作供核对，再建立独立的新同步上下文。旧操作不会在新身份下重发。继续重新接入？")) return; try { io.disconnect(); await activate(await access.reconnect()); } catch(e) { showError(e); } });
  on("logout", "click", async () => { try { await access.logout(); disconnect(); } catch (e) { showError(e); } });
  on("baseline", "click", rebuild);
  on("retry", "click", sendPending);
  window.addEventListener("pagehide", () => disconnect());
  setTimeout(async () => { mountConflicts(io); try { await activate(await access.restore()); } catch (e) { io.disconnect(); if (e.status !== 401) showError(e); } }, 0);
  return io;
}
