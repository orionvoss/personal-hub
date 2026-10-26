// Optional DevTools-only probe for the isolated --serve-browser fixture.
// No credentials or business payloads are read; no production asset includes this.
(() => {
  window.personalHubRenderProbe?.stop();
  const samples = [];
  let start = null;
  const button = document.getElementById("refresh");
  const status = document.getElementById("status");
  const begin = () => { start = performance.now(); };
  const observer = new MutationObserver(() => {
    if (start === null || !status.textContent.startsWith("已更新")) return;
    const at = start; start = null;
    requestAnimationFrame(() => requestAnimationFrame(() => samples.push(performance.now() - at)));
  });
  observer.observe(status, {childList:true,subtree:true,characterData:true});
  button.addEventListener("click", begin, {capture:true});
  window.personalHubRenderProbe = {
    read: () => [...samples],
    stop: () => { observer.disconnect(); button.removeEventListener("click", begin, {capture:true}); }
  };
})();
