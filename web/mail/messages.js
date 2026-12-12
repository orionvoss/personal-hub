import { $, node } from "/assets/shared/dom.js";
import { offlineChanged } from "/assets/shared/offline.js";
import { objects, current, validateMail } from "./snapshot.js";
import { on, show, status, failure } from "./session.js";
import { createReferenceList } from "/assets/domains.js";
import { createMessageContent, htmlText, saveFile } from "./content.js";
import { createMailLocalEditor } from "./local-editor.js";
import { createMailReading } from "./reading.js";
import { showMailPane, selectMailRow, renderMailFolders, mailRowButton, mailDisplayZone, mailTimestamp } from "./workspace.js";
import { messageTime, orderMessages } from "./message-order.js";
export { htmlText } from "./content.js";
export { tags, links } from "./fields.js";
export function createMessages({ io, accountLabel }) {
  let listSerial = 0,
    detailSerial = 0,
    selectedAccount = "",
    next = null,
    detail = null,
    requestSnapshot = null,
    returnId = null,
    listMode = null,
    activeFilters = null,
    offlineRows = [],
    listLoading = false;
  const { cached, content, download } = createMessageContent({ io });
  const reading = createMailReading(io);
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
    requestSnapshot = null;
    returnId = null;
    $("mail-reading-request").hidden = true;
    reading.render(null);
    selectedAccount = "";
    references.reset();
    local.reset();
    $("messages").replaceChildren();
    $("message-detail").hidden = true;
    $("attachments").replaceChildren();
    $("message-thread").replaceChildren();
    $("message-subject").textContent = "";
    $("message-source").textContent = "";
    $("message-addresses").textContent = "";
    $("message-completeness").textContent = "";
    $("filter-account").replaceChildren(new Option("所有邮箱", ""));
    $("filter-folder").replaceChildren(new Option("全部文件夹", ""));
    for (const id of ["query", "filter-tag", "filter-read", "filter-archive"]) $(id).value = "";
    $("list-status").textContent = "";
    $("mail-request-heading").textContent = $("mail-request-status").textContent = "";
    $("mail-conditions").textContent = "";
    $("mail-applied").hidden = true;
    document.querySelector(".mail-filter-details").open = false;
    renderMailFolders();
    $("mail-reading-empty").hidden = false;
    $("mail-inbox").dataset.mailPane = "list";
  }
  function controls() {
    const available = io.available?.();
    for (const id of [
      "apply-search",
      "clear-mail-filters",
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
      button.setAttribute("aria-disabled", String(!available || listLoading));
    });
    const online = io.online?.();
    $("edit-local").disabled = !available || !detail;
    $("toggle-local-read").disabled = !online || !detail;
    $("attachments")
      .querySelectorAll("button")
      .forEach((b) => (b.disabled = !online));
    $("download-html").disabled = !detail?.content.html;
    $("download-mime").disabled = !online || !detail?.mail.data.mime;
    $("mail-retry-body").disabled = !io.session || io.accessing;
    reading.controls();
    local.controls();
  }
  function filters(includeText) {
    return {
      account_id: $("filter-account").value,
      folder_id: $("filter-folder").value,
      q: includeText ? $("query").value.trim() : activeFilters?.q || "",
      tag: includeText ? $("filter-tag").value.trim() : activeFilters?.tag || "",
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
    if (selectedAccount !== select.value) cancelReadingRequest();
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
    if (selectedAccount !== accountId) cancelReadingRequest();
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
      .filter((s) => f.is_read === "" || s.data.local.read === (f.is_read === "true"));
    if (f.q) {
      const q = f.q.toLocaleLowerCase();
      rows = rows.filter((s) => {
        const c = cache.find((v) => v.id === s.id && (v.version === s.version || (v.bodyHash && v.bodyHash === s.data.body?.hash))),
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
  async function load(more = false, includeText = false) {
    if (!io.session || io.pending) return;
    const ticket = ++listSerial;
    listLoading = true;
    controls();
    try {
      await loadPage(more, ticket, includeText);
    } finally {
      if (ticket === listSerial) {
        listLoading = false;
        controls();
      }
    }
  }
  async function loadPage(more, ticket, includeText) {
    const own = io.session,
      f = more && activeFilters ? activeFilters : filters(includeText);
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
    const active = document.activeElement;
    const focusedId = active.closest("#messages [data-message-id]")?.dataset.messageId;
    if (!append) $("messages").replaceChildren();
    activeFilters = f;
    const conditions = [];
    for (const [key, id] of [["account_id", "filter-account"], ["folder_id", "filter-folder"],
      ["is_read", "filter-read"], ["archived", "filter-archive"]])
      if (f[key]) conditions.push($(id).selectedOptions[0]?.text || "原筛选项");
    if (f.q) conditions.push("关键词 " + f.q);
    if (f.tag) conditions.push("标签 " + f.tag);
    $("mail-conditions").textContent = conditions.join(" · ");
    $("mail-applied").hidden = !conditions.length;
    listMode = own.offline ? "offline" : "online";
    if (response.offlineRows) offlineRows = response.offlineRows;
    for (const s of response.items) {
      validateMail(s);
      const d = s.data,
        row = node("li"),
        button = node("button"),
        subject = node("span", undefined, "mail-row-subject");
      button.type = "button";
      row.dataset.messageId = s.id;
      row.dataset.unread = String(!d.local.read);
      button.onclick = () => {
        returnId = s.id;
        open(s).catch(show);
      };
      if (!d.local.read) subject.append(node("span", "未读", "mail-unread"));
      subject.append(d.subject || "（无主题）");
      const metadata = node("span", undefined, "mail-row-meta"),
        sender = node("span", d.from?.name || d.from?.address || "未知发件人", "mail-row-sender"),
        { timestamp, label, fallback } = messageTime(d, current(io, d.account_id)?.data),
        time = node("time", timestamp ? label + " · " + mailTimestamp(timestamp) : "无时间", "mail-row-time");
      sender.title = d.from?.address || "未知发件人";
      time.title = timestamp ? label + " " + timestamp + " · " + mailDisplayZone() + (fallback ? " · 主时间缺失，使用备用时间" : "") : "收件与已发时间都缺失，排在列表末尾";
      if (timestamp) time.dateTime = timestamp;
      metadata.append(sender, time);
      button.append(subject, metadata);
      row.append(
        button,
        node(
          "small",
          [
            accountLabel(d.account_id),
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
    selectMailRow(requestSnapshot?.id || detail?.mail.id);
    if (focusedId && !append) (mailRowButton(focusedId) || $("mail-list-heading")).focus();
    $("list-status").textContent = own.offline
      ? notice + "离线副本 · 最新优先；未缓存正文不参与本机搜索。"
      : $("messages").querySelectorAll("[data-message-id]").length + " 封邮件 · 最新优先" + (response.has_more ? " · 可继续加载" : " · 已同步内容");
    controls();
  }
  function cancelReadingRequest() {
    if (!requestSnapshot) return;
    detailSerial++;
    requestSnapshot = null;
    $("mail-reading-request").hidden = true;
    $("message-detail").hidden = !detail;
    $("mail-reading-empty").hidden = !!detail;
    selectMailRow(detail?.mail.id);
  }
  function leaveReading() {
    cancelReadingRequest();
    showMailPane("list", mailRowButton(returnId || detail?.mail.id) || $("mail-list-heading"));
  }
  async function open(snapshot) {
    if (!io.session) return;
    reading.showText();
    const own = io.session,
      ticket = ++detailSerial,
      request = $("mail-reading-request"),
      notice = $("mail-request-status"),
      retry = $("mail-retry-body");
    requestSnapshot = snapshot;
    request.hidden = false;
    $("message-detail").hidden = true;
    $("mail-reading-empty").hidden = true;
    $("mail-request-heading").textContent = snapshot.data.subject || "（无主题）";
    notice.classList.remove("error");
    notice.textContent = "正在读取正文…";
    retry.hidden = true;
    selectMailRow(snapshot.id);
    showMailPane("reading", $("mail-request-heading"));
    let result;
    try {
      result = await content(snapshot);
      if (own !== io.session || ticket !== detailSerial) return;
      const latest = current(io, snapshot.id);
      if (latest && (latest.deleted || latest.version > result.mail.version))
        throw failure("mail_source_changed");
    } catch (error) {
      if (own !== io.session || ticket !== detailSerial) return;
      notice.classList.add("error");
      notice.textContent = error.code === "mail_content_not_cached"
        ? "本机没有缓存这封邮件的正文。联网后可重新读取。"
        : "正文读取失败。" + error.message;
      retry.textContent = own.offline ? "联网并重试正文" : "重试读取正文";
      retry.hidden = false;
      return;
    }
    const moveFocus = request.contains(document.activeElement);
    request.hidden = true;
    requestSnapshot = null;
    detail = result;
    renderDetail();
    if (moveFocus) $("message-subject").focus();
  }
  async function setRead(read) {
    if (!detail || !io.online()) return;
    const selected = detail;
    const result = await io.command(selected.mail.id, selected.mail.version, { type: "set_local_read", read });
    if (result && detail === selected) {
      detail = { ...detail, mail: result.mail };
      renderDetail();
    }
  }
  function renderDetail() {
    if (!detail || requestSnapshot) return;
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
    $("toggle-local-read").textContent = d.local.read ? "标为未读" : "标为已读";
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
    $("message-addresses").textContent =
      "发件人：" +
      (d.from?.address || "未知") +
      "\n收件人：" +
      d.to.map((a) => a.address).join(", ") +
      (d.cc.length ? "\n抄送：" + d.cc.map((a) => a.address).join(", ") : "") +
      (d.bcc?.length ? "\n密送：" + d.bcc.map((a) => a.address).join(", ") : "") +
      "\n收件时间：" + mailTimestamp(d.received_at) +
      "\n已发时间：" + mailTimestamp(d.sent_at) + "（" + mailDisplayZone() + "）";
    reading.render(detail);
    $("message-completeness").textContent =
      (d.content_complete
        ? "源 API 可取得内容已保存。"
        : "内容尚不完整：" + (d.content_error || "仍有内容或附件待取得")) +
      (!d.mime ? " 此来源没有已保存的 MIME。" :
        current(io, d.account_id)?.data.provider === "graph" ? " 已保存 Outlook 提供的 MIME 表示。" : " 已保存来源 MIME。") +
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
          ({ stored: "已保存", reference: "外部引用", missing: "来源内容缺失", too_large: "附件超限" })[a.availability],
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
    controls();
  }
  on("filter-account", "change", () => {
    if (selectedAccount !== $("filter-account").value) cancelReadingRequest();
    selectedAccount = $("filter-account").value;
    renderFolders();
    return load();
  });
  for (const id of ["filter-folder", "filter-read", "filter-archive"]) on(id, "change", () => load());
  on("clear-mail-filters", "click", async () => {
    for (const id of ["query", "filter-tag", "filter-read", "filter-archive", "filter-folder"]) $(id).value = "";
    if (selectedAccount) cancelReadingRequest();
    selectedAccount = $("filter-account").value = "";
    renderFolders();
    await load(false, true);
    $("query").focus();
  });
  on("search-form", "submit", (e) => {
    e.preventDefault();
    return load(false, true);
  });
  on("more-messages", "click", () => load(true));
  on("mail-retry-body", "click", async () => {
    const snapshot = requestSnapshot;
    if (!snapshot || !io.session) return;
    if (io.session.offline) {
      const opener = returnId;
      await io.reconnectOnline();
      if (!io.session || io.session.offline) {
        if (requestSnapshot === snapshot)
          $("mail-request-status").textContent = "联网核对未完成。请检查连接后再试。";
        return;
      }
      returnId = opener;
    }
    const latest = current(io, snapshot.id);
    if (latest?.deleted) {
      $("mail-request-status").textContent = "这封邮件已删除。请返回列表选择其他邮件。";
      $("mail-retry-body").hidden = true;
      $("mail-request-heading").focus();
      return;
    }
    return open(latest || snapshot);
  });
  on("download-html", "click", () => {
    if (detail?.content.html)
      saveFile(new Blob([detail.content.html], { type: "text/plain" }), "original-message.html");
  });
  on(
    "download-mime",
    "click",
    () => detail?.mail.data.mime && download(detail.mail.data.mime.hash, "original-message.eml"),
  );
  on("toggle-local-read", "click", () => setRead(!detail?.mail.data.local.read));
  on("edit-local", "click", () => {
    if (detail && io.available()) local.open(detail.mail);
  });
  return {
    reset,
    controls,
    renderAccounts,
    renderDetail,
    load,
    select,
    open,
    leaveReading,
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
