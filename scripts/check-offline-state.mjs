// Representative local-state invariants; no browser, server, user profile or external dependency.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Script, createContext } from "node:vm";
import { pathToFileURL } from "node:url";
import { hkdfSync, webcrypto } from "node:crypto";
const syntheticKey = "phubk2_" + "01".repeat(32);
const clone = (value) => structuredClone(value);
const plain = (value) => JSON.parse(JSON.stringify(value));
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
const failure = (code, status = 0) => Object.assign(new Error(code), { code, status });
const generation = "a".repeat(64), client = { id: "test-client", secret: "b".repeat(64) };
const initial = () => ({ format: 2, client, generation, cursor: 0, snapshots: [], pending: null,
  views: [], localAccess: true, invalidReason: null, syncedAt: "2026-11-10T01:00:00.000Z" });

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
          put(value, key) { const copied = clone(value); operations.push(() => values.set(key, copied)); },
        }),
      };
      setTimeout(() => { for (const operation of operations) operation(); tx.oncomplete?.(); }, 1);
      return tx;
    },
  };
  return { values, indexedDB: { open() {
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
  const hubKey = await module("hub-key", ["deriveLoginKey"]);
  const accessModule = await module("access", ["createAccess"], { ...env, ...offline, ...requests, ...hubKey,
    saveDisplayZone() {}, registerOfflineShell() {} });
  const access = accessModule.createAccess(area); await access.load();
  const own = { clientId: client.id, generation, cursor: 0, state: new Map(), controller: new AbortController(), offline: false };
  const io = { access, session: own, pending: null, busy: false, accessing: false, lock() {} };
  return { env, io, access, offline, requests, ...hubKey, get releases() { return releases; } };
}

async function checkDomains() {
  const {
    timeOffline,
    timeReferences,
    financeOffline,
    financeReferences,
    mailReferences,
  } = await module(
    "../domains",
    [
      "timeOffline",
      "timeReferences",
      "financeOffline",
      "financeReferences",
      "mailReferences",
    ],
    {
      URLSearchParams,
      createReferenceTools: () => ({}),
    },
  );
  assert.deepEqual(
    Array.from(timeReferences, (entry) => entry.kind),
    ["todo", "project", "event"],
  );
  assert.equal(timeReferences[0].href("todo-1"), "/calendar?open=todo&id=todo-1");
  assert.equal(timeReferences[1].href("proj-1"), "/calendar?open=project&id=proj-1");
  assert.equal(timeReferences[2].href("ev-1"), "/calendar?open=event&id=ev-1");
  assert.equal(timeReferences[0].cachedTitle({ title: "复盘" }), "复盘");
  assert.equal(timeReferences[1].cachedTitle({ data: { title: "年度计划" } }), "年度计划");
  assert.equal(
    timeOffline.isCacheable(new URL("https://offline.example/calendar/resolve-time"), "POST"),
    true,
  );
  assert.equal(
    timeOffline.isCacheable(new URL("https://offline.example/todos"), "GET"),
    true,
  );
  assert.equal(
    timeOffline.isCacheable(new URL("https://offline.example/auth/session"), "GET"),
    false,
  );
  assert.equal(
    timeOffline.isCacheable(new URL("https://offline.example/sync/changes"), "GET"),
    false,
  );
  const sampleSession = {
    state: new Map([
      ["todo:never-opened", { id: "never-opened", version: 4, deleted: false, title: "synced", completed: false }],
      ["todo_series:ts-1", { id: "ts-1", version: 1, deleted: false, data: { ended_on: null } }],
      ["todo:occ-1", { id: "occ-1", version: 1, deleted: false, source: { series_id: "ts-1" } }],
    ]),
  };
  assert.equal(
    timeOffline.readSnapshot(sampleSession, new URL("https://offline.example/todos/never-opened"), Symbol("deleted")).todo.title,
    "synced",
  );
  assert.equal(
    timeOffline.readSnapshot(sampleSession, new URL("https://offline.example/todo-series/ts-1"), Symbol("deleted")).rule_locked,
    true,
  );

  assert.equal(financeReferences.length, 1);
  assert.equal(financeReferences[0].href("tx-1"), "/finance?open=entry&id=tx-1");
  assert.equal(
    financeReferences[0].cachedTitle({ kind: "account", data: { name: "主卡" } }),
    "主卡",
  );
  assert.equal(
    financeReferences[0].cachedTitle({ kind: "budget", data: {} }),
    "月预算",
  );
  assert.equal(
    financeOffline.isCacheable(new URL("https://offline.example/finance/accounts"), "GET"),
    true,
  );
  assert.equal(
    financeOffline.isCacheable(new URL("https://offline.example/finance/commands"), "POST"),
    false,
  );
  assert.equal(mailReferences.length, 1);
  assert.equal(mailReferences[0].kind, "mail");
  assert.equal(mailReferences[0].href("msg-1"), "/mail?open=object&id=msg-1");
  assert.equal(
    mailReferences[0].cachedTitle({ kind: "message", data: { subject: "周报" } }),
    "周报",
  );
  assert.equal(
    mailReferences[0].cachedTitle({ kind: "folder", data: { display_name: "收件箱" } }),
    "收件箱",
  );
  assert.equal(
    mailReferences[0].cachedTitle({ kind: "account", data: { label: "工作邮箱" } }),
    "工作邮箱",
  );
  assert.equal(mailReferences[0].cachedTitle({ kind: "folder", data: {} }), "邮件文件夹");
  assert.equal(mailReferences[0].cachedTitle({ kind: "account", data: {} }), "邮箱");
  return { timeOffline, financeOffline, financeReferences, mailReferences };
}

async function checkCacheRecovery(activateModule, timeSync) {
  const db = fakeDatabase(initial());
  const { io, access } = await localRuntime(initial(), { database: db });
  let latest = 1, failures = 1, attempts = 0, notifications = 0;
  const save = access.save;
  access.save = async (...args) => {
    attempts++;
    if (failures > 0) { failures--; throw failure("storage_failed"); }
    return save(...args);
  };
  io.changesApplied = () => { notifications++; };
  io.api = async (path) => {
    const after = Number(new URL(path, "https://offline.example").searchParams.get("after"));
    assert.equal(after, io.session.cursor);
    const todo = { id: "t", version: latest, deleted: false, title: "task-" + latest, completed: false };
    return { scope: "time", changes: after === latest ? [] : [{ sequence: latest, entity_type: "todo", todo }],
      has_more: false, next_cursor: latest, high_watermark: latest };
  };
  const own = await activateModule(io, access, initial(), "time", timeSync, failure);
  await tick();
  const disk = () => db.values.get("test");
  const summary = () => ({ attempts, memory: own.cursor, title: own.state.get("todo:t").title,
    disk: disk().cursor, saved: disk().snapshots[0]?.[1].title ?? null });
  assert.deepEqual(summary(), { attempts: 1, memory: 1, title: "task-1", disk: 0, saved: null });
  assert.ok(own.cacheWarning);
  assert.equal(own.cachedAt, disk().syncedAt);
  assert.equal(own.offline, false);
  console.log("cache write failed", summary());
  await io.sync();
  console.log("unchanged retry", summary());
  assert.deepEqual(summary(), { attempts: 2, memory: 1, title: "task-1", disk: 1, saved: "task-1" });
  assert.ok(!own.cacheWarning);
  const reopened = await localRuntime(initial(), { database: db });
  const stored = await reopened.access.load();
  assert.equal(stored.cursor, 1);
  assert.equal(stored.syncedAt, own.cachedAt);
  assert.deepEqual(plain(stored.snapshots), plain([...own.state]));
  await io.sync();
  assert.equal(attempts, 2);
  assert.equal(notifications, 1);
  console.log("unchanged after recovery", summary());

  latest = 2;
  failures = 2;
  await io.sync();
  await io.sync();
  assert.deepEqual(summary(), { attempts: 4, memory: 2, title: "task-2", disk: 1, saved: "task-1" });
  const pending = { path: "/todos/t", method: "PATCH", body: { request_id: "retry" }, generation };
  await save({ pending }, client.id);
  latest = 3;
  await io.sync();
  assert.deepEqual(summary(), { attempts: 5, memory: 3, title: "task-3", disk: 3, saved: "task-3" });
  assert.deepEqual(plain(disk().pending), pending);
  assert.ok(!own.cacheWarning);
  assert.equal(notifications, 3);

  // A queued cache write must still belong to the active generation.
  const oldSnapshot = { cursor: 4, snapshots: [], syncedAt: own.cachedAt };
  await access.updateState({ ...initial(), generation: "c".repeat(64) });
  await assert.rejects(save(oldSnapshot, client.id, own), (e) => e.code === "cancelled");
  assert.equal(disk().cursor, 0);
}

export async function checkOfflineState() {
  const { timeOffline, financeOffline } = await checkDomains();
  // Whole-state read/modify/write calls must compose, even before the first transaction completes.
  const serial = await localRuntime();
  const receiptHelpers = { validVersionReceipt: serial.requests.validVersionReceipt };
  const timeSync = {
    entities: {
      todo(todo, safe) { safe(todo.version); },
    },
  };
  const validTimeReceipt = (item, data) => {
    const [, area, target] = item.path.split("/");
    const field = { projects: "project", todos: "todo", events: "event", "event-series": "series", "todo-series": "todo_series" }[area];
    return !!field && serial.requests.validVersionReceipt(data, field, item.body.id ?? target, item.body.base_version);
  };
  const validMailReceipt = (item, data) => {
    const isObject = (value) => value && typeof value === "object" && !Array.isArray(value);
    const hasExact = (value, keys) =>
      isObject(value) && Object.keys(value).sort().join("|") === keys.split(" ").sort().join("|");
    const sync = /^\/mail\/accounts\/([\w-]+)\/sync$/.exec(item.path);
    if (sync) {
      const saved = data?.sync;
      return (
        hasExact(saved, "account_id request_id started_at") &&
        saved.account_id === sync[1] &&
        saved.request_id === item.body.request_id &&
        Number.isSafeInteger(saved.started_at) &&
        saved.started_at > 0
      );
    }
    const mail = data?.mail;
    if (
      !hasExact(mail, "id kind version deleted data") ||
      typeof mail.id !== "string" ||
      !/^[\w-]{1,64}$/.test(mail.id) ||
      !Number.isSafeInteger(mail.version) ||
      mail.version < 1 ||
      typeof mail.deleted !== "boolean"
    ) {
      return false;
    }
    if (!mail.deleted) {
      const requiredKeys = {
        account: "provider config_id label enabled remote_id address status error last_sync_at",
        folder: "account_id remote_id parent_remote_id display_name remote_missing",
        message: "account_id remote_id folder_ids remote_revision subject from to cc reply_to received_at sent_at is_read is_draft remote_missing body raw mime attachments content_complete content_error local",
      }[mail.kind];
      if (!requiredKeys || !isObject(mail.data)) return false;
      const expectedKeys =
        mail.kind === "message"
          ? requiredKeys +
            (Object.hasOwn(mail.data, "thread_id") ? " thread_id" : "") +
            (Object.hasOwn(mail.data, "bcc") ? " bcc" : "")
          : requiredKeys;
      if (!hasExact(mail.data, expectedKeys)) return false;
    } else if (mail.data !== null) {
      return false;
    }
    const body = item.body;
    return receiptHelpers.validVersionReceipt(
      data,
      "mail",
      body.mail_object_id ?? body.id ?? item.path.split("/")[3],
      body.base_version,
    );
  };

  await Promise.all([
    serial.access.save({ cursor: 1, snapshots: [["todo:t", { id: "t", version: 1 }]] }, client.id),
    serial.access.save({ pending: { path: "/todos/t", method: "PATCH", body: {}, generation } }, client.id),
  ]);
  let saved = await serial.access.load();
  assert.equal(saved.cursor, 1); assert.equal(saved.pending.path, "/todos/t");
  const finishing = serial.access.save({ pending: null }, client.id);
  let warned = false;
  serial.env.window.dispatchEvent({ type: "beforeunload", preventDefault() { warned = true; } }); assert(warned);
  serial.env.window.dispatchEvent({ type: "pagehide" }); assert.equal(serial.releases, 0);
  await finishing; await tick(); assert.equal(serial.releases, 1);
  assert.equal(serial.env.values.get("test").pending, null);
  await assert.rejects(serial.access.save({ cursor: 99 }), (error) => error.code === "cancelled");

  // A failed send keeps one frozen request.
  const pending = await localRuntime(), pio = pending.io;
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
  const body = { base_version: 3, request_id: "request-p", title: "original" };
  await pio.commit("/todos/todo-p", "PATCH", body);
  assert.equal(pending.requests.writeResultUnknown(pio), true, "Only a settled attempt without a receipt is unknown");
  body.title = "later";
  assert.equal((await pending.access.load()).pending.body.title, "original");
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
  pio.sync = async () => { throw failure("network"); };
  await pio.commit("/todos/todo-p", "PATCH", frozen);
  assert.deepEqual(refreshSyncs, [false, true], "Only a failed confirmation sync keeps the refresh recovery path");

  // A truncated successful mail response must retain the frozen request.
  // The exact same request can be acknowledged only by a complete snapshot.
  const mailPending = await localRuntime(), mio = mailPending.io;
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
  await mio.commit("/mail/accounts/mail-account/hosted/provision", "POST", mailBody);
  assert.deepEqual(plain((await mailPending.access.load()).pending.body), mailBody);
  assert.equal(mailConfirmed, 0); assert.equal(mailSynced, 0);
  // A later recovery gate cannot retroactively reject this earlier unknown write.
  for (const code of ["sync_protocol_upgrade_required",
    "sync_generation_mismatch"]) {
    mio.api = async () => { throw Object.assign(failure(code, 409), { data: { error: code } }); };
    await mio.sendPending();
    assert.deepEqual(plain((await mailPending.access.load()).pending.body), mailBody);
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

  const syncing = await localRuntime();
  const { activateModule } = await module("sync", ["activateModule"], { ...syncing.env, ...syncing.offline });
  const paths = [];
  syncing.io.api = async (path) => {
    paths.push(path);
    return { scope: "time", changes: [{sequence: 8, entity_type:"todo", todo: {
      id:"never-opened", version:4, deleted:false, title:"synced", completed:false
    }}], has_more:false, next_cursor:10, high_watermark:10 };
  };
  const active = await activateModule(syncing.io, syncing.access, initial(), "time", timeSync, failure);
  await tick();
  assert.deepEqual(paths, ["/sync/modules/time/changes?current=true&limit=200&after=0"]);
  assert.equal(active.cursor, 10);
  assert.equal((await syncing.access.load()).cursor, 10);
  syncing.io.api = async () => ({scope:"time",changes:[{sequence:11,entity_type:"mail"}],
    has_more:false,next_cursor:11,high_watermark:11});
  await assert.rejects(syncing.io.sync(), (e) => e.code === "invalid_response");
  assert.equal(active.cursor, 10);
  syncing.io.api = async () => { throw failure("network"); };
  await assert.rejects(syncing.io.sync(), (e) => e.code === "network");
  const syncedDetail = await syncing.offline.cachedView(syncing.access, active,
    "/todos/never-opened", "GET", undefined, failure, timeOffline);
  assert.equal(syncedDetail.todo.title, "synced");
  await checkCacheRecovery(activateModule, timeSync);
  const home = await localRuntime();
  home.io.api = () => assert.fail("Home activation should never request a change stream");
  await activateModule(home.io,home.access,initial(),null,null,failure);

  const binary = await localRuntime();
  let invalidated, disconnected = false;
  const download = binary.requests.createBinaryApi(binary.io, {
    assertAccess: async () => {}, headers: () => ({}),
    invalidateLocal: async (reason) => { invalidated = reason; },
  }, failure, () => { disconnected = true; }, "missing");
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
  cached.io.session.state.set("finance:f", { id: "f", kind: "account", version: 2, deleted: false });
  const detail = await cached.offline.cachedView(cached.access, cached.io.session,
     "/finance/entries/f", "GET", undefined, failure, financeOffline);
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
  const time = await localRuntime(initial(), { ...shared, area: "time" });
  const finance = await localRuntime(initial(), { ...shared, area: "finance" });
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
        context: { receipt_namespace: client.id, sync_generation: generation,  } }
      : {};
    return Response.json(data);
  };
  time.env.fetch = connected;
  await assert.rejects(time.access.restore(), (error) => error.code === "unauthorized");
  assert.deepEqual(calls, ["/auth/session", "/auth/logout"], "An existing cookie cannot bypass a blocked shared gate");
  const fresh = await localRuntime({ ...initial(), client: null, generation: null });
  fresh.env.fetch = connected;
  const loggedIn = await fresh.access.login(syntheticKey);
  assert.equal(loggedIn.client.id, client.id);
  assert.deepEqual([...fresh.env.values.keys()].sort(), ["shared:access-gate", "test"]);
  const persisted = JSON.stringify([...fresh.env.values]);
  assert(!persisted.includes(syntheticKey) && !persisted.includes("phuba1_"));
  assert.deepEqual(calls.slice(2), ["/auth/login", "/auth/session"]);
  assert.equal(shared.database.values.get("shared:access-gate").logoutPending, false);
  const expected = Buffer.from(hkdfSync("sha256", syntheticKey, "", "personal-hub/auth/v1", 32));
  assert.equal(await fresh.deriveLoginKey(syntheticKey), "phuba1_" + expected.toString("hex"));
  await assert.rejects(() => fresh.deriveLoginKey("phubk1_" + syntheticKey.slice(7)));
  await time.access.invalidateLocal("sync_generation_mismatch");
  finance.env.fetch = connected; await finance.access.login(syntheticKey);
  await finance.access.assertAccess();
  assert.equal((await time.access.load()).invalidReason, "sync_generation_mismatch");
  time.env.fetch = async () => { throw new Error("offline"); };
  await assert.rejects(time.access.restore(), (error) => error.code === "network");
  await finance.access.assertAccess();
  const before401 = disconnectedFinance;
  await time.access.invalidateLocal("unauthorized"); await tick();
  assert(disconnectedFinance > before401);
  await assert.rejects(finance.access.assertAccess(), (error) => error.code === "unauthorized");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await checkOfflineState(); console.log("offline-state-check=passed");
}
