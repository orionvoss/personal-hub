async function exchange() {
  const token = location.hash.slice(1);
  history.replaceState(null, "", "/invite");
  if (!/^[A-Za-z0-9_-]{22}$/.test(token)) return;
  try {
    const result = await fetch("/invite", {
      method: "POST", credentials: "same-origin", mode: "same-origin", redirect: "error",
      cache: "no-store", headers: { "Content-Type": "application/json" }, body: JSON.stringify(token),
    });
    if (result.status !== 204) return;
    // Old cache-first workers cannot pass admission or update themselves before login.
    const registration = await navigator.serviceWorker?.getRegistration("/");
    await registration?.unregister();
    if ("caches" in window) {
      for (const name of await caches.keys())
        if (name === "personal-hub-signed-out" || name.startsWith("personal-hub-static-shell-v1-")) await caches.delete(name);
    }
    location.replace("/login");
  } catch {
    document.body.textContent = "连接失败，请重新打开链接。";
  }
}
window.addEventListener("hashchange", exchange);
exchange();
