import { $ } from "/assets/shared/dom.js";
import { createReferencePicker } from "/assets/domains.js";
import { validLocal } from "./snapshot.js";
import { tags, links } from "./fields.js";
import { on, status } from "./session.js";

// Local tags/archive/references never execute an original-mailbox action.
export function createMailLocalEditor({ io }) {
  let localEditor = null;
  const picker = createReferencePicker({ io, target: $("local-links") });
  function reset() {
    localEditor = null;
    $("local-links").value = "";
    $("local-tags").value = "";
    $("local-archived").checked = false;
    $("local-base").textContent = "";
    picker.reset();
    $("local-dialog").close();
  }
  function controls() {
    const available = io.available?.();
    $("save-local").disabled = !available || !localEditor;
    for (const id of ["local-tags", "local-archived", "local-links"])
      $(id).disabled = !available || !localEditor;
    $("local-close").disabled = !!io.preparing;
    picker.controls();
  }
  function installLocal(snapshot, form, id) {
    localEditor = { snapshot: structuredClone(snapshot), id: id || crypto.randomUUID() };
    $("local-tags").value = form?.tags ?? snapshot.data.local.tags.join(", ");
    $("local-archived").checked = form?.archived ?? snapshot.data.local.archived;
    $("local-links").value =
      form?.links ?? snapshot.data.local.links.map((v) => v.kind + ":" + v.id).join("\n");
    $("local-base").textContent =
      "原版本 " + snapshot.version + "；只更新 Hub 整理，不移动原邮箱。";
    $("local-dialog").showModal();
    io.drafts.begin("mail-local");
    controls();
  }
  function captureLocal() {
    return localEditor
      ? {
          id: localEditor.id,
          entityId: localEditor.snapshot.id,
          snapshot: localEditor.snapshot,
          form: {
            tags: $("local-tags").value,
            archived: $("local-archived").checked,
            links: $("local-links").value,
          },
        }
      : null;
  }
  async function saveLocal(event) {
    event.preventDefault();
    if (!io.available() || !localEditor) return;
    const editing = localEditor,
      own = io.session;
    const local = {
      read: editing.snapshot.data.local.read,
      tags: tags($("local-tags").value),
      archived: $("local-archived").checked,
      links: links($("local-links").value),
    };
    if (!validLocal(local)) throw new Error("标签或关联格式无效。");
    io.preparing = true;
    io.lock();
    let draft;
    try {
      draft = await io.drafts.saveCurrent("mail-local", { announce: false });
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (own !== io.session || localEditor !== editing) return;
    if (own.offline) {
      status("本机整理草稿已保留，未提交。");
      return;
    }
    const result = await io.command(
      editing.snapshot.id,
      editing.snapshot.version,
      { type: "annotate", local },
      { draftId: draft.id, draftRevision: draft.revision },
    );
    if (result && own === io.session) {
      localEditor = null;
      $("local-dialog").close();
    }
  }
  function mountDrafts() {
    io.drafts.register("mail-local", {
      capture: captureLocal,
      restore: async (record) => installLocal(record.snapshot, record.form, record.id),
      label: (record) => "邮件整理 · " + record.snapshot.data.subject,
    });
  }
  on("local-form", "submit", saveLocal);
  on("local-close", "click", async () => {
    io.drafts.autoSave("mail-local");
    await io.drafts.flush();
    localEditor = null;
    $("local-dialog").close();
  });
  $("local-form").addEventListener("input", () => io.drafts.autoSave("mail-local"));
  $("local-form").addEventListener("change", () => io.drafts.autoSave("mail-local"));
  $("local-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("local-close").click();
  });
  return { reset, controls, open: installLocal, mountDrafts };
}
