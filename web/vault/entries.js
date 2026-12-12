import { $ } from "/assets/shared/dom.js";
import { encryptItem, decryptItem, generatePassword } from "./crypto.js";
import { fields, empty, capture, fill, entryFeedback, setPasswordVisible } from "./entry-form.js";
import { createEntryLists } from "./entry-lists.js";
import { notice, show, on } from "./session.js";
export function createEntries({ io, secrets, drafts, changed }) {
  let editing = null,
    timer = null,
    autosaves = Promise.resolve(),
    opener = null;
  const lists = createEntryLists({
    io,
    secrets,
    drafts,
    available,
    open,
    restore,
    controls,
    changed,
  });
  const { render, renderDrafts } = lists;
  function available() {
    return (
      secrets.unlocked &&
      io.session &&
      !io.session.syncIncomplete &&
      !io.pending &&
      !io.busy &&
      !io.accessing &&
      !io.preparing &&
      !io.session.syncing
    );
  }
  function reset() {
    clearTimeout(timer);
    timer = null;
    editing = null;
    opener = null;
    lists.invalidate();
    if ($("entry-dialog").open) $("entry-dialog").close();
    for (const field of fields) $("entry-" + field).value = "";
    setPasswordVisible(false);
    $("entry-meta").textContent = "";
    entryFeedback("");
    passwordFeedback("");
    $("search").value = "";
    $("tag-filter").value = "";
    $("entry-list").replaceChildren();
    $("draft-list").replaceChildren();
    $("draft-count").textContent = "";
  }
  function controls() {
    const enabled = available();
    $("new-entry").setAttribute("aria-disabled", String(!enabled));
    for (const id of ["search", "tag-filter"]) $(id).disabled = !enabled;
    for (const field of fields) $("entry-" + field).disabled = !enabled;
    for (const id of [
      "save-cipher-draft",
      "generate-password",
      "reveal-password",
      "copy-password",
      "password-length",
    ])
      $(id).disabled = !enabled || !editing;
    $("submit-entry").disabled =
      !enabled || !editing || !!io.session?.offline || !!io.session?.baseline;
    $("delete-entry").hidden = !editing?.baseSnapshot;
    $("delete-entry").disabled = !enabled || !!io.session?.offline || !!io.session?.baseline;
    const entryWrite = editing && io.pending?.draftId === editing.draftId;
    $("retry-entry").hidden = !entryWrite || !io.writeResultUnknown();
    $("retry-entry").disabled = !!io.busy || !!io.session?.offline || !!io.accessing;
    if (entryWrite && io.busy && io.writeProgress) {
      entryFeedback(io.writeProgress === "正在同步" ? "正在确认并同步密文…" : "正在提交密文…");
    }
    $("close-entry").disabled = !!io.preparing;
    for (const id of ["entry-list", "draft-list"])
      for (const button of $(id).querySelectorAll("button")) {
        button.setAttribute("aria-disabled", String(!enabled));
        if (button.dataset.draftAction === "restore") {
          const label = secrets.unlocked ? "恢复草稿" : "解锁后恢复草稿";
          if (button.textContent !== label) button.textContent = label;
        }
      }
  }
  function install(snapshot, plain, draft, trigger) {
    if (!available()) return;
    opener = trigger;
    editing = {
      entityId: draft?.entityId || snapshot?.id || crypto.randomUUID(),
      baseSnapshot: snapshot ? structuredClone(snapshot) : null,
      draftId: draft?.id || crypto.randomUUID(),
      draftRevision: draft?.revision || 0,
      revision: 0,
      savedRevision: 0,
    };
    fill(plain);
    $("vault-entry-options").open = !!(plain.note || plain.links.length);
    $("entry-heading").textContent = draft ? "恢复加密草稿" : snapshot ? "编辑密码条目" : "新建密码条目";
    setPasswordVisible(false);
    passwordFeedback("");
    $("entry-meta").textContent =
      "条目 " +
      editing.entityId +
      " · 原版本 " +
      (snapshot?.version || 0) +
      (draft ? " · 本机草稿，提交仍使用原共同版本" : "");
    entryFeedback(draft ? "已恢复本机加密草稿。" : "编辑时自动保存本机加密草稿。");
    $("entry-dialog").showModal();
    controls();
    $("entry-title").focus();
  }
  async function open(id, trigger) {
    if (!available()) return;
    const token = secrets.ticket();
    io.preparing = true;
    io.lock();
    try {
      await flushCurrent();
      secrets.assert(token);
    } finally {
      io.preparing = false;
      io.lock();
    }
    if (!available()) return;
    const record = id ? secrets.entries.get(id) : null;
    if (record?.error) throw new Error("此条目无法认证解密，不能编辑或覆盖。");
    install(record?.snapshot || null, record?.plain || empty(), null, trigger);
  }
  async function saveCurrent({ quiet = false } = {}) {
    if (!editing || !secrets.unlocked) return null;
    const current = editing,
      revision = current.revision,
      token = secrets.ticket(),
      key = secrets.key,
      header = secrets.header;
    if (current.savedRevision === revision && current.draftRevision)
      return (await drafts.list()).find((d) => d.id === current.draftId) || null;
    let plain;
    try {
      plain = capture();
    } catch (error) {
      if (quiet) {
        entryFeedback("草稿尚未加密保存。请修正网址或字段格式。锁定会清除未保存的明文。", true);
        return null;
      }
      throw error;
    }
    const candidate = await encryptItem(key, header.data, current.entityId, plain);
    const guard = () =>
      secrets.valid(token) && editing === current && current.revision === revision;
    if (!guard()) return null;
    const record = await drafts.save(
      {
        id: current.draftId,
        entityId: current.entityId,
        baseSnapshot: current.baseSnapshot,
        candidate,
      },
      guard,
    );
    if (guard()) {
      current.savedRevision = revision;
      current.draftRevision = record.revision;
      entryFeedback("已保存本机加密草稿（修订 " + record.revision + "）。");
      await renderDrafts();
    }
    return record;
  }
  function schedule() {
    if (!editing || !secrets.unlocked) return;
    editing.revision++;
    entryFeedback("草稿尚未加密保存。锁定会清除未保存的明文。");
    clearTimeout(timer);
    timer = setTimeout(() => {
      autosaves = autosaves
        .then(() => saveCurrent({ quiet: true }))
        .catch((error) => {
          if (secrets.unlocked && editing) entryFeedback("本机草稿保存失败。" + error.message, true);
        });
    }, 250);
  }
  async function flushCurrent() {
    clearTimeout(timer);
    timer = null;
    await autosaves;
    if (editing && editing.revision !== editing.savedRevision) await saveCurrent();
  }
  async function explicitSave(submit) {
    if (!available() || !editing) return;
    if (submit && !$("entry-title").value.trim()) {
      entryFeedback("提交前请填写条目标题。", true);
      $("entry-title").focus();
      return;
    }
    const current = editing,
      token = secrets.ticket();
    io.preparing = true;
    entryFeedback("正在加密保存本机草稿…");
    io.lock();
    let record;
    try {
      await flushCurrent();
      record = (await drafts.list()).find((r) => r.id === current.draftId);
      if (!record) record = await saveCurrent();
      secrets.assert(token);
    } catch (error) {
      if (editing === current) entryFeedback("本机草稿保存失败。" + error.message, true);
      return;
    } finally {
      io.preparing = false;
      io.lock();
      if (editing === current && document.activeElement === document.body)
        $(submit ? "submit-entry" : "save-cipher-draft").focus();
    }
    if (editing !== current || !record) return;
    if (!submit) {
      entryFeedback("已保存本机加密草稿。");
      return;
    }
    const path = current.baseSnapshot ? "/vault/items/" + current.entityId : "/vault/items";
    await finishSubmit(io.commit(
      path,
      current.baseSnapshot ? "PUT" : "POST",
      {
        request_id: crypto.randomUUID(),
        base_version: current.baseSnapshot?.version || 0,
        ...(!current.baseSnapshot ? { id: current.entityId } : {}),
        data: record.candidate,
      },
      undefined,
      { draftId: record.id, draftRevision: record.revision },
    ), current);
  }
  async function finishSubmit(operation, current) {
    const result = await operation;
    if (result || editing !== current) return;
    if (io.writeResultUnknown()) {
      entryFeedback("服务器结果待确认。原请求已保留，请联网后原样重试。", true);
    } else if (!$("entry-save-state").classList.contains("error")) {
      entryFeedback("提交未完成。本机加密草稿已保留，请重试。", true);
    }
    if (document.activeElement === document.body)
      $($("retry-entry").hidden ? "submit-entry" : "retry-entry").focus();
  }
  async function remove() {
    if (!available() || !editing?.baseSnapshot || io.session.offline) return;
    if (!confirm("删除此密码条目？原 ID 将保留删除历史，不能直接复活。")) return;
    const current = editing,
      token = secrets.ticket();
    io.preparing = true;
    io.lock();
    let record;
    try {
      await flushCurrent();
      secrets.assert(token);
      record = await drafts.save(
        {
          id: current.draftId,
          entityId: current.entityId,
          baseSnapshot: current.baseSnapshot,
          candidate: null,
          deleted: true,
        },
        () => secrets.valid(token) && editing === current,
      );
    } finally {
      io.preparing = false;
      io.lock();
    }
    if (editing !== current || !secrets.valid(token)) return;
    await io.commit(
      "/vault/items/" + current.entityId,
      "DELETE",
      { request_id: crypto.randomUUID(), base_version: current.baseSnapshot.version },
      undefined,
      { draftId: record.id, draftRevision: record.revision },
    );
  }
  async function restore(record, trigger) {
    if (!available()) return;
    const token = secrets.ticket();
    if (record.deleted) {
      notice("这是未确认的删除草稿。请打开对应原条目核对后再次明确删除；不会自动发送。", true);
      return;
    }
    io.preparing = true;
    io.lock();
    let plain;
    try {
      await flushCurrent();
      secrets.assert(token);
      plain = await decryptItem(
        secrets.key,
        secrets.header.data,
        record.entityId,
        record.candidate,
      );
      secrets.assert(token);
    } finally {
      io.preparing = false;
      io.lock();
    }
    install(record.baseSnapshot, plain, record, trigger);
  }
  function closeEditor() {
    const dialog = $("entry-dialog"), trigger = opener;
    opener = null;
    editing = null;
    for (const field of fields) $("entry-" + field).value = "";
    setPasswordVisible(false);
    dialog.close();
    const { entryId, entryAction, draftId, draftAction } = trigger?.dataset || {};
    const replacement = entryId
      ? [...$("entry-list").querySelectorAll("[data-entry-id]")].find((control) =>
          control.dataset.entryId === entryId && control.dataset.entryAction === entryAction)
      : draftId
        ? [...$("draft-list").querySelectorAll("[data-draft-id]")].find((control) =>
            control.dataset.draftId === draftId && control.dataset.draftAction === draftAction)
        : trigger;
    if (secrets.unlocked) (replacement?.getClientRects().length ? replacement : $("new-entry")).focus();
  }
  function confirmed(_result, item) {
    if (editing && item.draftId === editing.draftId) closeEditor();
  }
  function rejected(error, item) {
    if (editing && item?.draftId === editing.draftId) {
      entryFeedback(error.message + " 本机加密草稿已保留。", true);
    }
  }
  function passwordFeedback(text, error = false) {
    const status = $("password-tool-status");
    status.textContent = text;
    status.classList.toggle("error", error);
  }
  on("new-entry", "click", (event) => open(null, event.currentTarget));
  on("search", "input", render);
  on("tag-filter", "input", render);
  $("entry-form").addEventListener("input", schedule);
  $("entry-form").addEventListener("change", schedule);
  on("entry-form", "submit", (event) => {
    event.preventDefault();
    return explicitSave(true);
  });
  on("save-cipher-draft", "click", () => explicitSave(false));
  on("retry-entry", "click", () => editing && finishSubmit(io.sendPending(), editing));
  on("delete-entry", "click", remove);
  on("close-entry", "click", async () => {
    const current = editing;
    try {
      await flushCurrent();
      if (editing && editing === current) closeEditor();
    } catch (error) {
      if (editing === current) entryFeedback("关闭前请修正草稿。" + error.message, true);
    }
  });
  $("entry-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("close-entry").click();
  });
  on("generate-password", "click", () => {
    if (!available() || !editing) return;
    try {
      $("entry-password").value = generatePassword(Number($("password-length").value));
      passwordFeedback("已生成密码。");
      schedule();
    } catch (error) {
      passwordFeedback(error.message, true);
    }
  });
  on("reveal-password", "click", () => {
    if (!available()) return;
    setPasswordVisible($("entry-password").type === "password");
  });
  on("copy-password", "click", async () => {
    if (!available() || !editing) return;
    const token = secrets.ticket();
    try {
      await navigator.clipboard.writeText($("entry-password").value);
      if (secrets.valid(token)) passwordFeedback("已复制密码。");
    } catch (_) {
      if (secrets.valid(token)) passwordFeedback("浏览器未允许复制，可显示密码后手动复制。", true);
    }
  });
  return {
    reset,
    controls,
    render,
    renderDrafts,
    confirmed,
    rejected,
    flushCurrent,
    get editing() {
      return editing;
    },
  };
}
