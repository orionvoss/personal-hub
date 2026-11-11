import { $ } from "/assets/shared/dom.js";
import { on, status } from "./session.js";

// Passwords remain transient; provisioning uses the same durable request slot as
// every other business write. Reopening never creates or sends a message.
export function createHosted({ io }) {
  let account = null, config = null, serial = 0;
  function reset() {
    serial++;
    account = null;
    $("hosted-password").value = "";
    $("hosted-address").value = "";
    if ($("hosted-dialog").open) $("hosted-dialog").close();
  }
  function controls() {
    for (const id of ["hosted-address", "hosted-password", "hosted-authorize", "hosted-provision"])
      $(id).disabled = !io.online?.();
  }
  function open(value, serverConfig) {
    reset();
    account = structuredClone(value);
    config = serverConfig;
    $("hosted-address").value = value.data.address || "";
    $("hosted-address").readOnly = !!value.data.address;
    $("hosted-provision").hidden = !!value.data.remote_id || !config?.hosted_provisioning;
    $("hosted-domains").textContent = "允许的域名：" + (config?.hosted_domains || []).join("、");
    $("hosted-dialog").showModal();
    controls();
  }
  async function submit(provision) {
    if (!io.online() || !account) return;
    const own = io.session, selected = account, ticket = serial;
    const address = $("hosted-address").value.trim();
    if (!address || !$("hosted-address").checkValidity()) throw new Error("请填写完整邮箱地址。");
    if (provision) {
      if (!confirm("在你自己的邮件服务器创建 " + address + "？")) return;
      const result = await io.commit("/mail/accounts/" + selected.id + "/hosted/provision", "POST", {
        request_id: crypto.randomUUID(), base_version: selected.version, address,
      });
      if (result && own === io.session && ticket === serial) reset();
      return;
    }
    let password = $("hosted-password").value;
    $("hosted-password").value = "";
    io.preparing = true;
    io.lock();
    try {
      await io.api("/mail/accounts/" + selected.id + "/hosted/authorize", "POST", {address, password});
      password = "";
      if (own === io.session && ticket === serial) {
        reset();
        status("自建邮箱已连接，请同步邮箱读取邮件。");
      }
    } finally {
      password = "";
      if (own === io.session) { io.preparing = false; io.lock(); }
    }
    if (own === io.session) await io.refresh();
  }
  on("hosted-provision", "click", () => submit(true));
  on("hosted-form", "submit", (event) => { event.preventDefault(); return submit(false); });
  on("hosted-close", "click", reset);
  $("hosted-dialog").addEventListener("cancel", (event) => { event.preventDefault(); reset(); });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) $("hosted-password").value = "";
  });
  return { open, reset, controls };
}
