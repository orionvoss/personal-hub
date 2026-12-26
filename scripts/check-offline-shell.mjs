// Isolated worker lifecycle checks, using Node built-ins only. Actual browser
// registration/offline navigation remains a separate UI acceptance scenario.
import assert from "node:assert/strict";
import { createHash, webcrypto } from "node:crypto";
import { readFile } from "node:fs/promises";
import { Script, createContext } from "node:vm";
import { pathToFileURL } from "node:url";

const prefix = "personal-hub-static-shell-v1-";
function runtime(source, store, version, options = {}) {
  const events = new Map(), downloads = [];
  let skips = 0;
  const bodies = new Map(
    options.bodies ?? [["/calendar", "static html"], ["/assets/example.js", "static module"]],
  );
  const manifest = {
    version, pages: ["/calendar"],
    files: [...bodies].map(([path, body]) => [path, createHash("sha256").update(body).digest("hex")]),
  };
  const caches = {
    keys: async () => [...store.keys()],
    delete: async (name) => store.delete(name),
    open: async (name) => {
      if (!store.has(name)) store.set(name, new Map());
      const entries = store.get(name);
      return {
        put: async (path, response) => {
          if (options.quota) throw new Error("quota");
          entries.set(path, response.clone());
        },
        match: async (path) => entries.get(path)?.clone(),
      };
    },
  };
  const self = {
    location: { origin: "https://shell.example" }, clients: { claim: async () => {} },
    skipWaiting: async () => { skips++; }, addEventListener: (name, handle) => events.set(name, handle),
  };
  const fetch = async (path, settings) => {
    downloads.push([path, settings]);
    if (options.denied) return new Response("Not Found", { status: options.denied });
    if (options.offline) throw new Error("offline");
    if (typeof path !== "string") return new Response("live", {
      headers: options.entry ? { "x-entry-state": options.entry } : {},
    });
    return new Response(options.mismatch && path.endsWith(".js") ? "wrong build" : bodies.get(path));
  };
  new Script(source).runInContext(createContext({ SHELL_MANIFEST: manifest, self, caches, fetch, crypto: webcrypto, URL, Response }));
  return {
    downloads, get skips() { return skips; },
    async run(name, data = {}) {
      let pending;
      events.get(name)({ ...data, waitUntil: (p) => { pending = p; }, respondWith: (p) => { pending = p; } });
      return pending === undefined ? undefined : await pending;
    },
  };
}

async function registrationRequiresExplicitReload() {
  const events = new Map(), messages = [], announcements = [];
  let reloads = 0;
  const waiting = { state: "installed", postMessage: (message) => messages.push(message) };
  const result = { waiting, active: {}, installing: null, addEventListener() {}, update: async () => {} };
  const navigator = { serviceWorker: {
    controller: {}, addEventListener: (name, handle) => events.set(name, handle),
    register: async (path, options) => {
      assert.equal(path, "/service-worker.js");
      assert.equal(options.scope, "/");
      assert.equal(options.updateViaCache, "none");
      return result;
    },
  } };
  const { registerShellController } = await import("../frontend/src/core/service-worker.ts");
  const saved = Object.getOwnPropertyDescriptors(globalThis);
  try {
    Object.defineProperties(globalThis, {
      isSecureContext: { value: true, configurable: true },
      navigator: { value: navigator, configurable: true },
      window: { value: { location: { reload() { reloads++; } } }, configurable: true },
    });
    const controller = registerShellController((status) => announcements.push(status));
    await Promise.resolve();
    assert.equal(messages.length, 0);
    assert.equal(reloads, 0);
    assert.equal(announcements.length, 1);
    assert.equal(announcements[0].state, "update-available");
    assert.equal(announcements[0].hasUpdate, true);
    controller.applyUpdate();
    assert.equal(messages[0].type, "activate-saved-shell");
    assert.equal(reloads, 0);
    events.get("controllerchange")();
    assert.equal(reloads, 1);
    controller.unsubscribe();
  } finally {
    for (const key of ["navigator", "window", "isSecureContext"]) {
      if (saved[key]) Object.defineProperty(globalThis, key, saved[key]);
      else delete globalThis[key];
    }
  }
}

