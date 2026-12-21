import { $ } from "/assets/shared/dom.js";
import { encryptItem, generatePassword } from "./crypto.js";
import { fields, empty, capture, fill, entryFeedback, setPasswordVisible } from "./entry-form.js";
import { createEntryLists } from "./entry-lists.js";
import { on } from "./session.js";
export function createEntries({ io, secrets }) {
  let editing = null,
    opener = null;
  const lists = createEntryLists({
    secrets,
    available,
    open,
    controls,
  });
  const { render } = lists;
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
    editing = null;
    opener = null;
    if ($("entry-dialog").open) $("entry-dialog").close();
    for (const field of fields) $("entry-" + field).value = "";
    setPasswordVisible(false);
    $("entry-meta").textContent = "";
    entryFeedback("");
    passwordFeedback("");
    $("search").value = "";
    $("tag-filter").value = "";
    $("entry-list").replaceChildren();
  }
  function controls() {
    const enabled = available();
    $("new-entry").setAttribute("aria-disabled", String(!enabled));
    for (const id of ["search", "tag-filter"]) $(id).disabled = !enabled;
    for (const field of fields) $("entry-" + field).disabled = !enabled;
    for (const id of [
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
    const entryWrite = editing && io.pending?.body?.request_id === editing.requestId && !!editing.requestId;
    $("retry-entry").hidden = !entryWrite || !io.writeResultUnknown();
    $("retry-entry").disabled = !!io.busy || !!io.session?.offline || !!io.accessing;
    if (entryWrite && io.busy && io.writeProgress) {
      entryFeedback(io.writeProgress === "正在同步" ? "正在确认并同步密文…" : "正在提交密文…");
    }
    $("close-entry").disabled = !!io.preparing;
    for (const id of ["entry-list"])
      for (const button of $(id).querySelectorAll("button")) {
        button.setAttribute("aria-disabled", String(!enabled));
      }
  }
  function install(snapshot, plain, trigger) {
    if (!available()) return;
    opener = trigger;
    editing = {
      entityId: snapshot?.id || crypto.randomUUID(),
      baseSnapshot: snapshot ? structuredClone(snapshot) : null,
    };
    fill(plain);
    $("vault-entry-options").open = !!(plain.note || plain.links.length);
    $("entry-heading").textContent = snapshot ? "编辑密码条目" : "新建密码条目";
    setPasswordVisible(false);
    passwordFeedback("");
    $("entry-meta").textContent =
      "条目 " +
      editing.entityId +
      " · 原版本 " +
      (snapshot?.version || 0);
    entryFeedback("锁定或关闭后，未保存的内容会清除。");
    $("entry-dialog").showModal();
    controls();
    $("entry-title").focus();
  }
  function open(id, trigger) {
    if (!available()) return;
    const record = id ? secrets.entries.get(id) : null;
    if (record?.error) throw new Error("此条目无法认证解密，不能编辑或覆盖。");
    install(record?.snapshot || null, record?.plain || empty(), trigger);
  }
  async function explicitSave() {
    if (!available() || !editing || io.session.offline) return;
    if (!$("entry-title").value.trim()) {
      entryFeedback("提交前请填写条目标题。", true);
      $("entry-title").focus();
      return;
    }
    const current = editing, token = secrets.ticket();
    io.preparing = true;
    entryFeedback("正在加密…");
    io.lock();
    let data;
    try {
      data = await encryptItem(secrets.key, secrets.header.data, current.entityId, capture());
    } catch (error) {
      if (editing === current) entryFeedback(error.message, true);
      return;
    } finally {
      io.preparing = false;
      io.lock();
    }
    if (editing !== current || !secrets.valid(token)) return;
    const path = current.baseSnapshot ? "/vault/items/" + current.entityId : "/vault/items";
    current.requestId = crypto.randomUUID();
    await finishSubmit(io.commit(
      path,
      current.baseSnapshot ? "PUT" : "POST",
      {
        request_id: current.requestId,
        base_version: current.baseSnapshot?.version || 0,
        ...(!current.baseSnapshot ? { id: current.entityId } : {}),
        data,
      },
    ), current);
  }
  async function finishSubmit(operation, current) {
    const result = await operation;
    if (result || editing !== current) return;
    if (io.writeResultUnknown()) {
      entryFeedback("服务器结果待确认。原请求已保留，请联网后原样重试。", true);
    } else if (!$("entry-save-state").classList.contains("error")) {
      entryFeedback("提交未完成。请重试。", true);
    }
    if (document.activeElement === document.body)
      $($("retry-entry").hidden ? "submit-entry" : "retry-entry").focus();
  }
  async function remove() {
    if (!available() || !editing?.baseSnapshot || io.session.offline) return;
    if (!confirm("删除此密码条目？原 ID 将保留删除历史，不能直接复活。")) return;
    const current = editing;
    current.requestId = crypto.randomUUID();
    await io.commit(
      "/vault/items/" + current.entityId,
      "DELETE",
      { request_id: current.requestId, base_version: current.baseSnapshot.version },
    );
  }
  function closeEditor() {
    const dialog = $("entry-dialog"), trigger = opener;
    opener = null;
    editing = null;
    for (const field of fields) $("entry-" + field).value = "";
    setPasswordVisible(false);
    dialog.close();
    const { entryId, entryAction } = trigger?.dataset || {};
    const replacement = entryId
      ? [...$("entry-list").querySelectorAll("[data-entry-id]")].find((control) =>
          control.dataset.entryId === entryId && control.dataset.entryAction === entryAction)
        : trigger;
    if (secrets.unlocked) (replacement?.getClientRects().length ? replacement : $("new-entry")).focus();
  }
  function confirmed(_result, item) {
    if (editing && item.body?.request_id === editing.requestId) closeEditor();
  }
  function rejected(error, item) {
    if (editing && item?.body?.request_id === editing.requestId) {
      entryFeedback(error.message + "", true);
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
  on("entry-form", "submit", (event) => {
    event.preventDefault();
    return explicitSave();
  });
  on("retry-entry", "click", () => editing && finishSubmit(io.sendPending(), editing));
  on("delete-entry", "click", remove);
  on("close-entry", "click", closeEditor);
  $("entry-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("close-entry").click();
  });
  on("generate-password", "click", () => {
    if (!available() || !editing) return;
    try {
      $("entry-password").value = generatePassword(Number($("password-length").value));
      passwordFeedback("已生成密码。");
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
    confirmed,
    rejected,
    get editing() {
      return editing;
    },
  };
}
