(() => {
  const root = document.documentElement, firstPanel = root.dataset.defaultPanel;
  root.classList.add("workspace-starting");
  if (firstPanel && location.hash && location.hash !== "#main-content")
    root.classList.add("workspace-tabs-restoring");
  try {
    if (firstPanel) {
      // The same presentation preference is restored by setupTabs.
      const saved = JSON.parse(localStorage.getItem("personal-hub-preference-v1:workspace-tab:" + location.pathname));
      if (typeof saved === "string" && saved !== firstPanel) root.classList.add("workspace-tabs-restoring");
    }
  } catch (_) {}
})();
