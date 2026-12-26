// DevTools only, for the isolated calendar fixture. Time the actual busy
// transition through the next paint without reading form values or payloads.
(() => {
  window.personalHubRenderProbe?.stop();
  const actions = new Map([
    ["刷新工作台", "refresh"], ["应用筛选", "apply-filter"], ["清除查找", "clear-keyword"],
    ["查找系列", "find-series"], ["上一页系列", "series-previous"],
    ["下一页系列", "series-next"], ["载入最新系列与例外", "reload-series"],
  ]);
  const records = [];
  let pending = null;
  const begin = (event) => {
    const button = event.target.closest("button");
    if (!button || location.pathname !== "/calendar") return;
    const action = actions.get(button.ariaLabel || button.textContent.trim());
    pending = action ? { action, button, start: performance.now(), busy: false } : null;
  };
  const observer = new MutationObserver(() => {
    const item = pending;
    if (!item) return;
    if (!item.button.isConnected) { pending = null; return; }
    if (item.button.disabled) { item.busy = true; return; }
    if (!item.busy) return;
    pending = null;
    requestAnimationFrame(() => requestAnimationFrame(() => {
      records.push({ action: item.action, ms: performance.now() - item.start });
    }));
  });
  document.addEventListener("click", begin, true);
  observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["disabled"] });
  window.personalHubRenderProbe = {
    read: () => records.filter((r) => r.action === "refresh").map((r) => r.ms),
    readAll: () => structuredClone(records),
    stop: () => { observer.disconnect(); document.removeEventListener("click", begin, true); },
  };
})();
