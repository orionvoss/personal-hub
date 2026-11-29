(() => {
  const root = document.documentElement, firstPanel = root.dataset.defaultPanel;
  if (firstPanel && location.hash && location.hash !== "#main-content")
    root.classList.add("workspace-tabs-restoring");
  try {
    const p = localStorage.getItem("personal-hub-theme");
    const dark = p ? p === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
    root.classList.toggle("dark", dark);
    root.classList.toggle("light", !dark);
    if (firstPanel) {
      // The same presentation preference is restored by setupTabs.
      const saved = JSON.parse(localStorage.getItem("personal-hub-preference-v1:workspace-tab:" + location.pathname));
      if (typeof saved === "string" && saved !== firstPanel) root.classList.add("workspace-tabs-restoring");
    }
  } catch (_) {}
})();
