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

export function createEditor({ io, operation, reload, restoreForm, endpoint }) {
  let editing = null, armed = null, restoring = false, reading = null;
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
    if (!restoring) io.drafts?.autoSave("finance-editor");
  }
  function signature() {
    return JSON.stringify([capture()?.form.values, editing.currency]);
  }
  function ready() {
    // The restored type may already control field visibility. Compare against the original transaction.
    if (restoring && editing.mode === "transaction" && editing.snapshot) {
      const values = capture().form.values;
      values.kind = editing.snapshot.data.kind;
      editing.initial = JSON.stringify([values, editing.currency]);
    } else editing.initial = signature();
    io.drafts?.begin("finance-editor");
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
    if (!io.reference) throw new Error("尚无记账参考日期缓存，请联网读取一次记账数据；已有草稿仍可从草稿面板恢复。");
    editing = { mode, snapshot: structuredClone(snapshot ?? null), title,
      entityId: snapshot?.id || crypto.randomUUID(), draftId: crypto.randomUUID(),
      reference: structuredClone(io.reference), endpointContext: {}, needsReview: !!io.session.offline };
    disarm();
    $("fields").replaceChildren();
    $("form-error").textContent = "";
    $("draft-review").textContent = "";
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
  function capture() {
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
    for (const id of ["from-endpoint", "to-endpoint", "bill-endpoint", "adjust-endpoint"]) {
      const selected = values[id];
      if (selected && !editing.endpointContext[selected]) {
        const e = endpoint(selected);
        if (e) editing.endpointContext[selected] = structuredClone(e);
      }
    }
    const { mode, month, currency, period, endpoint: selectedEndpoint, accountVersion, expected, endpointContext } = editing;
    return { id: editing.draftId, entityId: editing.entityId, createId: editing.snapshot ? undefined : editing.entityId,
      snapshot: editing.snapshot, form: {mode, title: editing.title, values,
        context: {month, currency, period, endpoint: selectedEndpoint, accountVersion, expected, endpointContext},
        reference: editing.reference} };
  }
  async function restore(record) {
    if (!io.session || io.pending || io.busy || io.completion) throw new Error("请先接入本机副本并完成当前保存。");
    const saved = structuredClone(record);
    const reference = io.reference;
    restoring = true;
    // Only this render uses the original reference date; the session keeps its current one.
    io.reference = saved.form.reference || reference;
    try { await restoreForm(saved); } catch (error) { restoring = false; throw error; } finally { io.reference = reference || saved.form.reference; }
    if (!editing) { restoring = false; return; }
    Object.assign(editing, saved.form.context, { snapshot: saved.snapshot, entityId: saved.entityId,
      draftId: saved.id, needsReview: true });
    if (editing.mode !== "account") for (const [id, value] of Object.entries(saved.form.values)) {
      const n = $(id);
      if (!n) continue;
      if (n.type === "checkbox") n.checked = value;
      else {
        if (n.tagName === "SELECT" && value && ![...n.options].some((o) => o.value === value)) {
          const option = document.createElement("option"); option.value = value; option.textContent = "草稿原账户币种 · " + value; n.append(option);
        }
        n.value = value;
      }
    }
    const options = $("fields").querySelector(".finance-editor-options");
    if (options) options.open = true;
    editing.updateBudget?.();
    restoring = false;
    $("draft-review").textContent = "已恢复原基准草稿（版本 " + (saved.snapshot?.version || 0) + "）。联网后先核对当前版本，再明确提交。";
    io.lock();
  }
  async function review(check) {
    if (!editing || io.session.offline) throw new Error("请先重新接入网络，再核对草稿。");
    const original = editing, p = original.period;
    let current = null, description, latestReference;
    try {
      const r = await io.api(p ? "/finance/bills/" + p.plan_id + "/periods/" + p.month : "/finance/entries/" + original.entityId);
      current = p ? r.period.finance : r.finance;
      latestReference = r.reference;
      description = p ? "；账期状态 " + r.period.status + "，计划版本 " + r.period.plan_version : "";
    } catch (e) { if (e.status !== 404) throw e; description = "；服务器尚无此记录"; }
    check();
    // A new/deleted record has no entry response; still refresh the date after an overnight draft.
    if (!latestReference) latestReference = (await io.api("/finance/accounts?limit=1&directory_only=true")).reference;
    check();
    let related = "";
    if (original.mode === "adjust") {
      const e = original.endpointContext[original.endpoint] || endpoint(original.endpoint);
      if (e) {
        const r = await io.api("/finance/entries/" + e.account.id);
        related = "；原预期余额 " + original.expected + "，当前余额 " + (r.balances?.[original.endpoint]?.exact ?? "未知");
      }
    }
    check();
    editing.needsReview = false;
    if (latestReference?.today && $("date")) $("date").max = latestReference.today;
    $("draft-review").textContent = "已核对：草稿基准版本 " + (original.snapshot?.version || 0) + "，服务器版本 " + (current?.version || 0) + (current?.deleted ? "（已删除）" : "") + description + related + "。输入与原基准均未替换；点击保存后，版本变化将交由正式冲突处理。";
    io.lock();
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
    $("delete").disabled = $("delete").hidden || blocked || !!io.session?.offline || !!editing?.needsReview;
    document.querySelectorAll("[data-online-action]").forEach((n) => { n.disabled = blocked || !!io.session?.offline || !!editing?.needsReview; });
    $("save").hidden = !editable();
    $("save").disabled = blocked || (!io.session?.offline && !!editing?.needsReview);
    $("save").formNoValidate = !!io.session?.offline;
    $("save").textContent = io.session?.offline ? "保存离线草稿" : editing?.mode === "bill-period" ? "手动确认并入账" : "保存";
    $("save-draft").hidden = !editable();
    $("save-draft").disabled = blocked;
    $("review-draft").hidden = !editing?.needsReview;
    $("review-draft").disabled = blocked || !!io.session?.offline;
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
        ? "实际交易日期不能晚于 " + field.max + "（Asia/Hong_Kong）。" : field.validationMessage;
    }, true);
    for (const event of ["input", "change"]) form.addEventListener(event, changed);
    on("edit-form", "submit", async (e) => {
      e.preventDefault();
      if ($("save").hidden || $("save").disabled) return;
      disarm();
      if (await io.saveOfflineDraft("finance-editor", close)) return;
      if (editing?.needsReview) throw new Error("请先核对当前版本，再提交原基准草稿。");
      if (form.reportValidity()) await io.submit(operation());
    });
    on("save-draft", "click", async () => {
      const original = editing;
      const saved = await io.drafts.saveCurrent("finance-editor");
      if (saved && original === editing) { close(); status("草稿已保存在本机；未入账。重新打开后联网核对，再明确提交。"); }
    });
    on("review-draft", "click", () => read(review));
    on("delete", "click", async () => {
      if ($("delete").disabled || !confirmAction($("delete"), "确认永久删除整项")) return;
      await io.submit({type: "delete"});
    });
    on("reload", "click", () => {
      if (!editing || $("reload").disabled) return;
      disarm();
      if ((editing.otherChanges || signature() !== editing.initial) &&
          !window.confirm("载入最新版本将替换当前未提交的修改。已有本机草稿会保留。继续载入吗？")) return;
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
    close, lock, capture, restore, reset() {
      returnFocus = undefined;
      close();
      for (const id of ["fields", "editor-title", "draft-review", "form-error"]) $(id).replaceChildren();
    }, mount };
}
