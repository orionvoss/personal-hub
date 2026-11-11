import { $, node } from "/assets/shared/dom.js";
import { objects, current } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { createHosted } from "./hosted.js";
const names = { graph: "Outlook", gmail: "Gmail", hosted: "自建域名邮箱", cloud_mail: "cloud-mail" },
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
    editing = null,
    authAccount = null,
    ticket = null,
    epoch = 0;
  function reset() {
    hosted.reset();
    epoch++;
    config = null;
    editing = null;
    authAccount = null;
    ticket = null;
    $("accounts-list").replaceChildren();
    $("cloud-choices").replaceChildren();
    for (const id of ["cloud-email", "cloud-password", "account-label"]) $(id).value = "";
    for (const id of ["cloud-source", "config-status", "account-capabilities"]) $(id).textContent = "";
    $("account-origin").replaceChildren();
    for (const id of ["account-dialog", "cloud-dialog"]) if ($(id).open) $(id).close();
  }
  function controls() {
    hosted.controls();
    const online = io.online?.();
    $("new-account").disabled = !online;
    $("save-account").disabled = !online;
    $("cloud-authorize").disabled = !online;
    for (const id of ["account-label", "account-enabled", "cloud-email", "cloud-password"])
      $(id).disabled = !online;
    $("account-provider").disabled = !online || !!editing?.version;
    $("account-origin").disabled = !online || !!editing?.version;
    $("accounts-list")
      .querySelectorAll("button")
      .forEach(
        (button) => (button.disabled = button.dataset.read === "true" ? !io.session : !online),
      );
    $("cloud-choices")
      .querySelectorAll("button")
      .forEach((b) => (b.disabled = !online));
  }
  async function loadConfig() {
    if (!io.session || io.session.offline) return;
    const own = io.session;
    try {
      const value = await io.api("/mail/config");
      if (own !== io.session) return;
      if (
        typeof value.graph !== "boolean" ||
        !Array.isArray(value.cloud_origins) ||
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
      const actions = node("div", undefined, "actions"),
        auth = node("button", d.remote_id ? "重新授权" : "授权连接"),
        sync = node("button", "同步原邮箱"),
        edit = node("button", "设置");
      auth.onclick = () => authorize(s).catch(show);
      sync.onclick = () => queue(s.id, { type: "sync" }).catch(show);
      edit.onclick = () => open(s);
      actions.append(auth, sync, edit);
      if (d.status !== "disconnected" && d.remote_id) {
        const disconnect = node("button", "断开连接");
        disconnect.onclick = async () => {
          if (!io.online() || !confirm("断开此邮箱连接？已存邮件、草稿和待核对操作会保留。")) return;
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
      new Option("cloud-mail", "cloud_mail"),
    );
    provider.value = snapshot?.data.provider || "graph";
    provider.disabled = !!snapshot;
    $("account-origin").replaceChildren();
    for (const origin of config?.cloud_origins || [])
      $("account-origin").append(new Option(origin, origin));
    if (
      snapshot?.data.provider === "cloud_mail" &&
      !Array.from($("account-origin").options).some((o) => o.value === snapshot.data.config_id)
    )
      $("account-origin").append(new Option(snapshot.data.config_id, snapshot.data.config_id));
    $("account-origin").value = snapshot?.data.config_id || config?.cloud_origins?.[0] || "";
    $("account-origin").disabled = !!snapshot;
    providerChanged();
    $("account-dialog").showModal();
  }
  function providerChanged() {
    $("origin-row").hidden = $("account-provider").value !== "cloud_mail";
    $("account-capabilities").textContent =
      ({ graph: "支持远端文件夹、已读／未读、移动、Cc/Bcc 与原邮箱草稿。",
        gmail: "Google 官方授权；支持多个标签、会话、原邮箱草稿、Cc/Bcc、归档和垃圾箱。",
        hosted: "自己的服务器直接收发并保存邮件；可创建本人邮箱地址，草稿保存在 Hub。",
        cloud_mail: "源接口无远端草稿、目录移动、标未读或 Cc/Bcc。Hub 草稿和标签只在 Personal Hub 保存。"
      })[$("account-provider").value];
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
      const config_id = provider === "cloud_mail" ? $("account-origin").value : provider;
      if (!config_id) throw new Error("尚未配置允许的 cloud-mail 地址。");
      operation = { type: "create_account", provider, config_id, label };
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
    authAccount = account;
    ticket = null;
    epoch++;
    $("cloud-email").value = "";
    $("cloud-password").value = "";
    $("cloud-choices").replaceChildren();
    $("cloud-source").textContent = account.data.label + " · " + account.data.config_id;
    $("cloud-dialog").showModal();
  }
  async function cloud(event) {
    event.preventDefault();
    if (!io.online() || !authAccount) return;
    const own = io.session,
      account = authAccount,
      serial = ++epoch;
    const email = $("cloud-email").value.trim();
    let password = $("cloud-password").value;
    $("cloud-password").value = "";
    io.preparing = true;
    io.lock();
    try {
      const result = await io.api("/mail/accounts/" + account.id + "/cloud/authorize", "POST", {
        email,
        password,
      });
      password = "";
      if (own !== io.session || serial !== epoch) return;
      if (typeof result.ticket !== "string" || !Array.isArray(result.accounts))
        throw new Error("授权响应无效。");
      ticket = result.ticket;
      $("cloud-choices").replaceChildren(
        node("p", "选择此连接的原邮箱。已建立来源身份后不能换成另一邮箱。"),
      );
      for (const remote of result.accounts) {
        const button = node("button", remote.address + (remote.name ? " · " + remote.name : ""));
        button.type = "button";
        button.onclick = () => chooseCloud(account, remote.id, serial).catch(show);
        $("cloud-choices").append(button);
      }
    } finally {
      password = "";
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function chooseCloud(account, remoteId, serial) {
    if (!io.online() || !ticket || serial !== epoch) return;
    const own = io.session;
    io.preparing = true;
    io.lock();
    try {
      await io.api("/mail/accounts/" + account.id + "/cloud/select", "POST", {
        ticket,
        remote_account_id: remoteId,
      });
      if (own !== io.session || serial !== epoch) return;
      ticket = null;
      authAccount = null;
      $("cloud-dialog").close();
      status("邮箱授权已保存；请同步原邮箱取得邮件。");
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own === io.session) await io.refresh();
  }
  on("new-account", "click", () => open());
  on("account-provider", "change", providerChanged);
  on("account-form", "submit", save);
  on("account-close", "click", () => {
    editing = null;
    $("account-dialog").close();
  });
  on("cloud-form", "submit", cloud);
  on("cloud-close", "click", () => {
    epoch++;
    ticket = null;
    authAccount = null;
    $("cloud-password").value = "";
    $("cloud-dialog").close();
  });
  $("cloud-dialog").addEventListener("cancel", (e) => {
    e.preventDefault();
    $("cloud-close").click();
  });
  return { reset, controls, render, loadConfig, label: (id) => current(io, id)?.data?.label || id };
}
