import { $, node } from "/assets/shared/dom.js";
import { objects, current, validDraft } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { htmlText } from "./content.js";
import { tags, links } from "./fields.js";
import { createReferencePicker } from "/assets/shared/references.js";
import { recipients, formatRecipients, recipientSummary, initialDraft } from "./compose-data.js";
export function createCompose({ io, queue, accountLabel, getAccount }) {
  let editing = null,
    attachments = [],
    serial = 0;
  const fields = ["to", "cc", "bcc", "subject", "body", "tags", "links"];
  const typedFields = ["to", "cc", "bcc", "tags", "links"];
  const references = createReferencePicker({ io, target: $("compose-links") });
  function reset() {
    serial++;
    editing = null;
    attachments = [];
    for (const f of fields) $("compose-" + f).value = "";
    references.reset();
    $("compose-files").value = "";
    $("compose-account").replaceChildren();
    $("compose-meta").textContent = "";
    $("compose-attachments").replaceChildren();
    $("hub-drafts").replaceChildren();
    if ($("compose-dialog").open) $("compose-dialog").close();
  }
  function controls() {
    const enabled = io.available?.(),
      online = io.online?.(),
      account = current(io, $("compose-account").value),
      cloud = account?.data.provider === "cloud_mail";
    $("new-message").disabled = !enabled || !objects(io, "account").length;
    for (const f of fields) $("compose-" + f).disabled = !enabled || !editing;
    $("compose-account").disabled = !enabled || !editing || editing?.mode !== "new";
    $("compose-files").disabled = !online || !editing;
    for (const id of ["save-hub-draft", "send-message", "remote-draft", "delete-hub-draft"])
      $(id).disabled = !online || !editing;
    $("save-local-draft").disabled = !enabled || !editing;
    $("delete-hub-draft").hidden = !editing?.snapshot;
    $("remote-draft").hidden = !["graph", "gmail"].includes(account?.data.provider);
    $("cc-row").hidden = cloud && !$("compose-cc").value;
    $("bcc-row").hidden = cloud && !$("compose-bcc").value;
    $("compose-recipients-more").hidden = cloud && !$("compose-cc").value && !$("compose-bcc").value;
    $("compose-capabilities").textContent = cloud
      ? "cloud-mail：草稿仅保存在 Hub，不支持 Cc/Bcc、回复全部或远端草稿。附件最多 10 个，每个 2 MiB；离线不能新增附件。"
      : account?.data.provider === "hosted"
        ? "自建邮箱：草稿保存在 Hub；明确发送后由服务器投递队列接管。附件最多 10 个，每个 2 MiB。"
        : "可明确保存到原邮箱草稿。附件最多 10 个，每个 2 MiB；离线不能新增附件。";
    $("compose-attachments")
      .querySelectorAll("button")
      .forEach((b) => (b.disabled = !enabled));
    $("hub-drafts")
      .querySelectorAll("button")
      .forEach((b) => (b.disabled = !enabled));
    $("compose-close").disabled = !!io.preparing;
    references.controls();
  }
  function capture() {
    if (!editing) return null;
    const values = Object.fromEntries(fields.map((f) => [f, $("compose-" + f).value]));
    return {
      id: editing.draftId,
      entityId: editing.id,
      createId: editing.id,
      snapshot: editing.snapshot,
      form: {
        account_id: $("compose-account").value,
        mode: editing.mode,
        source_message_id: editing.source,
        values,
        // Keep only unchanged structured fields. The draft manager clones this
        // bounded map before autosave; repeated captures never nest old records.
        typedFields: Object.fromEntries(
          typedFields
            .filter((f) => editing.typedFields[f]?.text === values[f])
            .map((f) => [f, editing.typedFields[f].value]),
        ),
        attachments: structuredClone(attachments),
      },
    };
  }
  function data() {
    const c = capture().form,
      v = c.values;
    const field = (name, parse) =>
      Object.hasOwn(c.typedFields, name) ? structuredClone(c.typedFields[name]) : parse(v[name]);
    const d = {
      account_id: c.account_id,
      mode: c.mode,
      source_message_id: c.source_message_id,
      to: field("to", recipients),
      cc: field("cc", recipients),
      bcc: field("bcc", recipients),
      subject: v.subject,
      body_text: v.body,
      attachments: structuredClone(attachments),
      tags: field("tags", tags),
      links: field("links", links),
    };
    if (!validDraft(d))
      throw new Error(
        "请核对收件人、标签、关联和正文限制；正文最多 64 KiB，附件最多 10 个，每个 2 MiB。",
      );
    const account = current(io, d.account_id);
    if (!account || account.kind !== "account") throw new Error("请选择来源邮箱。");
    if (
      account.data.provider === "cloud_mail" &&
      (d.cc.length || d.bcc.length || d.mode === "reply_all")
    )
      throw new Error("此 cloud-mail 来源不支持 Cc/Bcc 或回复全部，请清空不支持的收件栏。");
    return d;
  }
  function fill(d) {
    $("compose-account").replaceChildren();
    for (const a of objects(io, "account"))
      $("compose-account").append(
        new Option(a.data.label + (a.data.address ? " · " + a.data.address : ""), a.id),
      );
    $("compose-account").value = d.account_id;
    for (const f of ["to", "cc", "bcc"]) $("compose-" + f).value = formatRecipients(d[f]);
    $("compose-subject").value = d.subject;
    $("compose-body").value = d.body_text;
    $("compose-tags").value = d.tags.join(", ");
    $("compose-links").value = d.links.map((v) => v.kind + ":" + v.id).join("\n");
    editing.typedFields = Object.fromEntries(
      typedFields.map((f) => [f, { text: $("compose-" + f).value, value: structuredClone(d[f]) }]),
    );
    attachments = structuredClone(d.attachments);
    renderAttachments();
  }
  function install(snapshot, draftData, record) {
    editing = {
      id: record?.entityId || snapshot?.id || crypto.randomUUID(),
      snapshot: snapshot ? structuredClone(snapshot) : null,
      draftId: record?.id || crypto.randomUUID(),
      mode: draftData.mode,
      source: draftData.source_message_id,
      revision: 0,
      typedFields: {},
    };
    fill(draftData);
    if (record) {
      for (const f of fields) $("compose-" + f).value = record.form.values[f];
      $("compose-account").value = record.form.account_id;
      // Older drafts omit this optional local metadata and retain their original
      // text parsing behavior. Restored values are still checked by validDraft.
      editing.typedFields = Object.fromEntries(
        typedFields
          .filter((f) => Array.isArray(record.form.typedFields?.[f]))
          .map((f) => [f, {
            text: record.form.values[f],
            value: structuredClone(record.form.typedFields[f]),
          }]),
      );
      attachments = structuredClone(record.form.attachments);
      renderAttachments();
    }
    $("compose-meta").textContent =
      "Hub 草稿 " + editing.id + " · 原版本 " + (snapshot?.version || 0) + " · 保存与发送相互独立";
    $("compose-recipients-more").open = !!($("compose-cc").value || $("compose-bcc").value);
    $("compose-attachment-details").open = attachments.length > 0;
    $("compose-organize").open = !!($("compose-tags").value || $("compose-links").value);
    $("compose-dialog").showModal();
    io.drafts.begin("mail-compose");
    controls();
  }
  async function open(mode = "new", message = null, snapshot = null, conflict = null) {
    if (!io.available()) return;
    const own = io.session,
      ticket = ++serial;
    io.preparing = true;
    io.lock();
    try {
      io.drafts.autoSave("mail-compose");
      await io.drafts.flush();
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own !== io.session || ticket !== serial || !io.available()) return;
    if (conflict) {
      const operation = current(io, conflict.id),
        d = operation?.data,
        hostedRecovery = current(io, d?.account_id)?.data.provider === "hosted"
          && ["unknown", "failed"].includes(d?.state) && d?.action.type === "send";
      if (
        operation?.kind !== "operation" ||
        operation.deleted ||
        operation.version !== conflict.version ||
        (d.state !== "conflict" && !hostedRecovery) ||
        !["send", "save_draft"].includes(d.action.type) ||
        !d.frozen_draft
      )
        throw new Error("此冲突操作已变化，请刷新并重新核对。");
      const draft = structuredClone(d.frozen_draft);
      draft.mode = "new";
      draft.source_message_id = null;
      if (hostedRecovery) {
        // Some recipients may already have received the original. A new draft
        // requires explicit selection after the user checks the queue and DSN.
        draft.to = [];
        draft.cc = [];
        draft.bcc = [];
      }
      install(null, draft);
      $("compose-meta").textContent +=
        hostedRecovery
          ? " · 已清空全部收件地址。请先核对原投递与退信，再只填写需要重发的地址；原任务保留，新草稿尚未发送。"
          : " · 从冲突内容另建的独立新邮件；原远端草稿和原冲突保留，尚未保存或发送。";
      if (hostedRecovery) status("原邮件可能已被部分收件人接收。新草稿已清空收件、抄送和密送，请核对投递结果后填写。");
      return;
    }
    if (snapshot) {
      install(snapshot, snapshot.data);
      return;
    }
    const accountId =
      message?.mail.data.account_id || getAccount() || objects(io, "account")[0]?.id;
    if (!accountId) throw new Error("请先添加来源邮箱。");
    const { draft, omittedAttachments } = initialDraft({
      accountId,
      mode,
      message: message?.mail || null,
      text: message ? message.content.text || htmlText(message.content.html) : "",
      ownAddress: current(io, accountId)?.data.address,
    });
    install(null, draft);
    if (omittedAttachments)
      status("转发仅附带已保存且符合大小限制的前 10 个附件，请核对附件列表。", true);
  }
  function input() {
    if (editing) {
      editing.revision++;
      io.drafts.autoSave("mail-compose");
    }
  }
  function renderAttachments() {
    const list = $("compose-attachments");
    list.replaceChildren();
    attachments.forEach((a, index) => {
      const row = node("li", a.name + " · " + a.bytes + " 字节 · 已存入 Hub，尚未发送"),
        remove = node("button", "移除此附件引用");
      remove.type = "button";
      remove.onclick = () => {
        if (!io.available()) return;
        attachments.splice(index, 1);
        renderAttachments();
        input();
      };
      row.append(remove);
      list.append(row);
    });
    controls();
  }
  async function upload() {
    if (!io.online() || !editing) return;
    const files = [...$("compose-files").files];
    $("compose-files").value = "";
    if (files.length + attachments.length > 10) throw new Error("每封邮件最多 10 个附件。");
    if (files.some((f) => f.size > 2097152)) throw new Error("单附件最多 2 MiB。");
    const own = io.session,
      item = editing,
      ticket = serial;
    io.preparing = true;
    io.lock();
    try {
      for (const file of files) {
        const response = await io.binary("/mail/blobs", { method: "POST", body: file }),
          value = await response.json();
        if (own !== io.session || item !== editing || ticket !== serial) return;
        if (!/^[a-f0-9]{64}$/.test(value.hash) || value.bytes !== file.size)
          throw new Error("附件保存回执无效。");
        attachments.push({
          hash: value.hash,
          bytes: value.bytes,
          name: file.name,
          content_type: file.type || "application/octet-stream",
        });
        renderAttachments();
        input();
      }
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function save() {
    if (!io.available() || !editing) return;
    const own = io.session,
      item = editing,
      revision = item.revision,
      draftData = data();
    io.preparing = true;
    io.lock();
    let record;
    try {
      record = await io.drafts.saveCurrent("mail-compose");
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own !== io.session || item !== editing || revision !== item.revision) return;
    if (own.offline) {
      status("本机草稿已保存，未发送或上传为 Hub 草稿。");
      return;
    }
    return io.command(
      item.id,
      item.snapshot?.version || 0,
      { type: item.snapshot ? "replace_draft" : "create_draft", data: draftData },
      { draftId: record.id, draftRevision: record.revision },
    );
  }
  async function send(remoteDraft = false) {
    if (!io.online() || !editing) return;
    const d = data();
    if (!remoteDraft && !d.to.length && !d.cc.length && !d.bcc.length)
      throw new Error("发送前请在收件人、抄送或密送中填写至少一个地址。");
    const result = await save();
    if (!result || !io.online()) return;
    await queue(
      result.mail.data.account_id,
      remoteDraft
        ? { type: "save_draft", draft_id: result.mail.id, draft_version: result.mail.version }
        : {
            type: "send",
            draft_id: result.mail.id,
            draft_version: result.mail.version,
            retry_of: null,
            duplicate_warning_ack: false,
          },
    );
  }
  async function remove() {
    if (!io.online() || !editing?.snapshot) return;
    if (!confirm("删除此 Hub 草稿？不会删除原邮箱中的草稿或已发送邮件。")) return;
    const own = io.session,
      item = editing;
    const result = await io.command(item.id, item.snapshot.version, { type: "delete_draft" });
    if (result && own === io.session && editing === item) {
      editing = null;
      $("compose-dialog").close();
    }
  }
  function confirmed(result, item) {
    if (
      !editing ||
      result.mail?.id !== editing.id ||
      result.mail.kind !== "draft" ||
      result.mail.deleted
    )
      return;
    if (item.body?.operation?.type?.endsWith("draft")) {
      editing.snapshot = structuredClone(result.mail);
      editing.draftId = crypto.randomUUID();
      editing.revision = 0;
      $("compose-meta").textContent =
        "Hub 草稿 " + editing.id + " · 已确认版本 " + result.mail.version;
      io.drafts.begin("mail-compose");
    }
  }
  function render(accountId = "") {
    const list = $("hub-drafts");
    list.replaceChildren();
    for (const draft of objects(io, "draft").filter(
      (s) => !accountId || s.data.account_id === accountId,
    )) {
      const row = node("li"),
        button = node("button", draft.data.subject || "（无主题草稿）");
      button.onclick = () => open("new", null, draft).catch(show);
      row.append(
        button,
        node(
          "span",
          accountLabel(draft.data.account_id) +
            " · Hub 版本 " +
            draft.version +
            " · " +
            recipientSummary(draft.data),
        ),
      );
      list.append(row);
    }
    if (!list.children.length) list.append(node("li", "没有 Hub 草稿。本机未提交草稿可在状态详情恢复。"));
    controls();
  }
  function mountDrafts() {
    io.drafts.register("mail-compose", {
      capture,
      restore: async (record) => {
        const f = record.form,
          d = {
            account_id: f.account_id,
            mode: f.mode,
            source_message_id: f.source_message_id,
            to: [],
            cc: [],
            bcc: [],
            subject: "",
            body_text: "",
            attachments: f.attachments,
            tags: [],
            links: [],
          };
        install(record.snapshot, d, record);
      },
      label: (record) => "邮件草稿 · " + (record.form.values.subject || "无主题"),
    });
  }
  on("new-message", "click", () => open());
  on("compose-account", "change", () => {
    input();
    controls();
  });
  on("compose-files", "change", upload);
  on("save-hub-draft", "click", save);
  on("save-local-draft", "click", () => io.drafts.saveCurrent("mail-compose"));
  on("send-message", "click", () => send());
  on("remote-draft", "click", () => send(true));
  on("delete-hub-draft", "click", remove);
  $("compose-form").addEventListener("submit", (e) => e.preventDefault());
  $("compose-form").addEventListener("input", input);
  $("compose-form").addEventListener("change", input);
  on("compose-close", "click", async () => {
    io.drafts.autoSave("mail-compose");
    await io.drafts.flush();
    editing = null;
    for (const f of fields) $("compose-" + f).value = "";
    $("compose-dialog").close();
  });
  $("compose-dialog").addEventListener("cancel", (e) => {
    e.preventDefault();
    $("compose-close").click();
  });
  return {
    reset,
    controls,
    render,
    open,
    mountDrafts,
    confirmed,
    openIndependentDraft: (operation) => open("new", null, null, operation),
  };
}
