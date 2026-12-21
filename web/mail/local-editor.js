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
    $("save-local").disabled = !!io.session?.offline || !available || !localEditor;
    for (const id of ["local-tags", "local-archived", "local-links"])
      $(id).disabled = !available || !localEditor;
    $("local-close").disabled = !!io.preparing;
    picker.controls();
  }
  function installLocal(snapshot) {
    localEditor = { snapshot: structuredClone(snapshot) };
    $("local-tags").value = snapshot.data.local.tags.join(", ");
    $("local-archived").checked = snapshot.data.local.archived;
    $("local-links").value =
      snapshot.data.local.links.map((v) => v.kind + ":" + v.id).join("\n");
    $("local-base").textContent =
      "原版本 " + snapshot.version + "；只更新 Hub 整理，不移动原邮箱。";
    $("local-dialog").showModal();
    controls();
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
    if (own.offline) return status("请联网后保存。", true);
    const result = await io.command(
      editing.snapshot.id,
      editing.snapshot.version,
      { type: "annotate", local },
    );
    if (result && own === io.session) {
      localEditor = null;
      $("local-dialog").close();
    }
  }
  on("local-form", "submit", saveLocal);
  on("local-close", "click", async () => {
    localEditor = null;
    $("local-dialog").close();
  });
  $("local-dialog").addEventListener("cancel", (event) => {
    event.preventDefault();
    $("local-close").click();
  });
  return { reset, controls, open: installLocal };
}