export async function checkOfflineShell() {
  const source = await readFile(new URL("../web/service-worker.js", import.meta.url), "utf8");
  const store = new Map([[prefix + "old", new Map()], ["unrelated-cache", new Map()]]);
  const first = runtime(source, store, "first");
  await first.run("install");
  assert.equal(first.skips, 0);
  assert(store.has(prefix + "old"));
  assert(first.downloads.every(([, options]) => options.cache === "no-store" && options.credentials === "same-origin" && options.redirect === "error"));
  await first.run("activate");
  assert(!store.has(prefix + "old"));
  assert(store.has("unrelated-cache"));

  const offline = runtime(source, store, "first", { offline: true });
  const request = (path, method = "GET", mode = "navigate") => ({ request: { url: "https://shell.example" + path, method, mode } });
  assert.equal(await (await offline.run("fetch", request("/calendar"))).text(), "static html");
  assert.equal(await (await offline.run("fetch", request("/assets/example.js", "GET", "cors"))).text(), "static module");
  for (const args of [["/auth/session"], ["/todos"], ["/finance/commands", "POST"], ["/calendar", "POST"], ["/missing"], ["/calendar?private=1"]])
    assert.equal(await offline.run("fetch", request(...args)), undefined);
  for (const path of ["/calendar", "/assets/example.js"]) {
    const direct = request(path, "GET", "same-origin");
    direct.request.destination = "";
    assert.equal(await offline.run("fetch", direct), undefined);
  }
  assert.equal(offline.downloads.length, 1);
  const active = runtime(source, store, "first", { entry: "active" });
  assert.equal(await (await active.run("fetch", request("/calendar"))).text(), "static html");
  for (const entry of ["denied", undefined]) {
    const gate = runtime(source, store, "first", { entry });
    assert.equal(await (await gate.run("fetch", request("/calendar"))).text(), "live");
    assert.equal((await offline.run("fetch", request("/calendar"))).status, 404);
    await active.run("fetch", request("/calendar"));
    assert(store.has("personal-hub-signed-out"), "live cookie alone cannot authorize offline access");
  }
  for (const denied of [401, 404]) {
    const revoked = runtime(source, store, "first", { denied });
    assert.equal((await revoked.run("fetch", request("/calendar"))).status, denied);
  }

  assert.equal((await offline.run("fetch", request("/calendar"))).status, 404);
  store.delete("personal-hub-signed-out");
  await assert.rejects(
    runtime(source, store, "failed", {
      mismatch: true,
      bodies: [["/calendar", "static html"], ["/assets/example.js", "new static module"]],
    }).run("install"),
  );
  assert(!store.has(prefix + "failed"));
  assert(store.has(prefix + "first"));
  await assert.rejects(runtime(source, store, "failed", { quota: true }).run("install"));
  assert(!store.has(prefix + "failed"));
  assert(store.has(prefix + "first"));
  const second = runtime(source, store, "second");
  await second.run("install");
  assert.deepEqual(second.downloads.map(([path]) => path), ["/calendar"]);
  assert.equal(second.skips, 0);
  assert(store.has(prefix + "first"));
  await second.run("message", { data: { type: "activate-saved-shell" } });
  assert.equal(second.skips, 1);
  // An overlapping later installation must survive cleanup by this activation.
  await runtime(source, store, "third").run("install");
  await second.run("activate");
  assert.deepEqual([...store.keys()], ["unrelated-cache", prefix + "second", prefix + "third"]);
  await registrationRequiresExplicitReload();
}

if (typeof process !== "undefined" && process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await checkOfflineShell();
  console.log("offline-shell-check=passed");
}
