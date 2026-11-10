// SHELL_MANIFEST is generated from the binary's finite embedded static resources.
// This worker never stores business responses, credentials, or write requests.
const CACHE_PREFIX = "personal-hub-static-shell-v1-";
const CACHE_NAME = CACHE_PREFIX + SHELL_MANIFEST.version;
const FILES = new Map(SHELL_MANIFEST.files);
const PAGES = new Set(SHELL_MANIFEST.pages);

async function verifiedResource(path, expected) {
  const response = await fetch(path, {
    cache: "no-store", credentials: "omit", mode: "same-origin", redirect: "error",
  });
  if (!response.ok || response.type === "opaque" || response.redirected)
    throw new Error("static_shell_download_failed");
  const bytes = await response.clone().arrayBuffer();
  const hash = [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))]
    .map((byte) => byte.toString(16).padStart(2, "0")).join("");
  if (hash !== expected) throw new Error("static_shell_version_mismatch");
  return response;
}

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    // A rolling deployment or failed download must not produce a mixed shell.
    const resources = await Promise.all(SHELL_MANIFEST.files.map(async ([path, hash]) =>
      [path, await verifiedResource(path, hash)]));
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
  event.respondWith((async () => {
    // Pin HTML and modules to the same fully installed build, including while online.
    const cache = await caches.open(CACHE_NAME);
    const cached = await cache.match(url.pathname);
    if (cached) return cached;
    // Storage eviction may remove a file. Only the exact build can fill this read;
    // there is deliberately no runtime cache write and no business-data fallback.
    return verifiedResource(url.pathname, FILES.get(url.pathname));
  })());
});
