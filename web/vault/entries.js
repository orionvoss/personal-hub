import { $ } from "/assets/shared/dom.js";
import { encryptItem, decryptItem, generatePassword } from "./crypto.js";
import { fields, empty, capture, fill } from "./entry-form.js";
import { createEntryLists } from "./entry-lists.js";
import { notice, show, on } from "./session.js";
export function createEntries({ io, secrets, drafts, changed }) {
  let editing = null,
    timer = null,
    autosaves = Promise.resolve();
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
    lists.invalidate();
    if ($("entry-dialog").open) $("entry-dialog").close();
    for (const field of fields) $("entry-" + field).value = "";
    $("entry-password").type = "password";
    $("reveal-password").textContent = "显示密码";
    $("entry-meta").textContent = "";
    $("entry-save-state").textContent = "";
    $("search").value = "";
    $("tag-filter").value = "";
    $("entry-list").replaceChildren();
    $("draft-list").replaceChildren();
    $("draft-count").textContent = "";
  }
  function controls() {
    const enabled = available();
    for (const id of ["new-entry", "search", "tag-filter"]) $(id).disabled = !enabled;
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
    $("delete-entry").disabled =
      !enabled || !editing?.baseSnapshot || !!io.session?.offline || !!io.session?.baseline;
    $("close-entry").disabled = !!io.preparing;
    $("entry-list")
      .querySelectorAll("button")
      .forEach((n) => {
        n.disabled = !enabled;
      });
    $("draft-list")
      .querySelectorAll("button")
      .forEach((n) => {
        n.disabled = !enabled;
      });
  }
  function install(snapshot, plain, draft) {
    if (!available()) return;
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
    $("entry-password").type = "password";
    $("reveal-password").textContent = "显示密码";
    $("entry-meta").textContent =
      "条目 " +
      editing.entityId +
      " · 原版本 " +
      (snapshot?.version || 0) +
      (draft ? " · 本机草稿，提交仍使用原共同版本" : "");
    $("entry-save-state").textContent = draft
      ? "已恢复加密草稿，尚未提交服务器。"
      : "编辑内容会在有效格式下自动加密保存为本机草稿；提交需明确点击。";
    $("entry-dialog").showModal();
    controls();
    $("entry-title").focus();
  }
  async function open(id) {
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
    install(record?.snapshot || null, record?.plain || empty());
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
        $("entry-save-state").textContent =
          "尚未加密保存：请修正网址或字段格式。锁定将清除未保存明文。";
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
      $("entry-save-state").textContent = "已加密保存本机草稿（修订 " + record.revision + "）。";
      await renderDrafts();
    }
    return record;
  }
  function schedule() {
    if (!editing || !secrets.unlocked) return;
    editing.revision++;
    $("entry-save-state").textContent = "尚未加密保存；锁定会清除此处未保存的明文。";
    clearTimeout(timer);
    timer = setTimeout(() => {
      autosaves = autosaves
        .then(() => saveCurrent({ quiet: true }))
        .catch((error) => {
          if (secrets.unlocked) show(error);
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
    if (submit && !capture().title.trim()) throw new Error("提交前请填写条目标题。");
    const current = editing,
      token = secrets.ticket();
    io.preparing = true;
    if (submit) io.writeProgress = "正在保存";
    io.lock();
    let record;
    try {
      await flushCurrent();
      record = (await drafts.list()).find((r) => r.id === current.draftId);
      if (!record) record = await saveCurrent();
      secrets.assert(token);
    } finally {
      io.preparing = false;
      io.writeProgress = "";
      io.lock();
    }
    if (editing !== current || !record) return;
    if (!submit) {
      notice("加密草稿已保存在本浏览器，未提交服务器。");
      return;
    }
    const path = current.baseSnapshot ? "/vault/items/" + current.entityId : "/vault/items";
    await io.commit(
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
    );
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
  async function restore(record) {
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
    install(record.baseSnapshot, plain, record);
  }
  function confirmed(result, item) {
    if (editing && item.draftId === editing.draftId) {
      editing = null;
      for (const field of fields) $("entry-" + field).value = "";
      $("entry-dialog").close();
    }
  }
  on("new-entry", "click", () => open());
  on("search", "input", render);
  on("tag-filter", "input", render);
  $("entry-form").addEventListener("input", schedule);
  $("entry-form").addEventListener("change", schedule);
  on("entry-form", "submit", (event) => {
    event.preventDefault();
    return explicitSave(true);
  });
  on("save-cipher-draft", "click", () => explicitSave(false));
  on("delete-entry", "click", remove);
  on("close-entry", "click", async () => {
    await flushCurrent();
    if (!editing) return;
    editing = null;
    for (const field of fields) $("entry-" + field).value = "";
    $("entry-dialog").close();
  });
  $("entry-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("close-entry").click();
  });
  on("generate-password", "click", () => {
    if (!available() || !editing) return;
    $("entry-password").value = generatePassword(Number($("password-length").value));
    schedule();
  });
  on("reveal-password", "click", () => {
    if (!available()) return;
    const reveal = $("entry-password").type === "password";
    $("entry-password").type = reveal ? "text" : "password";
    $("reveal-password").textContent = reveal ? "遮蔽密码" : "显示密码";
  });
  on("copy-password", "click", async () => {
    if (!available() || !editing) return;
    const token = secrets.ticket();
    try {
      await navigator.clipboard.writeText($("entry-password").value);
      if (secrets.valid(token)) notice("已按你的点击复制。网页不能撤回系统剪贴板历史。");
    } catch (_) {
      if (secrets.valid(token)) throw new Error("浏览器未允许复制，请使用显示后的手动复制操作。");
    }
  });
  return {
    reset,
    controls,
    render,
    renderDrafts,
    confirmed,
    flushCurrent,
    get editing() {
      return editing;
    },
  };
}
