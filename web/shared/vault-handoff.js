// Same-origin SharedWorker. A single, expiring, non-exportable key can follow
// a verified session through document navigation. No storage, network or broadcast.
let grant, timer;
function clear() {
  clearTimeout(timer);
  grant = null;
}
self.onconnect = ({ ports: [port] }) => {
  port.onmessage = ({ data, ports }) => {
    if (data.type === "clear") clear();
    if (data.type === "offer") {
      clear();
      if (!data.session || data.key?.extractable !== false || data.expires <= Date.now()) return;
      grant = data;
      timer = setTimeout(clear, data.expires - Date.now());
    }
    if (data.type === "take") {
      const matches = grant && grant.session === data.session && grant.expires > Date.now();
      ports[0].postMessage(matches ? grant.key : null);
      if (matches) clear();
    }
  };
};
