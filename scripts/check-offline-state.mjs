// Representative local-state invariants; no browser, server, user profile or external dependency.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Script, createContext } from "node:vm";
import { pathToFileURL } from "node:url";
import { webcrypto } from "node:crypto";

const syntheticKey = "phubk2_" + "01".repeat(32);
const clone = (value) => structuredClone(value);
const plain = (value) => JSON.parse(JSON.stringify(value));
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
const failure = (code, status = 0) => Object.assign(new Error(code), { code, status });
const generation = "a".repeat(64), client = { id: "test-client", secret: "b".repeat(64) };
const initial = () => ({ format: 2, client, generation, cursor: 0, snapshots: [], pending: null,
  drafts: [], views: [], localAccess: true, invalidReason: null, baselinePending: false, syncedAt: "2026-11-10T01:00:00.000Z" });

function surface() {
  const handlers = new Map();
  return {
    addEventListener(name, fn) { if (!handlers.has(name)) handlers.set(name, []); handlers.get(name).push(fn); },
    dispatchEvent(event) { for (const fn of handlers.get(event.type) || []) fn(event); return true; },
    location: { reload() {} },
  };
}
function element(tag) {
  return { tag, dataset: {}, children: [], classList: { toggle() {} },
    setAttribute() {}, append(...children) { this.children.push(...children); },
    insertBefore(child) { this.children.push(child); }, replaceChildren(...children) { this.children = children; },
    querySelector() { return null; }, scrollIntoView() {}, addEventListener() {} };
}
function fakeDatabase(seed) {
  const values = new Map([["test", clone(seed)]]);
  const database = {
    createObjectStore() {},
    transaction() {
      const operations = [], tx = {
        objectStore: () => ({
          get(key) { const request = {}; operations.push(() => { request.result = clone(values.get(key)); request.onsuccess?.(); }); return request; },
          getAllKeys() { const request = {}; operations.push(() => { request.result = [...values.keys()]; request.onsuccess?.(); }); return request; },
          getAll() { const request = {}; operations.push(() => { request.result = clone([...values.values()]); request.onsuccess?.(); }); return request; },
          delete(key) { operations.push(() => values.delete(key)); },
          put(value, key) { const copied = clone(value); operations.push(() => values.set(key, copied)); },
        }),
      };
      setTimeout(() => { for (const operation of operations) operation(); tx.oncomplete?.(); }, 1);
      return tx;
    },
  };
  const prefs = new Map();
  return { values, localStorage: {
    getItem: (key) => prefs.get(key) ?? null,
    setItem: (key, value) => prefs.set(key, value),
    removeItem: (key) => prefs.delete(key),
  }, indexedDB: { open() {
    const request = { result: database };
    queueMicrotask(() => request.onsuccess()); return request;
  } } };
}
async function module(name, names, dependencies = {}) {
  const source = await readFile(new URL("../web/shared/" + name + ".js", import.meta.url), "utf8");
  const context = createContext({ structuredClone, TextEncoder, URL, AbortController, setTimeout, clearTimeout,
    crypto: webcrypto, CustomEvent: class { constructor(type) { this.type = type; } }, ...dependencies });
  // Static imports may span several lines after formatting.
  new Script(source.replace(/^import\s+(?:[^;]*?\s+from\s+)?["'][^"'\r\n]+["'];[ \t]*\r?$/gm, "").replace(/^export /gm, "") +
    "\nglobalThis.exports = {" + names.join(",") + "};", { filename: name + ".js" }).runInContext(context);
  return context.exports;
}

