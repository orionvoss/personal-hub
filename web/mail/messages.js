import { $, node } from "/assets/shared/dom.js";
import { offlineChanged } from "/assets/shared/offline.js";
import { objects, current, validateMail } from "./snapshot.js";
import { on, show, status, failure } from "./session.js";
import { createReferenceList } from "/assets/shared/references.js";
import { createMessageContent, htmlText, saveFile } from "./content.js";
import { createMailLocalEditor } from "./local-editor.js";
import { showMailPane, selectMailRow, renderMailFolders, mailTimestamp } from "./workspace.js";
import { messageTime, orderMessages } from "./message-order.js";
export { htmlText } from "./content.js";
export { tags, links } from "./fields.js";
export function createMessages({ io, accountLabel, queue, compose }) {
  let listSerial = 0,
    detailSerial = 0,
    selectedAccount = "",
    next = null,
    detail = null,
    listMode = null,
    activeFilters = null,
    offlineRows = [],
    listLoading = false;
  const { cached, content, download } = createMessageContent({ io });
  const local = createMailLocalEditor({ io });
  const linksList = node("ul");
  $("message-detail").append(node("h3", "关联"), linksList);
  const references = createReferenceList({ io, container: linksList });
  function reset() {
    listSerial++;
    detailSerial++;
    next = null;
    listMode = null;
    activeFilters = null;
    offlineRows = [];
    listLoading = false;
    detail = null;
    selectedAccount = "";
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
    $("filter-account").replaceChildren(new Option("所有邮箱", ""));
    $("filter-folder").replaceChildren(new Option("全部文件夹", ""));
    $("move-folder").replaceChildren();
    for (const id of ["query", "filter-tag", "filter-read", "filter-archive"]) $(id).value = "";
    $("list-status").textContent = "";
    renderMailFolders();
    $("mail-reading-empty").hidden = false;
    $("mail-inbox").dataset.mailPane = "list";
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
      $(id).disabled = !available || listLoading;
    $("more-messages").hidden = !next;
    $("mail-folder-list").querySelectorAll("button").forEach((button) => {
      button.disabled = !available || listLoading;
    });
    const online = io.online?.(),
      account = detail ? current(io, detail.mail.data.account_id) : null,
      graph = ["graph", "gmail", "hosted"].includes(account?.data.provider);
    for (const id of ["reply", "forward", "edit-local"]) $(id).disabled = !available || !detail;
    $("reply-all").hidden = !graph;
    $("reply-all").disabled = !available || !detail;
    $("mark-unread").hidden = !graph;
    $("move-row").hidden = !graph;
    $("move-message").textContent = account?.data.provider === "gmail" ? "添加标签 / 归档" : "明确移动";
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
    renderMailFolders();
  }
  async function select(accountId) {
    if (selectedAccount !== accountId) detailSerial++;
    selectedAccount = accountId;
    $("filter-account").value = accountId;
    renderFolders();
    await load();
    showMailPane("list");
  }
  async function offlineList(after, f) {
    if (after) return offlinePage(after);
    const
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
          ...d.cc.map((a) => a.address),
          ...(d.bcc || []).map((a) => a.address),
          ...d.local.tags,
          c?.content.text,
          c?.content.html ? htmlText(c.content.html) : null,
        ]
          .filter(Boolean)
          .some((v) => v.toLocaleLowerCase().includes(q));
      });
    }
    const sorted = orderMessages(rows, (id) => current(io, id)?.data);
    return { ...offlinePage(0, sorted), offlineRows: sorted };
  }
  function offlinePage(offset, rows = offlineRows) {
    return {
      items: rows.slice(offset, offset + 25),
      has_more: rows.length > offset + 25,
      next_after: rows.length > offset + 25 ? offset + 25 : null,
    };
  }
  async function load(more = false) {
    if (!io.session || io.pending) return;
    const ticket = ++listSerial;
    listLoading = true;
    controls();
    try {
      await loadPage(more, ticket);
    } finally {
      if (ticket === listSerial) {
        listLoading = false;
        controls();
      }
    }
  }
  async function loadPage(more, ticket) {
    const own = io.session,
      f = more && activeFilters ? activeFilters : filters();
    let append = more && listMode === (own.offline ? "offline" : "online"),
      after = append ? next : null,
      notice = "";
    $("list-status").textContent = "正在读取邮件…";
    let response;
    if (own.offline) response = await offlineList(after, f);
    else {
      const q = new URLSearchParams();
      for (const [k, v] of Object.entries(f)) if (v !== "") q.set(k, v);
      q.set("limit", "25");
      if (after) q.set("after", after);
      try {
        response = await io.api("/mail/messages?" + q);
      } catch (error) {
        if (own !== io.session || ticket !== listSerial) return;
        if (error.code === "mail_list_changed") {
          next = null;
          controls();
          $("list-status").textContent = "邮件已变化，现有列表尚待更新。请点击查找或刷新，从最新邮件重新读取。";
          return;
        }
        if (error.code !== "network") {
          if (own === io.session && ticket === listSerial)
            $("list-status").textContent = "邮件读取未完成，请核对状态后重试。";
          throw error;
        }
        offlineChanged(own, true);
        append = false;
        notice = "连接已断开，列表已从本机副本重新开始。";
        response = await offlineList(null, f);
      }
    }
    if (own !== io.session || ticket !== listSerial) return;
    if (!Array.isArray(response.items)) throw failure("invalid_mail_list");
    if (!append) $("messages").replaceChildren();
    activeFilters = f;
    listMode = own.offline ? "offline" : "online";
    if (response.offlineRows) offlineRows = response.offlineRows;
    for (const s of response.items) {
      validateMail(s);
      const d = s.data,
        row = node("li"),
        button = node("button", d.subject || "（无主题）");
      row.dataset.messageId = s.id;
      row.dataset.unread = String(!d.is_read);
      button.onclick = () => open(s).catch(show);
      const metadata = node("div", undefined, "mail-row-meta"),
        sender = node("span", d.from?.name || d.from?.address || "未知发件人", "mail-row-sender"),
        { timestamp, label, fallback } = messageTime(d, current(io, d.account_id)?.data),
        time = node("time", timestamp ? label + " · " + mailTimestamp(timestamp) : "无时间", "mail-row-time");
      sender.title = d.from?.address || "未知发件人";
      time.title = timestamp ? label + " " + timestamp + " · 香港时间" + (fallback ? " · 主时间缺失，使用备用时间" : "") : "收件与已发时间都缺失，排在列表末尾";
      if (timestamp) time.dateTime = timestamp;
      metadata.append(sender, time);
      row.append(
        button,
        metadata,
        node(
          "small",
          [
            accountLabel(d.account_id),
            d.is_read ? "已读" : "未读",
            d.remote_missing ? "原邮箱已不存在" : "",
            d.content_complete ? "" : "内容不完整",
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
    selectMailRow(detail?.mail.id);
    $("list-status").textContent = own.offline
      ? notice + "离线副本 · 最新优先；未缓存正文不参与本机搜索。"
      : $("messages").querySelectorAll("[data-message-id]").length + " 封邮件 · 最新优先" + (response.has_more ? " · 可继续加载" : " · 已同步内容");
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
    showMailPane("reading", true);
  }
  function renderDetail() {
    if (!detail) return;
    const d = detail.mail.data;
    const related = $("message-thread");
    related.replaceChildren();
    if (d.thread_id) {
      related.append(node("summary", "同一会话 · 已同步邮件"));
      for (const s of orderMessages(objects(io, "message").filter((s) => s.data.account_id === d.account_id && s.data.thread_id === d.thread_id), (id) => current(io, id)?.data)) {
        const b = node("button", s.data.subject || "（无主题）");
        b.disabled = s.id === detail.mail.id;
        b.onclick = () => open(s).catch(show);
        related.append(b);
      }
    }
    related.hidden = !d.thread_id;
    $("message-detail").hidden = false;
    $("mail-reading-empty").hidden = true;
    selectMailRow(detail.mail.id);
    $("message-subject").textContent = d.subject || "（无主题）";
    $("message-source").textContent =
      accountLabel(d.account_id) +
      " · Hub ID " +
      detail.mail.id +
      " · 原邮箱 ID " +
      d.remote_id +
      " · 版本 " +
      detail.mail.version;
    const labels = d.folder_ids.map((id) => current(io, id)?.data?.display_name).filter(Boolean);
    if (labels.length) $("message-source").textContent += " · " + labels.join(" / ");
    if (current(io, d.account_id)?.data.provider === "gmail") $("message-source").textContent += "。添加标签保留其他标签；全部邮件用于移除收件箱标签，垃圾箱用于删除。";
    $("message-addresses").textContent =
      "发件人：" +
      (d.from?.address || "未知") +
      "\n收件人：" +
      d.to.map((a) => a.address).join(", ") +
      (d.cc.length ? "\n抄送：" + d.cc.map((a) => a.address).join(", ") : "") +
      (d.bcc?.length ? "\n密送：" + d.bcc.map((a) => a.address).join(", ") : "") +
      "\n收件时间：" + mailTimestamp(d.received_at) +
      "\n已发时间：" + mailTimestamp(d.sent_at) + "（香港时间）";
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
    files.closest("details").open = d.attachments.length > 0;
    references.render(d.local.links);
    const select = $("move-folder");
    select.replaceChildren();
    for (const folder of objects(io, "folder").filter(
      (f) => !f.data.remote_missing && f.data.account_id === d.account_id &&
        (current(io, d.account_id)?.data.provider !== "gmail" || ["ALL_MAIL", "INBOX", "TRASH", "SPAM"].includes(f.data.remote_id) || f.data.remote_id.startsWith("Label_")),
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
  on("filter-folder", "change", () => load());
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
