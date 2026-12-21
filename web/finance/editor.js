import { $ } from "/assets/shared/dom.js";
import { on, status, readMessage } from "./ui.js";

// These fields are the finite finance forms, including incomplete amount text.
const fields = {
  transaction: ["kind", "date", "minute", "from-endpoint", "from-amount", "to-endpoint", "to-amount", "category-value", "note-value", "budget-flag"],
  adjust: ["adjust-endpoint", "target", "date", "minute", "note-value"],
  budget: ["budget-limit"],
  bill: ["bill-name", "bill-first", "bill-day", "bill-kind", "bill-endpoint", "bill-amount", "bill-until", "bill-category", "bill-note", "bill-budget"],
};
fields["bill-period"] = fields.transaction;
const raw = (id) => $(id).type === "checkbox" ? $(id).checked : $(id).value;

export function createEditor({ io, operation, reload }) {
  let editing = null, armed = null, reading = null;
  let returnFocus;
  function disarm() {
    if (armed) armed.button.textContent = armed.label;
    armed = null;
  }
  function confirmAction(button, prompt) {
    const confirmed = armed?.button === button;
    disarm();
    if (!confirmed) {
      armed = { button, label: button.textContent };
      button.textContent = prompt;
    }
    return confirmed;
  }
  function changed() {
    disarm();
    $("form-error").textContent = "";
  }
  function signature() {
    return JSON.stringify([fieldValues(), editing.currency]);
  }
  function ready() {
    editing.initial = signature();
  }
  function finishRead() {
    if (!reading) return;
    reading = null;
    io.preparing = false;
    io.lock();
  }
  // A closed dialog can be replaced while a previous read is still in flight.
  async function read(action) {
    const own = io.session, original = editing;
    if (!own || io.preparing || io.busy || io.pending || io.completion || own.syncing) return;
    disarm();
    $("form-error").textContent = "";
    const current = () => reading === current && own === io.session && editing === original &&
      (!original || $("editor").open);
    reading = current;
    io.preparing = true;
    io.lock();
    try {
      return await action(() => {
        if (!current()) throw Object.assign(new Error(), { code: "cancelled" });
        if (original && original.mode !== "detail" && own.offline) throw new Error("未能联网读取最新版本，原输入已保留。");
      });
    } catch (error) {
      if (reading !== current || own !== io.session) return;
      if (original && current()) $("form-error").textContent = readMessage(error);
      else throw error;
    } finally {
      if (reading === current) finishRead();
    }
  }
  function begin(mode, snapshot, title, findReturnFocus) {
    if (!io.session || io.session.baseline || io.session.syncing || io.busy || io.pending || io.completion) return false;
    if (!io.reference) throw new Error("尚无记账参考日期缓存，请联网读取一次记账数据。");
    editing = { mode, snapshot: structuredClone(snapshot ?? null), title,
      entityId: snapshot?.id || crypto.randomUUID(),
      reference: structuredClone(io.reference) };
    disarm();
    $("fields").replaceChildren();
    $("form-error").textContent = "";
    $("reload").hidden = mode === "detail" || (!snapshot && !["adjust", "bill-period", "budget"].includes(mode));
    $("editor-title").textContent = title;
    $("save").textContent = "保存";
    const dialog = $("editor");
    if (!dialog.open) {
      returnFocus = findReturnFocus;
      dialog.showModal();
    }
    dialog.querySelector(".editor-content").scrollTop = 0;
    $("editor-title").focus();
    io.lock();
    return true;
  }
  function close() {
    $("editor").close();
    editing = null;
    disarm();
    finishRead();
  }
  function editable() {
    return editing && editing.mode !== "detail" && !(editing.mode === "bill-period" && !["due", "overdue"].includes(editing.period?.status)) &&
      !(editing.mode === "bill" && editing.snapshot?.data.ended_on);
  }
  function fieldValues() {
    if (!editable() || io.pending || io.busy) return null;
    const values = {};
    if (editing.mode === "account") {
      values.name = $("account-name").value;
      values.currencies = [...$("currencies").children].map((row) => {
        const id = row.dataset.endpoint;
        return {id, currency: raw("code-" + id), initial: raw("initial-" + id),
          start_date: raw("start-" + id), locked: $("code-" + id).dataset.immutable === "true"};
      });
    } else for (const id of fields[editing.mode] || []) values[id] = raw(id);
    return values;
  }
  function lock() {
    const recovery = !!io.completion || !!io.pending?.result;
    const busy = io.busy || io.accessing || io.preparing || io.session?.syncing;
    const blocked = busy || !!io.pending || recovery || !io.session;
    document.querySelectorAll("#edit-form input,#edit-form select,#edit-form textarea,#edit-form [data-edit-control]").forEach((n) => {
      n.disabled = blocked || n.dataset.immutable === "true";
    });
    $("reload").disabled = blocked;
    $("close").disabled = (busy && !reading) || io.writeResultUnknown() || !io.session;
    $("reload").disabled ||= !!io.session?.offline;
    const unknown = $("retry-editor"), retryProgress = $("retry-save-progress");
    const unknownWasHidden = unknown.hidden, progressWasHidden = retryProgress.hidden;
    unknown.hidden = !io.writeResultUnknown() || busy;
    $("retry-editor").disabled = !io.session || !!io.session?.offline;
    retryProgress.hidden = !recovery || busy;
    $("retry-save-progress").textContent = io.completion?.stage === "views" ? "刷新当前视图" : io.completion ? "重试同步" : "重试更新本机回执";
    const progress = io.saveProgress || (io.pending?.phase === "sending" ? "正在保存"
      : io.busy && io.completion ? io.completion.stage === "sync" ? "正在同步" : "正在刷新当前视图" : "");
    if ($("save-progress").textContent !== progress) $("save-progress").textContent = progress;
    $("delete").hidden = editing?.mode === "detail" || !editing?.snapshot || editing?.mode === "bill-period";
    $("delete").disabled = $("delete").hidden || blocked || !!io.session?.offline;
    document.querySelectorAll("[data-online-action]").forEach((n) => { n.disabled = blocked || !!io.session?.offline; });
    $("save").hidden = !editable();
    $("save").disabled = blocked || !!io.session?.offline;
    $("save").formNoValidate = !!io.session?.offline;
    $("save").textContent = editing?.mode === "bill-period" ? "手动确认并入账" : "保存";
    if ($("editor").open) {
      if (unknownWasHidden && !unknown.hidden && !unknown.disabled) unknown.focus();
      if (progressWasHidden && !retryProgress.hidden) retryProgress.focus();
    }
  }
  function mount() {
    const form = $("edit-form");
    form.querySelector(".editor-content").addEventListener("focusin", ({ target }) => {
      requestAnimationFrame(() => {
        if (target === document.activeElement)
          target.scrollIntoView({ block: "nearest", inline: "nearest" });
      });
    });
    form.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || event.isComposing) return;
      event.preventDefault();
      if (!$("save").disabled && !$("save").hidden) form.requestSubmit($("save"));
    });
    form.addEventListener("invalid", (event) => {
      if ($("form-error").textContent) return;
      const field = event.target;
      const details = field.closest("details");
      if (details) details.open = true;
      $("form-error").textContent = field.id === "date" && field.validity.rangeOverflow
        ? "实际交易日期不能晚于 " + field.max + "（工作台时区）。" : field.validationMessage;
    }, true);
    for (const event of ["input", "change"]) form.addEventListener(event, changed);
    on("edit-form", "submit", async (e) => {
      e.preventDefault();
      if ($("save").hidden || $("save").disabled) return;
      disarm();
      if (form.reportValidity()) await io.submit(operation());
    });
    on("delete", "click", async () => {
      if ($("delete").disabled || !confirmAction($("delete"), "确认永久删除整项")) return;
      await io.submit({type: "delete"});
    });
    on("reload", "click", () => {
      if (!editing || $("reload").disabled) return;
      disarm();
      if ((editing.otherChanges || signature() !== editing.initial) &&
          !window.confirm("载入最新版本将替换当前未提交的修改。继续载入吗？")) return;
      return read((check) => reload(editing, check));
    });
    on("close", "click", () => { if (!$("close").disabled) close(); });
    on("retry-editor", "click", io.sendPending);
    on("retry-save-progress", "click", io.retryCompletion);
    $("editor").addEventListener("cancel", (e) => {
      e.preventDefault();
      if (!$("close").disabled) close();
    });
    $("editor").addEventListener("close", () => {
      if ($("editor").open) return;
      if (editing) close();
      const target = returnFocus?.();
      returnFocus = undefined;
      target?.focus();
    });
  }
  return { get current() {return editing;}, begin, ready, read, changed, confirmAction,
    close, lock, reset() {
      returnFocus = undefined;
      close();
      for (const id of ["fields", "editor-title", "form-error"]) $(id).replaceChildren();
    }, mount };
}
