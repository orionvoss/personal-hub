// SHELL_MANIFEST is generated from the binary's finite embedded static resources.
// This worker never stores business responses, credentials, or write requests.
const CACHE_PREFIX = "personal-hub-static-shell-v1-";
const CACHE_NAME = CACHE_PREFIX + SHELL_MANIFEST.version;
const FILES = new Map(SHELL_MANIFEST.files);
const PAGES = new Set(SHELL_MANIFEST.pages);

const CONCURRENCY = 6;

async function sha256Hex(response) {
  const bytes = await response.clone().arrayBuffer();
  return [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))]
    .map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

async function verifiedResource(path, expected) {
  const response = await fetch(path, {
    cache: "no-store", credentials: "same-origin", mode: "same-origin", redirect: "error",
  });
  if (!response.ok || response.type === "opaque" || response.redirected)
    throw new Error("static_shell_download_failed");
  if ((await sha256Hex(response)) !== expected) throw new Error("static_shell_version_mismatch");
  return response;
}

async function reusableFromPrevious(previousCaches, path, expected) {
  for (const prev of previousCaches) {
    const cached = await prev.match(path);
    if (!cached || !cached.ok || cached.type === "opaque" || cached.redirected) continue;
    if ((await sha256Hex(cached)) === expected) return cached;
  }
  return null;
}

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    // A rolling deployment or failed download must not produce a mixed shell.
    const prevNames = (await caches.keys())
      .filter((name) => name.startsWith(CACHE_PREFIX) && name !== CACHE_NAME)
      .reverse();
    const previousCaches = await Promise.all(prevNames.map((name) => caches.open(name)));
    const resources = new Array(SHELL_MANIFEST.files.length);
    let next = 0;
    async function worker() {
      while (next < SHELL_MANIFEST.files.length) {
        const index = next++;
        const [path, hash] = SHELL_MANIFEST.files[index];
        const reused = PAGES.has(path) ? null : await reusableFromPrevious(previousCaches, path, hash);
        resources[index] = [path, reused ?? await verifiedResource(path, hash)];
      }
    }
    const workers = Math.min(CONCURRENCY, SHELL_MANIFEST.files.length);
    await Promise.all(Array.from({ length: workers }, worker));
    const cache = await caches.open(CACHE_NAME);
    try {
      for (const [path, response] of resources) await cache.put(path, response);
    } catch (error) {
      await caches.delete(CACHE_NAME);
      throw error;
    }
    // Updates remain waiting until the user has saved edits and explicitly reloads.
  })());
});

self.addEventListener("activate", (event) => {
  event.waitUntil((async () => {
    const names = await caches.keys();
    // keys() is creation-ordered: do not remove a later update still installing.
    const current = names.indexOf(CACHE_NAME);
    await Promise.all(names.slice(0, Math.max(0, current)).filter((name) => name.startsWith(CACHE_PREFIX))
      .map((name) => caches.delete(name)));
    await self.clients.claim();
  })());
});

self.addEventListener("message", (event) => {
  if (event.data?.type === "activate-saved-shell") event.waitUntil(self.skipWaiting());
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  // No general navigation fallback, query caching, authentication or API interception.
  if (request.method !== "GET" || url.origin !== self.location.origin || url.search
      || !FILES.has(url.pathname)) return;
  if (request.mode === "navigate" && !PAGES.has(url.pathname)) return;
  if (request.mode !== "navigate" && PAGES.has(url.pathname)) return;
  // Only document subresources use the pinned cache. Direct fetches go to the server.
  if (request.destination === "") return;
  event.respondWith((async () => {
    // Check once per navigation. HTTP denial and redirects always win over disk.
    if (request.mode === "navigate") {
      let live;
      try { live = await fetch(request, { cache: "no-store" }); }
      catch { /* Only a transport failure permits offline navigation. */ }
      const blocked = "personal-hub-signed-out";
      if (live) {
        if (!live.ok || live.headers.get("x-entry-state") !== "active") {
          await caches.open(blocked).catch(() => {});
          return live;
        }
        // A pending logout can still redirect /login back here with a live
        // cookie. Only a verified session with an open local gate clears it.
      } else if ((await caches.keys()).includes(blocked)) {
        return new Response("Not Found", { status: 404, headers: { "Cache-Control": "no-store" } });
      }
    }
    // Keep the admitted document and imports on the same verified build.
    const cache = await caches.open(CACHE_NAME);
    const cached = await cache.match(url.pathname);
    if (cached) return cached;
    // Storage eviction may remove a file. Only the exact build can fill this read;
    // there is deliberately no runtime cache write and no business-data fallback.
    return verifiedResource(url.pathname, FILES.get(url.pathname));
  })());
});