async function localRuntime(seed = initial(), options = {}) {
  const window = surface(), database = options.database || fakeDatabase(seed), area = options.area || "test";
  if (!database.values.has(area)) database.values.set(area, clone(seed));
  const body = element("body"), document = { ...surface(), body, head: element("head"), visibilityState: "visible",
    createElement: element, querySelector: (query) => query === "main" ? body : null };
  let releases = 0;
  const env = { window, document, location: { origin: "https://offline.example" }, ...database,
    navigator: options.navigator || { locks: { request: async (_name, options, run) => {
      const result = await (typeof options === "function" ? options : run)({}); releases++; return result;
    } } }, BroadcastChannel: options.BroadcastChannel };
  env.fetch = async () => { throw new Error("offline"); };
  const offline = await module("offline", ["cacheableView", "cachedView", "rememberView", "isNetworkFailure", "offlineChanged"], env);
  const requests = await module("requests", ["requestJSON", "createBinaryApi", "createPendingWrites", "validVersionReceipt", "writeResultUnknown"], { ...env, ...offline,
    fetch: (...args) => env.fetch(...args) });
  const hubKey = await module("hub-key", ["deriveLoginKeys"]);
  const accessModule = await module("access", ["createAccess"], { ...env, ...offline, ...requests, ...hubKey,
    readPreference: (_, fallback) => fallback, saveDisplayZone() {}, registerOfflineShell() {} });
  const access = accessModule.createAccess(area); await access.load();
  const own = { clientId: client.id, generation, cursor: 0, state: new Map(), controller: new AbortController(), baseline: false, syncIncomplete: false, offline: false };
  const io = { access, session: own, pending: null, busy: false, accessing: false, lock() {} };
  const draftsModule = await module("drafts", ["createDraftManager"], { ...env, ...requests, localTimestamp: String,
    node: (tag, text, className) => Object.assign(element(tag), { textContent: text, className }) });
  return { env, io, access, offline, requests, draftsModule, get releases() { return releases; } };
}

async function checkFinanceEditor() {
  const controls = new Map();
  const $ = (id) => {
    if (!controls.has(id)) controls.set(id, element("input"));
    return controls.get(id);
  };
  const { createEditor } = await module("../finance/editor", ["createEditor"], { $ });
  const io = { session: {}, lock() {} }, editor = createEditor({ io });
  const remove = { textContent: "删除" }, end = { textContent: "结束计划" };
  assert.equal(editor.confirmAction(remove, "确认删除"), false);
  assert.equal(editor.confirmAction(end, "确认结束"), false);
  assert.equal(remove.textContent, "删除");
  editor.changed();
  assert.equal(end.textContent, "结束计划");
  assert.equal(editor.confirmAction(end, "确认结束"), false);
  assert.equal(editor.confirmAction(end, "确认结束"), true);

  // Closing during a read must invalidate its result without unlocking the next read.
  $("editor").close = () => {};
  let releaseOld, releaseNext, applied = false;
  const old = editor.read(async (check) => {
    await new Promise((resolve) => { releaseOld = resolve; });
    check();
    applied = true;
  });
  editor.close();
  const next = editor.read(() => new Promise((resolve) => { releaseNext = resolve; }));
  releaseOld();
  await old;
  assert.equal(applied, false);
  assert.equal(io.preparing, true);
  releaseNext();
  await next;
  assert.equal(io.preparing, false);

  const { createTransactions } = await module("../finance/transactions", ["createTransactions"], { $ });
  const transactions = createTransactions({ editor: { current: { mode: "transaction" } } });
  $("from-amount").value = "12.12345678";
  $("to-amount").value = "7";
  $("budget-flag").checked = true;
  $("kind").value = "income";
  const income = transactions.operation().data;
  assert.equal(income.from, null);
  assert.equal(income.to.amount, "7");
  assert.equal(income.included_in_budget, false);
  $("kind").value = "expense";
  const expense = transactions.operation().data;
  assert.equal(expense.to, null);
  assert.equal(expense.from.amount, "12.12345678");
}

