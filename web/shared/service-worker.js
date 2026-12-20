// Static shell availability is independent of login and business-data authorization.
let registration;
export function registerOfflineShell() {
  if (registration) return registration;
  if (!globalThis.isSecureContext || !("serviceWorker" in navigator)) return Promise.resolve(null);
  const panel = document.createElement("aside");
  panel.className = "offline-shell-status";
  panel.setAttribute("aria-label", "网页外壳与更新");
  const status = document.createElement("span");
  status.id = "hub-shell-update-status";
  status.setAttribute("role", "status");
  const update = document.createElement("button");
  update.type = "button";
  update.className = "primary";
  update.textContent = "已保存，更新并重新载入";
  update.setAttribute("aria-describedby", status.id);
  update.hidden = true;
  panel.append(status, " ", update);
  document.body.append(panel);
  let reloadRequested = false;
  let controlled = Boolean(navigator.serviceWorker.controller);
  function ready() {
    status.textContent = "网页外壳已可离线打开；登录验证需要联网，本地数据由各页面管理。";
  }
  function offer(worker) {
    const firstOffer = update.hidden;
    status.textContent = "网页外壳有更新。请先保存本页及其他标签的编辑，再重新载入。";
    update.hidden = false;
    update.onclick = () => {
      reloadRequested = true;
      update.disabled = true;
      if (worker?.state === "installed") worker.postMessage({ type: "activate-saved-shell" });
      else if (worker?.state !== "activating") window.location.reload();
    };
    if (firstOffer) document.dispatchEvent(new CustomEvent("personal-hub-shell-update", { detail: { confirmation: update } }));
  }
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (reloadRequested) window.location.reload();
    else if (controlled) offer(null);
    else ready();
    controlled = true;
  });
  registration = navigator.serviceWorker.register("/service-worker.js", {
    scope: "/", updateViaCache: "none",
  }).then((result) => {
    if (result.waiting) offer(result.waiting);
    else if (result.active) ready();
    else status.textContent = "正在保存完整网页外壳；业务数据不进入网页外壳缓存。";
    function watch(worker) {
      if (!worker) return;
      const changed = () => {
        if (worker.state === "installed" && navigator.serviceWorker.controller) offer(worker);
        else if (worker.state === "activated" && !update.hidden) offer(null);
        else if (worker.state === "activated") ready();
        else if (worker.state === "redundant")
          status.textContent = "网页外壳下载未完成。已有版本保留，联网后重新打开页面可重试。";
      };
      worker.addEventListener("statechange", changed);
      changed();
    }
    watch(result.installing);
    result.addEventListener("updatefound", () => watch(result.installing));
    // A failed update leaves the active shell and every page's drafts intact.
    if (!result.installing && !result.waiting) result.update().catch(() => {});
    return result;
  }).catch(() => {
    status.textContent = "网页外壳暂未保存成功。请联网后重新打开页面；当前编辑不会因此重载。";
    return null;
  });
  return registration;
}
