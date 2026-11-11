import { $, node } from "/assets/shared/dom.js";
import { offlineChanged } from "/assets/shared/offline.js";
import { objects, current, validateMail } from "./snapshot.js";
import { on, show, status, failure } from "./session.js";
import { createReferenceList } from "/assets/shared/references.js";
import { createMessageContent, htmlText, saveFile } from "./content.js";
import { createMailLocalEditor } from "./local-editor.js";
export { htmlText } from "./content.js";
export { tags, links } from "./fields.js";
export function createMessages({ io, accountLabel, queue, compose }) {
  let listSerial = 0,
    detailSerial = 0,
    selectedAccount = "",
    next = null,
    detail = null;
  const { cached, content, download } = createMessageContent({ io });
  const local = createMailLocalEditor({ io });
  const linksList = node("ul");
  $("message-detail").append(node("h3", "关联"), linksList);
  const references = createReferenceList({ io, container: linksList });
  function reset() {
    listSerial++;
    detailSerial++;
    next = null;
    detail = null;
    references.reset();
    local.reset();
    $("messages").replaceChildren();
    $("message-detail").hidden = true;
    $("message-body").textContent = "";
    $("attachments").replaceChildren();
    $("message-subject").textContent = "";
    $("message-source").textContent = "";
    $("message-addresses").textContent = "";
    $("message-completeness").textContent = "";
  }
  function controls() {
    const available = io.available?.();
    for (const id of [
      "apply-search",
      "more-messages",
      "filter-account",
      "filter-folder",
      "filter-read",
      "filter-archive",
      "filter-tag",
      "query",
    ])
      $(id).disabled = !available;
    $("more-messages").hidden = !next;
    const online = io.online?.(),
      account = detail ? current(io, detail.mail.data.account_id) : null,
      graph = account?.data.provider === "graph";
    for (const id of ["reply", "forward", "edit-local"]) $(id).disabled = !available || !detail;
    $("reply-all").hidden = !graph;
    $("reply-all").disabled = !available || !detail;
    $("mark-unread").hidden = !graph;
    $("move-row").hidden = !graph;
    for (const id of ["mark-read", "mark-unread", "move-message", "move-folder", "delete-message"])
      $(id).disabled = !online || !detail || detail.mail.data.remote_missing;
    $("attachments")
      .querySelectorAll("button")
      .forEach((b) => (b.disabled = !online));
    $("download-html").disabled = !detail?.content.html;
    $("download-mime").disabled = !online || !detail?.mail.data.mime;
    local.controls();
  }
  function filters() {
    return {
      account_id: $("filter-account").value,
      folder_id: $("filter-folder").value,
      q: $("query").value.trim(),
      tag: $("filter-tag").value.trim(),
      archived: $("filter-archive").value,
      is_read: $("filter-read").value,
    };
  }
  function renderAccounts() {
    const select = $("filter-account"),
      old = selectedAccount;
    select.replaceChildren(new Option("所有邮箱", ""));
    for (const a of objects(io, "account"))
      select.append(
        new Option(a.data.label + (a.data.address ? " · " + a.data.address : ""), a.id),
      );
    select.value = old;
    if (selectedAccount !== select.value) detailSerial++;
    selectedAccount = select.value;
    renderFolders();
  }
  function renderFolders() {
    const select = $("filter-folder"),
      old = select.value;
    select.replaceChildren(new Option("全部文件夹", ""));
    const account = $("filter-account").value;
    const folders = objects(io, "folder").filter(
        (f) => !f.data.remote_missing && (!account || f.data.account_id === account),
      ),
      byRemote = new Map(folders.map((f) => [f.data.account_id + ":" + f.data.remote_id, f]));
    for (const f of folders) {
      let parent = f.data.parent_remote_id,
        depth = 0,
        seen = new Set();
      while (parent && depth < 12 && !seen.has(parent)) {
        seen.add(parent);
        depth++;
        parent = byRemote.get(f.data.account_id + ":" + parent)?.data.parent_remote_id;
      }
      select.append(
        new Option(
          (account ? "" : accountLabel(f.data.account_id) + " / ") +
            "　".repeat(depth) +
            f.data.display_name,
          f.id,
        ),
      );
    }
    select.value = old;
    if (!select.value) select.value = "";
  }
  async function select(accountId) {
    if (selectedAccount !== accountId) detailSerial++;
    selectedAccount = accountId;
    $("filter-account").value = accountId;
    renderFolders();
    await load();
  }
  async function offlineList(after) {
    const f = filters(),
      cache = await cached();
    let rows = objects(io, "message")
      .filter((s) => !f.account_id || s.data.account_id === f.account_id)
      .filter((s) => !f.folder_id || s.data.folder_ids.includes(f.folder_id))
      .filter((s) => !f.tag || s.data.local.tags.includes(f.tag))
      .filter((s) => f.archived === "" || s.data.local.archived === (f.archived === "true"))
      .filter((s) => f.is_read === "" || s.data.is_read === (f.is_read === "true"));
    if (f.q) {
      const q = f.q.toLocaleLowerCase();
      rows = rows.filter((s) => {
        const c = cache.find((v) => v.id === s.id && v.version === s.version),
          d = s.data;
        return [
          d.subject,
          d.from?.address,
          ...d.to.map((a) => a.address),
          ...d.local.tags,
          c?.content.text,
          c?.content.html ? htmlText(c.content.html) : null,
        ]
          .filter(Boolean)
          .some((v) => v.toLocaleLowerCase().includes(q));
      });
    }
    rows = rows
      .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
      .filter((s) => !after || s.id > after);
    return {
      items: rows.slice(0, 25),
      has_more: rows.length > 25,
      next_after: rows.length > 25 ? rows[24].id : null,
    };
  }
  async function load(more = false) {
    if (!io.session || io.pending) return;
    const own = io.session,
      ticket = ++listSerial,
      after = more ? next : null;
    let response;
    if (own.offline) response = await offlineList(after);
    else {
      const q = new URLSearchParams();
      for (const [k, v] of Object.entries(filters())) if (v !== "") q.set(k, v);
      q.set("limit", "25");
      if (after) q.set("after", after);
      try {
        response = await io.api("/mail/messages?" + q);
      } catch (error) {
        if (error.code !== "network") throw error;
        offlineChanged(own, true);
        response = await offlineList(after);
      }
    }
    if (own !== io.session || ticket !== listSerial) return;
    if (!Array.isArray(response.items)) throw failure("invalid_mail_list");
    if (!more) $("messages").replaceChildren();
    for (const s of response.items) {
      validateMail(s);
      const d = s.data,
        row = node("li"),
        button = node("button", d.subject || "（无主题）");
      button.onclick = () => open(s).catch(show);
      row.append(
        button,
        node(
          "span",
          accountLabel(d.account_id) +
            " · " +
            (d.from?.address || "未知发件人") +
            " · " +
            (d.received_at || d.sent_at || "时间未知"),
        ),
        node(
          "small",
          [
            d.is_read ? "已读" : "未读",
            d.remote_missing ? "原邮箱已不存在" : "",
            d.content_complete ? "内容已保存" : "内容不完整",
            d.local.archived ? "Hub 已归档" : "",
            d.local.tags.join(" · "),
          ]
            .filter(Boolean)
            .join(" · "),
        ),
      );
      $("messages").append(row);
    }
    if (!$("messages").children.length) $("messages").append(node("li", "没有匹配的邮件。"));
    next = response.has_more ? response.next_after : null;
    $("list-status").textContent = own.offline
      ? "离线结果：摘要与已缓存正文；未缓存正文不参与本机搜索。"
      : "搜索已同步到 Hub 的主题、地址、文本与标签；列表按稳定 ID 分页。";
    controls();
  }
  async function open(snapshot) {
    if (!io.session) return;
    const own = io.session,
      ticket = ++detailSerial;
    let result;
    try {
      result = await content(snapshot);
    } catch (error) {
      if (own !== io.session || ticket !== detailSerial) return;
      if (error.code !== "mail_content_not_cached") throw error;
      result = { mail: snapshot, content: { text: "此版本正文未缓存，请联网读取。", html: "" } };
    }
    if (own !== io.session || ticket !== detailSerial) return;
    const latest = current(io, snapshot.id);
    if (latest && (latest.deleted || latest.version > result.mail.version))
      throw failure("mail_source_changed");
    detail = result;
    renderDetail();
  }
  function renderDetail() {
    if (!detail) return;
    const d = detail.mail.data;
    $("message-detail").hidden = false;
    $("message-subject").textContent = d.subject || "（无主题）";
    $("message-source").textContent =
      accountLabel(d.account_id) +
      " · Hub ID " +
      detail.mail.id +
      " · 原邮箱 ID " +
      d.remote_id +
      " · 版本 " +
      detail.mail.version;
    $("message-addresses").textContent =
      "发件人：" +
      (d.from?.address || "未知") +
      "\n收件人：" +
      d.to.map((a) => a.address).join(", ") +
      (d.cc.length ? "\n抄送：" + d.cc.map((a) => a.address).join(", ") : "");
    $("message-body").textContent =
      detail.content.text || htmlText(detail.content.html) || "（空正文）";
    $("message-completeness").textContent =
      (d.content_complete
        ? "源 API 可取得内容已保存。"
        : "内容尚不完整：" + (d.content_error || "仍有内容或附件待取得")) +
      (!d.mime ? " 此来源没有已保存的原始 MIME。" : " 已保存原始 MIME。") +
      (detail.content.html && !detail.content.text
        ? " 正文由原 HTML 转为纯文本，外部资源未加载。"
        : "");
    const files = $("attachments");
    files.replaceChildren();
    for (const a of d.attachments) {
      const row = node(
        "li",
        a.name +
          " · " +
          a.byte_length +
          " 字节 · " +
          (a.complete
            ? a.reference_url
              ? "外部引用，未保存文件字节"
              : "已保存"
            : "内容未完整保存"),
      );
      if (a.blob) {
        const b = node("button", "下载附件");
        b.onclick = () => download(a.blob, a.name).catch(show);
        row.append(b);
      }
      if (a.reference_url) {
        const link = node("a", "打开外部引用");
        link.href = a.reference_url;
        link.target = "_blank";
        link.rel = "noopener noreferrer";
        row.append(link);
      }
      files.append(row);
    }
    references.render(d.local.links);
    const select = $("move-folder");
    select.replaceChildren();
    for (const folder of objects(io, "folder").filter(
      (f) => !f.data.remote_missing && f.data.account_id === d.account_id,
    ))
      select.append(new Option(folder.data.display_name, folder.id));
    controls();
  }
  async function remoteAction(type) {
    if (!io.online() || !detail) return;
    const s = detail.mail,
      d = s.data;
    if (
      type === "delete" &&
      !confirm("从原邮箱删除此邮件？Hub 会保留来源与已取得内容，操作结果请核对。")
    )
      return;
    await queue(d.account_id, {
      type: type === "read" || type === "unread" ? "set_read" : type,
      message_id: s.id,
      source_version: s.version,
      ...(type === "read" || type === "unread" ? { is_read: type === "read" } : {}),
      ...(type === "move" ? { folder_id: $("move-folder").value } : {}),
    });
  }
  on("filter-account", "change", () => {
    if (selectedAccount !== $("filter-account").value) detailSerial++;
    selectedAccount = $("filter-account").value;
    renderFolders();
    return load();
  });
  on("search-form", "submit", (e) => {
    e.preventDefault();
    return load();
  });
  on("more-messages", "click", () => load(true));
  for (const [kind, id] of [
    ["read", "mark-read"],
    ["unread", "mark-unread"],
    ["move", "move-message"],
    ["delete", "delete-message"],
  ])
    on(id, "click", () => remoteAction(kind));
  for (const [kind, id] of [
    ["reply", "reply"],
    ["reply_all", "reply-all"],
    ["forward", "forward"],
  ])
    on(id, "click", () => compose(kind, detail));
  on("download-html", "click", () => {
    if (detail?.content.html)
      saveFile(new Blob([detail.content.html], { type: "text/plain" }), "original-message.html");
  });
  on(
    "download-mime",
    "click",
    () => detail?.mail.data.mime && download(detail.mail.data.mime.hash, "original-message.eml"),
  );
  on("edit-local", "click", () => {
    if (detail && io.available()) local.open(detail.mail);
  });
  return {
    reset,
    controls,
    renderAccounts,
    load,
    select,
    open,
    content,
    download,
    mountDrafts: local.mountDrafts,
    get accountId() {
      return selectedAccount;
    },
    get detail() {
      return detail;
    },
  };
}