export async function checkOfflineState() {
  await checkFinanceEditor();
  // Whole-state read/modify/write calls must compose, even before the first transaction completes.
  const serial = await localRuntime();
  const receiptHelpers = { validVersionReceipt: serial.requests.validVersionReceipt };
  const { timeOffline, timeSync, validTimeReceipt } = await module("../time/snapshot",
    ["timeOffline", "timeSync", "validTimeReceipt"], receiptHelpers);
  const { validMailReceipt } = await module("../mail/snapshot", ["validMailReceipt"], receiptHelpers);
  const { financeOffline, historyDirectory } = await module("../finance/snapshot", ["financeOffline", "historyDirectory"], receiptHelpers);
  const ledger = { cursor: 5, syncIncomplete: false, state: new Map([
    ["finance:a", { kind: "account", id: "a" }],
    ["finance:t", { kind: "transaction", data: { category: "餐饮" } }],
    ["finance:old", { kind: "transaction", deleted: true }],
    ["mail:m", { kind: "account", id: "m" }],
  ]) };
  const directory = historyDirectory(ledger, 5);
  assert.deepEqual(Array.from(directory.accounts, (a) => a.id), ["a"]);
  assert.deepEqual([...directory.categories], ["餐饮"]);
  assert.equal(historyDirectory(ledger, 6), null);
  assert.equal(historyDirectory({ ...ledger, syncIncomplete: true }, 5), null);
  await Promise.all([
    serial.access.save({ cursor: 1, snapshots: [["todo:t", { id: "t", version: 1 }]] }, client.id),
    serial.access.updateState((saved) => ({ ...saved, drafts: [...saved.drafts, { id: "kept" }] }), client.id),
    serial.access.save({ pending: { path: "/todos/t", method: "PUT", body: {}, generation } }, client.id),
  ]);
  let saved = await serial.access.load();
  assert.equal(saved.cursor, 1); assert.equal(saved.drafts[0].id, "kept"); assert.equal(saved.pending.path, "/todos/t");
  const finishing = serial.access.save({ pending: null }, client.id);
  let warned = false;
  serial.env.window.dispatchEvent({ type: "beforeunload", preventDefault() { warned = true; } }); assert(warned);
  serial.env.window.dispatchEvent({ type: "pagehide" }); assert.equal(serial.releases, 0);
  await finishing; await tick(); assert.equal(serial.releases, 1);
  assert.equal(serial.env.values.get("test").pending, null);
  await assert.rejects(serial.access.save({ cursor: 99 }), (error) => error.code === "cancelled");

  // Returning A -> B -> A must save A; separate edits preserve each original snapshot and exact raw time.
  const state = await localRuntime(), { io, access } = state;
  const manager = state.draftsModule.createDraftManager({ io, area: "test" });
  let form = { id: "draft-a", entityId: "todo-a", snapshot: { id: "todo-a", version: 3 },
    form: { title: "A", checked: false, instant: "2026-11-10T12:00:00.123456789Z" } };
  manager.register("todo", { capture: () => form, restore: async (record) => {
    form = clone(record); manager.begin("todo"); manager.autoSave("todo");
  }, label: "测试待办" });
  manager.begin("todo"); manager.autoSave("todo"); await manager.flush();
  assert.equal((await manager.list()).length, 0, "Opening an unchanged form creates no draft");
  form.form.title = "B"; manager.autoSave("todo"); form.form.title = "A"; manager.autoSave("todo");
  await manager.flush(); saved = await access.load();
  assert.equal(saved.drafts[0].form.title, "A"); assert.equal(saved.drafts[0].revision, 2);
  const first = await manager.saveCurrent("todo"); manager.autoSave("todo"); await manager.flush();
  assert.equal((await manager.list())[0].revision, first.revision, "Close after explicit save does not recreate the draft");
  form = { id: "draft-b", entityId: "todo-b", snapshot: { id: "todo-b", version: 7 }, form: { title: "second", checked: true } };
  manager.begin("todo"); await manager.saveCurrent("todo");
  await manager.restore("draft-a");
  assert.equal(form.snapshot.version, 3); assert.equal(form.form.instant, "2026-11-10T12:00:00.123456789Z");
  assert.equal((await manager.list()).length, 2);
  const beforeRestore = (await manager.list()).find((record) => record.id === "draft-a").revision;
  manager.autoSave("todo"); await manager.flush();
  assert.equal((await manager.list()).find((record) => record.id === "draft-a").revision, beforeRestore);
  io.session = { ...io.session, generation: "c".repeat(64) };
  assert.equal((await manager.list()).length, 0);
  await assert.rejects(manager.saveCurrent("todo"), /世代/); io.session = { ...io.session, generation };

  // A failed send keeps one frozen request. Confirmation removes only its exact draft revision.
  const pending = await localRuntime(), pio = pending.io;
  await pending.access.save({ drafts: [{ id: "draft-p", revision: 1 }] });
  let confirmed = 0, synchronized;
  const refreshSyncs = [];
  pio.refresh = ({ sync }) => { refreshSyncs.push(sync); };
  pio.api = async () => { throw failure("network"); };
  pio.sync = () => new Promise((resolve) => { synchronized = resolve; });
  Object.assign(pio, pending.requests.createPendingWrites(pio, pending.access, {
    failure, validReceipt: validTimeReceipt, canCommit: () => true,
    confirmed: async (_result, _item, refreshViews) => {
      assert.equal(pio.busy, false); confirmed++; await refreshViews();
    },
    rejected() {}, show() {}, disconnect() {},
  }));
  const body = { id: "todo-p", base_version: 3, request_id: "request-p", title: "original" };
  await pio.commit("/todos/todo-p", "PUT", body, undefined, { draftId: "draft-p", draftRevision: 1 });
  assert.equal(pending.requests.writeResultUnknown(pio), true, "Only a settled attempt without a receipt is unknown");
  body.title = "later";
  assert.equal((await pending.access.load()).pending.body.title, "original");
  await pending.access.save({ drafts: [{ id: "draft-p", revision: 2 }] });
  const frozen = clone(pio.pending.body);
  pio.api = async (_path, _method, sent) => {
    assert.deepEqual(plain(sent), plain(frozen)); return { todo: { id: "todo-p", version: 4 }, sequence: 1 };
  };
  const retry = pio.sendPending();
  assert.equal(pending.requests.writeResultUnknown(pio), false, "An active retry reports progress");
  const syncDeadline = performance.now() + 2_000;
  while (!synchronized && performance.now() < syncDeadline) await tick();
  assert.equal(typeof synchronized, "function", "Pending write retry did not reach confirmation sync");
  assert.equal(pio.busy, true, "Editor remains locked while confirmation sync runs");
  synchronized(); await retry;
  assert.equal(confirmed, 1); assert.equal((await pending.access.load()).pending, null);
  assert.equal((await pending.access.load()).drafts[0].revision, 2);
  pio.sync = async () => { throw failure("network"); };
  await pio.commit("/todos/todo-p", "PUT", frozen, undefined, { draftId: "draft-p", draftRevision: 2 });
  assert.equal((await pending.access.load()).drafts.length, 0);
  assert.deepEqual(refreshSyncs, [false, true], "Only a failed confirmation sync keeps the refresh recovery path");

  // A truncated successful mail response must retain the frozen request and draft.
  // The exact same request can be acknowledged only by a complete snapshot.
  const mailPending = await localRuntime(), mio = mailPending.io;
  await mailPending.access.save({ drafts: [{ id: "mail-local", revision: 1 }] });
  let mailConfirmed = 0, mailSynced = 0;
  const mailBody = { request_id: "mail-provision", base_version: 1, address: "owner@example.test" };
  const account = { id: "mail-account", kind: "account", version: 2, deleted: false, data: {
    provider: "hosted", config_id: "hosted", label: "isolated", enabled: true, status: "ready", last_sync_at: null,
    remote_id: "owner@example.test", address: "owner@example.test", error: null,
  } };
  mio.api = async () => ({ sequence: 7, mail: { ...account, data: {} } });
  mio.sync = async () => { mailSynced++; };
  Object.assign(mio, mailPending.requests.createPendingWrites(mio, mailPending.access, {
    failure, validReceipt: validMailReceipt, canCommit: () => true, confirmed: async () => { mailConfirmed++; },
    rejected() { throw new Error("An invalid success is not a definitive rejection"); }, show() {}, disconnect() {},
  }));
  await mio.commit("/mail/accounts/mail-account/hosted/provision", "POST", mailBody, undefined,
    { draftId: "mail-local", draftRevision: 1 });
  assert.deepEqual(plain((await mailPending.access.load()).pending.body), mailBody);
  assert.equal((await mailPending.access.load()).drafts.length, 1);
  assert.equal(mailConfirmed, 0); assert.equal(mailSynced, 0);
  // A later recovery gate cannot retroactively reject this earlier unknown write.
  for (const code of ["sync_protocol_upgrade_required", "module_sync_protocol_upgrade_required",
    "sync_generation_mismatch", "client_context_unavailable", "baseline_required", "conflict_generation_mismatch"]) {
    mio.api = async () => { throw Object.assign(failure(code, 409), { data: { error: code } }); };
    await mio.sendPending();
    assert.deepEqual(plain((await mailPending.access.load()).pending.body), mailBody);
    assert.equal((await mailPending.access.load()).drafts.length, 1);
    assert.equal(mailConfirmed, 0); assert.equal(mailSynced, 0);
  }
  for (const status of [400, 409, 422]) {
    mio.api = async () => { throw failure("invalid_response", status); };
    await mio.sendPending();
    assert.deepEqual(plain((await mailPending.access.load()).pending.body), mailBody);
  }
  mio.api = async (_path, _method, sent) => {
    assert.deepEqual(plain(sent), mailBody); return { sequence: 7, mail: account };
  };
  await mio.sendPending();
  assert.equal(mailConfirmed, 1); assert.equal(mailSynced, 1);
  assert.equal((await mailPending.access.load()).pending, null);
  assert.equal((await mailPending.access.load()).drafts.length, 0);

  // A structured definitive address conflict still releases its new request slot.
  const rejectedMail = await localRuntime(), rio = rejectedMail.io;
  let rejectedCount = 0;
  rio.api = async () => { throw Object.assign(failure("mail_hosted_address_in_use", 409),
    { data: { error: "mail_hosted_address_in_use" } }); };
  Object.assign(rio, rejectedMail.requests.createPendingWrites(rio, rejectedMail.access, {
    failure, validReceipt: validMailReceipt, canCommit: () => true,
    confirmed() { throw new Error("Rejected write cannot confirm"); },
    rejected() { rejectedCount++; }, show() {}, disconnect() {},
  }));
  await rio.commit("/mail/accounts/mail-account/hosted/provision", "POST", mailBody);
  assert.equal(rejectedCount, 1); assert.equal((await rejectedMail.access.load()).pending, null);

  // Concurrent refresh callers share one baseline pull and cannot apply the same cursor page twice.
  const syncing = await localRuntime();
  let pulls = 0;
  syncing.io.api = async (path) => {
    await tick();
    if (path === "/devices/me") return { sync_protocol: 16, device_id: client.id, sync_generation: generation,
      baseline_required: false, acknowledged_cursor: 0 };
    if (path.startsWith("/sync/changes")) { pulls++; return { changes: [], has_more: false, next_cursor: 0, high_watermark: 0 }; }
    throw new Error("unexpected endpoint");
  };
  const { activateSync, applyChanges, rebuildBaseline } = await module("sync", ["activateSync", "applyChanges", "rebuildBaseline"],
    { ...syncing.env, ...syncing.offline });
  const returning = await localRuntime();
  const checkedDevice = { sync_protocol: 16, device_id: client.id, sync_generation: generation,
    baseline_required: false, acknowledged_cursor: 0 };
  const returningCalls = [];
  returning.io.api = async (path) => {
    returningCalls.push(path);
    return { changes: [], has_more: false, next_cursor: 0, high_watermark: 0 };
  };
  const returningState = { ...await returning.access.load(), checkedDevice };
  const restored = await activateSync(returning.io, returning.access, returningState, () => {}, failure);
  assert.equal(restored.baseline, false);
  assert.deepEqual(returningCalls, ["/sync/changes?after=0&limit=200"], "Reuse the live discovery proof and still check changes");
  await assert.rejects(activateSync(returning.io, returning.access, {
    ...returningState, checkedDevice: { ...checkedDevice, sync_generation: "c".repeat(64) },
  }, () => {}, failure), (error) => error.code === "sync_generation_mismatch");
  assert.equal(returningCalls.length, 1, "A new generation cannot use a previous baseline");
  const current = { ...returningState, checkedDevice: { ...checkedDevice, high_watermark: 0 } };
  const unchanged = await activateSync(returning.io, returning.access, current, () => {}, failure);
  assert.equal(unchanged.baseline, false);
  assert.equal(returningCalls.length, 1, "Live discovery covers an unchanged, fully confirmed baseline");
  for (const changed of [
    { checkedDevice: { ...checkedDevice, high_watermark: 1 } },
    { pending: { path: "/finance/commands" } },
    { baselinePending: true },
  ]) {
    const before = returningCalls.length;
    returning.io.api = async (path) => {
      returningCalls.push(path);
      throw failure("test_pull");
    };
    await assert.rejects(activateSync(returning.io, returning.access, { ...current, ...changed }, () => {}, failure),
      (error) => error.code === "test_pull");
    assert.deepEqual(returningCalls.slice(before), ["/sync/changes?after=0&limit=200"]);
  }
  for (const type of ["constructor", ["todo"]]) {
    const change = { entity_type: type, sequence: 1, [type]: { id: "shape", version: 1, deleted: false } };
    assert.throws(() => applyChanges({ changes: [change], has_more: false }, new Map(), () => {}, failure, undefined, timeSync),
      (error) => error.code === "sync_protocol_upgrade_required");
  }
  const confirmedState = syncing.env.values.get("test");
  const firstSync = rebuildBaseline(syncing.io, syncing.access, syncing.io.session, () => {}, failure, timeSync);
  const secondSync = rebuildBaseline(syncing.io, syncing.access, syncing.io.session, () => {}, failure, timeSync);
  assert.equal(firstSync, secondSync); await Promise.all([firstSync, secondSync]);
  assert.equal(pulls, 1); assert.equal(syncing.io.session.syncing, false);
  assert.equal(syncing.env.values.get("test"), confirmedState, "A confirmed empty pull leaves IndexedDB unchanged");
  syncing.io.session.state.set("todo:never-opened", { id: "never-opened", version: 1, deleted: false, title: "synced" });
  syncing.io.api = async () => { throw failure("network"); };
  await assert.rejects(rebuildBaseline(syncing.io, syncing.access, syncing.io.session, () => {}, failure, timeSync),
    (error) => error.code === "network");
  assert.equal(syncing.io.session.syncIncomplete, false);
  const firstOfflineDetail = await syncing.offline.cachedView(syncing.access, syncing.io.session,
    "/todos/never-opened", "GET", undefined, failure, timeOffline);
  assert.equal(firstOfflineDetail.todo.title, "synced", "Failed refresh preserves the last complete snapshot, including unopened details");

  for (const receivedAck of [false, true]) {
    const retrying = await localRuntime();
    let serverCursor = 0, attempts = 0;
    const session = retrying.io.session;
    retrying.io.api = async (path, _method, body) => {
      if (path === "/devices/me") return { sync_protocol: 16, device_id: client.id,
        sync_generation: generation, baseline_required: false, acknowledged_cursor: serverCursor };
      if (path.startsWith("/sync/changes?after=0")) return { has_more: false, next_cursor: 1, high_watermark: 1,
        changes: [{ entity_type: "record", sequence: 1, record: { id: "persist-before-ack", version: 1, deleted: false, content: "saved" } }] };
      if (path.startsWith("/sync/changes?after=1"))
        return { changes: [], has_more: false, next_cursor: 1, high_watermark: 1 };
      if (path === "/sync/ack") {
        assert.equal(retrying.env.values.get("test").cursor, 1);
        assert.equal(retrying.env.values.get("test").snapshots[0][1].content, "saved");
        if (++attempts === 1) {
          if (receivedAck) serverCursor = body.cursor;
          throw failure("network");
        }
        serverCursor = body.cursor;
        return { acknowledged_cursor: serverCursor };
      }
      throw new Error("unexpected endpoint");
    };
    await assert.rejects(rebuildBaseline(retrying.io, retrying.access, session, () => {}, failure, timeSync),
      (error) => error.code === "network");
    const durable = retrying.env.values.get("test");
    await rebuildBaseline(retrying.io, retrying.access, session, () => {}, failure, timeSync);
    assert.equal(attempts, receivedAck ? 1 : 2, "Only an unreceived ACK needs resending");
    assert.equal(retrying.env.values.get("test"), durable, "Retry reuses the durable snapshot");
  }

  const binary = await localRuntime();
  let invalidated, disconnected = false;
  const download = binary.requests.createBinaryApi(binary.io, {
    assertAccess: async () => {}, headers: () => ({}),
    invalidateLocal: async (reason) => { invalidated = reason; },
  }, failure, () => { disconnected = true; }, "missing");
  binary.env.fetch = async () => Response.json({ error: "baseline_required" }, { status: 409 });
  await assert.rejects(download("/mail/blobs/fixture"), (error) => error.code === "baseline_required");
  assert(binary.io.session.baseline);
  binary.io.session.baseline = false;
  binary.env.fetch = async () => Response.json({ error: "sync_generation_mismatch" }, { status: 409 });
  await assert.rejects(download("/materials/blobs/fixture"), (error) => error.code === "sync_generation_mismatch");
  assert.equal(invalidated, "sync_generation_mismatch"); assert(disconnected);

  // Read cache is explicit and context-bound, and never treats an HTTP auth rejection as disconnection.
  const cached = await localRuntime();
  assert(!cached.offline.cacheableView("/auth/session", "GET", timeOffline));
  assert(!cached.offline.cacheableView("/sync/changes", "GET", timeOffline));
  assert(!cached.offline.cacheableView("/finance/commands", "POST", financeOffline));
  assert(cached.offline.cacheableView("/calendar/resolve-time", "POST", timeOffline));
  const cacheWrite = cached.offline.rememberView(cached.access, cached.io.session,
    "/todos", "GET", undefined, { todos: [] }, timeOffline, () => true);
  let cacheWarned = false;
  cached.env.window.dispatchEvent({ type: "beforeunload", preventDefault() { cacheWarned = true; } });
  assert(!cacheWarned, "View cache writes do not trigger a leave prompt");
  await cacheWrite;
  assert.equal(cached.env.values.get("test:view-cache").views.length, 1);
  assert.equal(cached.env.values.get("test").views.length, 0, "View caching leaves the snapshot record alone");
  const legacyBody = { id: "old-body", generation, version: 1, content: { text: "retained", html: "" }, bytes: 30 };
  const mailCache = await localRuntime({ ...initial(), mailDetails: [legacyBody] }, { area: "mail" });
  const ownMail = mailCache.io.session;
  const inline = mailCache.env.values.get("mail");
  assert.equal((await mailCache.access.loadCache("mailDetails", ownMail))[0].id, legacyBody.id);
  await mailCache.access.updateCache("mailDetails", ownMail, () => true, (entries) => [
    ...entries, { ...legacyBody, id: "new-body" },
  ]);
  assert.equal(mailCache.env.values.get("mail"), inline, "Body cache write leaves the snapshot record alone");
  assert.equal(mailCache.env.values.get("mail:mail-body-cache").mailDetails.length, 2);
  await mailCache.access.save({ syncedAt: "2026-11-29T00:00:00.000Z" }, client.id);
  assert.equal(Object.hasOwn(mailCache.env.values.get("mail"), "mailDetails"), false);
  assert.equal((await mailCache.access.loadCache("mailDetails", ownMail))[0].content.text, "retained");
  cached.io.session.state.set("finance:f", { id: "f", kind: "account", version: 2, deleted: false });
  const detail = await cached.offline.cachedView(cached.access, cached.io.session,
    "/finance/entries/f", "GET", undefined, failure, financeOffline);
  assert.equal(detail.finance.version, 2); assert.equal(detail.balances, undefined);
  cached.env.fetch = async () => new Response("not JSON", { status: 401 });
  await assert.rejects(cached.requests.requestJSON("/auth/session", { method: "GET" }, failure),
    (error) => error.code === "unauthorized" && error.status === 401);
  await assert.rejects(cached.access.restore(), (error) => error.status === 401);
  cached.env.fetch = async () => { throw new Error("offline"); };
  await assert.rejects(cached.access.restore(), (error) => error.code === "unauthorized");
  await assert.rejects(cached.access.assertAccess(), (error) => error.code === "unauthorized");
  cached.env.fetch = async () => new Response("not JSON", { status: 200 });
  await assert.rejects(cached.requests.requestJSON("/todos", { method: "GET" }, failure),
    (error) => error.code === "invalid_response" && error.status === 200);
  cached.env.fetch = async () => { throw new Error("offline"); };
  assert.equal((await cached.access.logout()).remotePending, true);
  assert.equal(cached.env.values.get("shared:access-gate").logoutPending, true);

  // Exit and pending owner-cookie revocation span modules, while generation errors stay local.
  const shared = { database: fakeDatabase(initial()) }, channels = new Set(), locks = new Map();
  shared.BroadcastChannel = class {
    constructor(name) { this.name = name; channels.add(this); }
    close() { channels.delete(this); }
    postMessage(data) {
      assert.deepEqual(plain(data), { type: "blocked" }, "Broadcasts carry no credentials or business data");
      for (const receiver of channels) if (receiver !== this && receiver.name === this.name)
        queueMicrotask(() => receiver.onmessage?.({ data: clone(data) }));
    }
  };
  shared.navigator = { locks: { request(name, options, run) {
    const action = typeof options === "function" ? options : run;
    if (options?.ifAvailable && locks.has(name)) return action(null);
    const task = (locks.get(name) || Promise.resolve()).then(() => action({}));
    const retained = task.catch(() => {}); locks.set(name, retained);
    retained.finally(() => { if (locks.get(name) === retained) locks.delete(name); }); return task;
  } } };
  const time = await localRuntime({ ...initial(), drafts: [{ id: "time-kept" }] }, { ...shared, area: "time" });
  const finance = await localRuntime({ ...initial(), drafts: [{ id: "finance-kept" }] }, { ...shared, area: "finance" });
  let disconnectedTime = 0, disconnectedFinance = 0;
  time.access.onBlocked(() => { disconnectedTime++; }); finance.access.onBlocked(() => { disconnectedFinance++; });
  assert.equal((await finance.access.logout()).remotePending, true);
  await tick(); assert(disconnectedTime > 0);
  await assert.rejects(time.access.restore(), (error) => error.code === "network");
  await assert.rejects(time.access.assertAccess(), (error) => error.code === "unauthorized");
  const calls = [];
  const connected = async (path, options) => {
    if (path === "/auth/login") {
      const login = JSON.parse(options.body);
      assert.deepEqual(Object.keys(login), ["auth_key"]);
      assert.match(login.auth_key, /^phuba1_[a-f0-9]{64}$/);
      assert(!options.body.includes(syntheticKey));
    }
    calls.push(path);
    const data = ["/auth/session", "/auth/login"].includes(path)
      ? { authenticated: true, csrf: "test-csrf", sync_protocol: 16, client,
        device: { device_id: client.id, sync_generation: generation, baseline_required: false, acknowledged_cursor: 0 } }
      : path === "/auth/client" ? { client } : {};
    return Response.json(data);
  };
  time.env.fetch = connected;
  await assert.rejects(time.access.restore(), (error) => error.code === "unauthorized");
  assert.deepEqual(calls, ["/auth/session", "/auth/logout"], "An existing cookie cannot bypass a blocked shared gate");
  const fresh = await localRuntime({ ...initial(), client: null, generation: null });
  fresh.env.fetch = connected;
  const loggedIn = await fresh.access.login(syntheticKey);
  assert.equal(loggedIn.saved.client.id, client.id);
  assert.equal(loggedIn.vaultKey, undefined);
  assert(!JSON.stringify([...fresh.env.values]).includes(syntheticKey));
  assert.equal(await fresh.access.takeVaultKey(), undefined);
  assert.deepEqual(calls.slice(2), ["/auth/login"], "First login already registered a client");
  assert.equal(shared.database.values.get("shared:access-gate").logoutPending, false);
  {
    const browser = { database: fakeDatabase(initial()) };
    const entry = await localRuntime(initial(), { ...browser, area: "entry" });
    entry.env.fetch = connected;
    await entry.access.login(syntheticKey);
    const openVault = async (fetch = connected) => {
      const tab = await localRuntime(initial(), { ...browser, area: "vault" });
      tab.env.fetch = fetch;
      await tab.access.restore();
      tab.io.session.state.set("vault:vault-header", {version: 1, data: { vault_id: "v", key_id: "k" }});
      return tab;
    };
    const first = await openVault(), second = await openVault();
    for (const tab of [first, second]) {
      const key = await tab.access.takeVaultKey(tab.io.session);
      assert.equal(key.extractable, false);
      assert.equal(key.algorithm.name, "PBKDF2");
    }
    const changed = await openVault(async () => Response.json({ authenticated: true, csrf: "different" }));
    assert.equal(await changed.access.takeVaultKey(changed.io.session), undefined);
    assert.equal(await first.access.takeVaultKey({ ...first.io.session, offline: true }), undefined);
    second.io.session.state.get("vault:vault-header").version++;
    assert.equal(await second.access.takeVaultKey(second.io.session), undefined);
    await first.access.lockVault();
    const reopened = await openVault();
    assert.equal(await reopened.access.takeVaultKey(reopened.io.session), undefined);
    await entry.access.login(syntheticKey);
    const rejected = await openVault(async (path, options) =>
      options.headers["X-Personal-Hub-Client"] ? new Response(null, { status: 401 }) : connected(path, options));
    assert.equal(await rejected.access.takeVaultKey(rejected.io.session), undefined);
    await entry.access.login(syntheticKey);
    await entry.access.logout();
    assert(!browser.database.values.has("shared:vault-grant"));
  }
  await time.access.invalidateLocal("sync_generation_mismatch");
  finance.env.fetch = connected; await finance.access.login(syntheticKey);
  await finance.access.assertAccess();
  assert.equal((await time.access.load()).invalidReason, "sync_generation_mismatch");
  time.env.fetch = async () => { throw new Error("offline"); };
  await assert.rejects(time.access.restore(), (error) => error.code === "network");
  await finance.access.assertAccess();
  assert.equal((await time.access.load()).drafts[0].id, "time-kept");
  assert.equal((await finance.access.load()).drafts[0].id, "finance-kept");
  const before401 = disconnectedFinance;
  await time.access.invalidateLocal("unauthorized"); await tick();
  assert(disconnectedFinance > before401);
  await assert.rejects(finance.access.assertAccess(), (error) => error.code === "unauthorized");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await checkOfflineState(); console.log("offline-state-check=passed");
}
