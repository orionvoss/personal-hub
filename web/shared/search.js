import { node } from "/assets/shared/dom.js";
import { referenceHref, referenceKinds, searchReferences } from "/assets/domains.js";
import { isNetworkFailure } from "/assets/shared/offline.js";

let workspace;
export function connectWorkspaceSearch(io) {
  workspace = io;
}

const terms = {
  todo: (d) => [d.title],
  project: (d) => [d.title, d.description],
  event: (d) => [d.title, d.description, d.location],
  finance: (d) => [d.name, d.terms?.name, d.revisions?.at(-1)?.terms?.name, d.label, d.category, d.note, d.date, d.from?.amount, d.to?.amount],
  material: (d) => [d.title, d.collection, ...(d.tags || []), d.content, d.url, d.file?.filename],
  mail: (d) => [d.subject, d.display_name, d.label, d.address, d.from?.address, d.from?.name,
    ...(d.to || []).flatMap((a) => [a.address, a.name]),
    ...(d.cc || []).flatMap((a) => [a.address, a.name]), ...(d.local?.tags || [])],
};

async function searchCached(io, own, { kind, q, limit = 20 }) {
  await io.access.assertAccess();
  const saved = await io.access.load();
  if (io.session !== own || own.controller.signal.aborted || saved.client?.id !== own.clientId
      || saved.generation !== own.generation || saved.localAccess === false) throw new Error("当前本机副本已失效。");
  if (own.syncIncomplete) throw new Error("本机同步副本尚未完整，请联网后刷新。");
  const cachedBodies = !kind || kind === "mail" ? await io.access.loadCache("mailDetails", own) : [];
  if (io.session !== own || own.controller.signal.aborted) throw new Error("当前本机副本已失效。");
  const bodies = new Map(cachedBodies
    .filter((body) => body.generation === own.generation).map((body) => [body.id, body]));
  const items = [], needle = q.toLowerCase();
  for (const [key, snapshot] of own.state) {
    const entity = key.split(":", 1)[0];
    if (snapshot.deleted || (kind && entity !== kind) || !Object.hasOwn(terms, entity)) continue;
    const data = snapshot.data || snapshot;
    if (entity === "mail" && snapshot.kind === "folder" && data.remote_missing) continue;
    const fields = terms[entity](data);
    const body = entity === "mail" ? bodies.get(snapshot.id) : null;
    if (body && (body.version === snapshot.version || body.bodyHash && body.bodyHash === data.body?.hash))
      fields.push(body.content?.text);
    if (needle && !fields.some((value) => typeof value === "string" && value.toLowerCase().includes(needle))) continue;
    const href = referenceHref(entity, snapshot.id);
    if (!href) continue;
    if (items.length === limit) return { items, has_more: true, offline: true };
    items.push({ kind: entity, id: snapshot.id, title: fields.find((value) => typeof value === "string" && value) || referenceKinds[entity],
      detail: "本机副本 · 版本 " + snapshot.version, href });
  }
  return { items, has_more: false, offline: true };
}

export function mountSearchDialog() {
  const dialog = node("dialog", undefined, "hub-search-dialog"),
    heading = node("h2", "全局搜索"), close = node("button", "关闭"),
    form = node("form", undefined, "hub-search-form"),
    scopeLabel = node("label", "范围"), scope = node("select"),
    queryLabel = node("label", "关键词"), input = node("input"),
    submit = node("button", "搜索", "primary"),
    notice = node("p", "", "meta"), results = node("ul", undefined, "hub-search-results");
  dialog.id = "hub-search-dialog";
  heading.id = "hub-search-heading";
  dialog.setAttribute("aria-labelledby", heading.id);
  close.type = "button"; close.onclick = () => dialog.close();
  input.type = "search"; input.id = "search-query"; input.maxLength = 256; input.autocomplete = "off";
  scope.append(new Option("所有模块", ""), ...Object.entries(referenceKinds).map(([id, label]) => new Option(label, id)));
  queryLabel.append(input); scopeLabel.append(scope);
  form.append(queryLabel, scopeLabel, submit);
  notice.setAttribute("role", "status");
  const title = node("div", undefined, "hub-search-heading");
  title.append(heading, close);
  dialog.append(title, form, notice, results);
  document.body.append(dialog);
  let serial = 0, opener = null, resultOwner = null;
  let linked = location.hash === "#search-query";
  const offlineFields = "离线搜索覆盖当前页面已同步的标题、描述、标签、地址和笔记，以及该页面已缓存的邮件纯文本。";
  function clear() {
    serial++;
    results.replaceChildren();
    input.value = "";
    scope.value = "";
    submit.disabled = false;
  }
  function describe() {
    const own = workspace?.session;
    resultOwner = own;
    notice.textContent = !own ? "登录后可以搜索。" : own.offline ? offlineFields : "输入关键词，或选择一种类型浏览前 20 项。";
    submit.disabled = !own;
  }
  function open(trigger = document.activeElement) {
    if (dialog.open) { input.focus(); return; }
    opener = trigger;
    clear();
    describe();
    dialog.showModal();
    input.focus();
  }
  dialog.addEventListener("close", () => { clear(); opener?.focus(); opener = null; });
  document.addEventListener("personal-hub-access-state", (event) => {
    const own = workspace?.session;
    if (event.detail.mode === "signed-out") {
      clear();
      dialog.close();
    }
    if (dialog.open && own !== resultOwner) {
      clear(); describe();
    }
    if (linked && ["online", "offline"].includes(event.detail.mode)) {
      linked = false;
      open();
    }
  });
  window.addEventListener("hashchange", () => { if (location.hash === "#search-query") open(); });
  form.addEventListener("input", () => {
    // The displayed links and any late response belong to the previous query.
    serial++;
    results.replaceChildren();
    describe();
  });
  form.onsubmit = async (event) => {
    event.preventDefault();
    const io = workspace, own = io?.session, ticket = ++serial;
    if (!own) return describe();
    const options = { kind: scope.value, q: input.value.trim() };
    resultOwner = own;
    if (!options.kind && !options.q) { notice.textContent = "请输入关键词或选择一种对象。"; return; }
    if (new TextEncoder().encode(options.q).length > 256) { notice.textContent = "搜索关键词最多 256 字节。"; return; }
    submit.disabled = true;
    results.replaceChildren();
    notice.textContent = "正在搜索…";
    try {
      let value;
      try { value = own.offline ? await searchCached(io, own, options) : await searchReferences(io, options); }
      catch (error) {
        if (!isNetworkFailure(error)) throw error;
        value = await searchCached(io, own, options);
      }
      if (ticket !== serial || !dialog.open || own !== io.session) return;
      for (const item of value.items) {
        const row = node("li"), link = node("a", item.title || "未命名对象");
        link.href = item.href;
        row.append(link, node("small", referenceKinds[item.kind] + " · " + item.detail));
        results.append(row);
      }
      const message = value.has_more ? "显示前 20 项，请缩小范围。"
        : value.items.length ? "找到 " + value.items.length + " 项。" : "没有匹配对象。";
      notice.textContent = value.offline ? message + " " + offlineFields : message;
    } catch (error) {
      if (ticket === serial && dialog.open && own === io.session) notice.textContent = error.message;
    } finally {
      if (ticket === serial && dialog.open) submit.disabled = !io.session;
    }
  };
  return open;
}
