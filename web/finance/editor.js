import { $ } from "/assets/shared/dom.js";
import { on } from "./ui.js";

// One modal owns form identity and deletion confirmation; features supply operations and reloads.
export function createEditor({ io, operation, reload }) {
  let editing = null,
    armed = false;
  function begin(mode, snapshot, title) {
    if (!io.session || io.session.baseline || io.busy || io.pending) return false;
    editing = { mode, snapshot };
    armed = false;
    $("delete").textContent = "删除";
    $("fields").replaceChildren();
    $("form-error").textContent = "";
    $("reload").hidden = !snapshot && !["adjust", "bill-period", "budget"].includes(mode);
    $("editor-title").textContent = title;
    $("save").textContent = "保存";
    if (!$("editor").open) $("editor").showModal();
    $("editor-title").focus();
    io.lock();
    return true;
  }
  function close() {
    $("editor").close();
    editing = null;
  }
  function lock() {
    document
      .querySelectorAll("#edit-form input,#edit-form select,#edit-form textarea")
      .forEach((n) => {
        n.disabled = io.busy || !!io.pending || n.dataset.immutable === "true";
      });
    for (const id of ["reload", "close"]) $(id).disabled = io.busy || !!io.pending || !io.session;
    $("retry-editor").hidden = !io.pending;
    $("retry-editor").disabled = io.busy || !io.session;
    $("delete").hidden = !editing?.snapshot || editing?.mode === "bill-period";
    $("save").hidden =
      (editing?.mode === "bill-period" && !["due", "overdue"].includes(editing.period?.status)) ||
      (editing?.mode === "bill" && !!editing.snapshot?.data.ended_on);
  }
  function mount() {
    const form = $("edit-form");
    form.addEventListener("invalid", (event) => {
      if ($("form-error").textContent) return;
      const field = event.target;
      $("form-error").textContent = field.id === "date" && field.validity.rangeOverflow
        ? "实际交易日期不能晚于 " + field.max + "（Asia/Hong_Kong）。"
        : field.validationMessage;
    }, true);
    form.addEventListener("input", () => { $("form-error").textContent = ""; });
    on("edit-form", "submit", async (e) => {
      e.preventDefault();
      if (!$("save").hidden && $("edit-form").reportValidity()) await io.submit(operation());
    });
    on("delete", "click", async () => {
      if (!armed) {
        armed = true;
        $("delete").textContent = "确认永久删除整项";
        return;
      }
      await io.submit({ type: "delete" });
    });
    on("reload", "click", () => {
      if (editing && !io.busy && !io.pending) return reload(editing);
    });
    on("close", "click", () => {
      if (!io.busy && !io.pending) close();
    });
    on("retry-editor", "click", io.sendPending);
    $("editor").addEventListener("cancel", (e) => {
      if (io.pending || io.busy) e.preventDefault();
    });
    $("editor").addEventListener("close", () => {
      if (!$("editor").open) editing = null;
    });
  }
  return {
    get current() {
      return editing;
    },
    begin,
    close,
    lock,
    reset: close,
    mount,
  };
}
