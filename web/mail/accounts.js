import { $, node } from "/assets/shared/dom.js";
import { objects, current } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { createHosted } from "./hosted.js";
const names = { graph: "Outlook", gmail: "Gmail", hosted: "自建域名邮箱", cloud_mail: "已停用的旧来源" },
  states = {
    authorization_required: "等待授权",
    ready: "可连接",
    expired: "授权过期",
    error: "连接错误",
    disconnected: "未连接",
  };
export function createAccounts({ io, queue, select }) {
  const hosted = createHosted({ io });
  let config = null,
    editing = null;
  function reset() {
    hosted.reset();
    config = null;
    editing = null;
    $("accounts-list").replaceChildren();
    $("account-label").value = "";
    for (const id of ["config-status", "account-capabilities"]) $(id).textContent = "";
    if ($("account-dialog").open) $("account-dialog").close();
  }
  function controls() {
    hosted.controls();
    const online = io.online?.();
    $("new-account").disabled = !online;
    $("save-account").disabled = !online;
    for (const id of ["account-label", "account-enabled"])
      $(id).disabled = !online;
    $("account-provider").disabled = !online || !!editing?.version;
    $("accounts-list")
      .querySelectorAll("button")
      .forEach(
        (button) => (button.disabled = button.dataset.read === "true" ? !io.session : !online),
      );
  }
  async function loadConfig() {
    if (!io.session || io.session.offline) return;
    const own = io.session;
    try {
      const value = await io.api("/mail/config");
      if (own !== io.session) return;
      if (
        typeof value.graph !== "boolean" ||
        typeof value.gmail !== "boolean" || typeof value.hosted !== "boolean" ||
        typeof value.credentials_ready !== "boolean"
      )
        throw new Error("邮件配置响应无效。");
      config = value;
      $("config-status").textContent = value.credentials_ready
        ? "连接凭据保护已就绪。授权内容不会保存到本机草稿。"
        : "服务端连接密钥尚未配置，请按部署文档配置后授权。";
    } catch (error) {
      if (own === io.session) $("config-status").textContent = error.message;
    }
  }
  function render() {
    const list = $("accounts-list");
    list.replaceChildren();
    for (const s of objects(io, "account")) {
      const d = s.data,
        card = node("article"),
        choose = node("button", d.label);
      choose.dataset.read = "true";
      choose.onclick = () => Promise.resolve(select(s.id)).catch(show);
      card.append(
        choose,
        node(
          "p",
          (d.address || "尚未选择来源邮箱") +
            " · " +
            names[d.provider] +
            " · " +
            (d.enabled ? states[d.status] : "已停用"),
        ),
        node(
          "small",
          d.last_sync_at
            ? "最后完整同步 " + new Date(d.last_sync_at).toLocaleString()
            : "尚无完整同步",
        ),
      );
      if (d.error) card.append(node("p", "连接提示：" + d.error, "error"));
      if (d.provider === "cloud_mail") {
        list.append(card);
        continue;
      }
      const actions = node("div", undefined, "actions"),
        auth = node("button", d.remote_id ? "重新授权" : "授权连接"),
        sync = node("button", "同步原邮箱"),
        edit = node("button", "设置");
      auth.onclick = () => authorize(s).catch(show);
      sync.onclick = () => queue(s.id).catch(show);
      edit.onclick = () => open(s);
      actions.append(auth, sync, edit);
      if (d.status !== "disconnected" && d.remote_id) {
        const disconnect = node("button", "断开连接");
        disconnect.onclick = async () => {
          if (!io.online() || !confirm("断开此邮箱连接？已存邮件和本地整理会保留。")) return;
          try { await io.command(s.id, s.version, { type: "disconnect_account" }); } catch (e) { show(e); }
        };
        actions.append(disconnect);
      }
      card.append(actions);
      list.append(card);
    }
    if (!list.children.length) list.append(node("p", "添加 Gmail、Outlook 或自建域名邮箱开始使用。"));
    controls();
  }
  function open(snapshot = null) {
    if (!io.online()) return;
    editing = snapshot ? structuredClone(snapshot) : { id: crypto.randomUUID(), version: 0 };
    $("account-label").value = snapshot?.data.label || "";
    $("account-enabled").checked = snapshot?.data.enabled ?? true;
    const provider = $("account-provider");
    provider.replaceChildren(
      new Option("Outlook / Microsoft Graph", "graph"),
      new Option("Gmail / Google", "gmail"),
      new Option("自己服务器上的域名邮箱", "hosted"),
    );
    provider.value = snapshot?.data.provider || "graph";
    provider.disabled = !!snapshot;
    providerChanged();
    $("account-dialog").showModal();
  }
  function providerChanged() {
    $("account-capabilities").textContent = $("account-provider").value === "hosted"
      ? "通过 IMAP 读取邮件。服务器启用开户能力时，可创建自己的邮箱地址。"
      : "从来源邮箱读取邮件、正文与附件。";
  }
  async function save(event) {
    event.preventDefault();
    if (!io.online() || !editing) return;
    const own = io.session,
      item = editing,
      label = $("account-label").value.trim();
    if (!label) throw new Error("请填写邮箱显示名称。");
    let operation;
    if (item.version)
      operation = { type: "update_account", label, enabled: $("account-enabled").checked };
    else {
      const provider = $("account-provider").value;
      if (provider === "graph" && !config?.graph) throw new Error("Outlook 应用尚未配置。");
      if (provider === "gmail" && !config?.gmail) throw new Error("Gmail 应用尚未配置。");
      if (provider === "hosted" && !config?.hosted) throw new Error("自建邮箱服务尚未配置。");
      operation = { type: "create_account", provider, config_id: provider, label };
    }
    const result = await io.command(item.id, item.version, operation);
    if (result && own === io.session) {
      editing = null;
      $("account-dialog").close();
      select(result.mail.id);
    }
  }
  async function authorize(account) {
    if (!io.online()) return;
    if (account.data.provider === "hosted") { hosted.open(account, config); return; }
    if (["graph", "gmail"].includes(account.data.provider)) {
      const own = io.session;
      io.preparing = true;
      io.lock();
      try {
        const result = await io.api("/mail/accounts/" + account.id + "/oauth/start", "POST", {});
        if (own !== io.session) return;
        const url = new URL(result.authorization_url);
        const local =
          ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname) &&
          ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
        if (url.protocol !== "https:" && !(url.protocol === "http:" && local))
          throw new Error("授权地址不是安全连接。");
        window.location.assign(url.href);
      } finally {
        if (own === io.session) {
          io.preparing = false;
          io.lock();
        }
      }
      return;
    }
  }
  on("new-account", "click", () => open());
  on("account-provider", "change", providerChanged);
  on("account-form", "submit", save);
  on("account-close", "click", () => {
    editing = null;
    $("account-dialog").close();
  });
  return { reset, controls, render, loadConfig, label: (id) => current(io, id)?.data?.label || id };
}
