// Optional DevTools-only probe for the isolated --serve-browser fixture.
// No credentials or business payloads are read; no production asset includes this.
(() => {
  window.personalHubRenderProbe?.stop();
  const samples = [], records = [];
  let start = null;
  const ids = ["refresh","apply-filter","clear-keyword","month-view","week-view",
    "manage-series","find-series","series-next","series-previous","reload-series"];
  const begin = event => { start = {id:event.currentTarget.id, at:performance.now()}; };
  const observer = new MutationObserver(() => {
    if (!start) return;
    const id = start.id;
    const ready = id === "reload-series"
      ? !document.getElementById("reload-series").disabled
      : ["manage-series","find-series","series-next","series-previous"].includes(id)
      ? document.getElementById("series-page-label").textContent.startsWith("第 ") && !document.getElementById("find-series").disabled
      : document.getElementById("status").textContent.startsWith("已更新") && !document.getElementById("apply-filter").disabled;
    if (!ready) return;
    const item = start; start = null;
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const ms = performance.now()-item.at;
      records.push({action:item.id,ms});
      if(item.id === "refresh") samples.push(ms);
    }));
  });
  for(const id of ["status","series-page-label","series-detail-title"])
    observer.observe(document.getElementById(id),{childList:true,subtree:true,characterData:true});
  for(const id of ids) document.getElementById(id).addEventListener("click",begin,{capture:true});
  window.personalHubRenderProbe = {
    read: () => [...samples],
    readAll: () => records.map(record=>({...record})),
    stop: () => {observer.disconnect();for(const id of ids) document.getElementById(id).removeEventListener("click",begin,{capture:true});}
  };
})();
