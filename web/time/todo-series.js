import { $, node } from "/assets/shared/dom.js";
import { ApiFailure, on, safeInteger, showError } from "./ui.js";
import { canSaveInterval, ruleSummary, setIntervalOptions } from "./recurrence.js";
import { calendarDate } from "./dates.js";
import { validateTodoSeries, validateTodoOccurrence } from "./snapshot.js";
import { fieldValues, restoreFields, checkedLinks, restoreLinks, bindDraftForm } from "./drafts.js";

const uid = () => crypto.randomUUID();
const failure = (code) => new ApiFailure(code);

export function createTodoSeries({ io, projects, getCalendar, getTodos }) {
  let rows = [], editing = null, ruleLocked = false, occurrence = null;
  let after = null, nextAfter = null, previous = [], deleteArmed = false, endArmed = false;
  let loadingList = false, listSerial = 0;
  let draftId = null, createId = null;
  const draftFields = ["todo-repeat-title", "todo-repeat-start", "todo-repeat-frequency", "todo-repeat-interval",
    "todo-repeat-ending", "todo-repeat-count", "todo-repeat-until", "todo-repeat-parent", "todo-repeat-project", "todo-repeat-end-date"];
  const busy = () => !io.session || io.pending || io.busy || io.preparing || io.loading || loadingList;

  function renderList() {
    const list = $("todo-repeat-list"); list.replaceChildren();
    for (const series of rows) {
      const button = node("button", undefined, "todo-repeat-row"); button.type = "button";
      button.append(node("strong", "↻ " + series.data.title), node("small", ruleSummary(series.data.rule) +
        " · 自 " + series.data.start_date + (series.data.ended_on ? " · 已结束于 " + series.data.ended_on : "")));
      button.onclick = () => open(series.id).catch(showError); list.append(button);
    }
    if (!rows.length) list.append(node("p", "此页没有重复待办系列。", "empty"));
    $("todo-repeat-page").textContent = "第 " + (previous.length + 1) + " 页 · " + rows.length + " 个系列";
    $("previous-todo-repeat").hidden = !previous.length;
    $("next-todo-repeat").hidden = !nextAfter;
  }
  async function load() {
    const own = io.session, ticket = ++listSerial;
    const query = new URLSearchParams({ limit: "25" }); if (after) query.set("after", after);
    loadingList = true; io.lock();
    try {
      const result = await io.api("/todo-series?" + query);
      result.todo_series.forEach((series) => validateTodoSeries(series, safeInteger, failure));
      if (own !== io.session || ticket !== listSerial) return;
      rows = result.todo_series; nextAfter = result.has_more ? result.next_after : null; renderList();
    } finally { if (ticket === listSerial) { loadingList = false; io.lock(); } }
  }
  async function manage() {
    if (busy()) return;
    const own = io.session, ticket = ++io.editSerial;
    $("todo-repeat-error").textContent = "";
    io.preparing = true; io.lock();
    try {
      await Promise.all([load(), projects.load()]);
      if (own !== io.session || ticket !== io.editSerial) return;
      io.drafts.autoSave("todo_series");
      $("todo-repeat-form").hidden = true; editing = null;
      if (!$("todo-repeat-dialog").open) $("todo-repeat-dialog").showModal();
    } finally { if (own === io.session) { io.preparing = false; io.lock(); } }
  }
  function syncIntervalOptions(value) {
    setIntervalOptions($("todo-repeat-interval"), $("todo-repeat-frequency").value,
      editing?.data.rule.interval, value);
  }
  function ruleFieldsChanged() {
    const weekly = $("todo-repeat-frequency").value === "weekly", ending = $("todo-repeat-ending").value;
    $("todo-repeat-weekdays").hidden = !weekly;
    $("todo-repeat-count-field").hidden = ending !== "count";
    $("todo-repeat-until-field").hidden = ending !== "until";
    $("todo-repeat-count").required = ending === "count";
    $("todo-repeat-until").required = ending === "until";
  }
  function ensureStartWeekday() {
    if ($("todo-repeat-frequency").value !== "weekly" || !$("todo-repeat-start").value) return;
    const day = (calendarDate($("todo-repeat-start").value).getUTCDay() + 6) % 7 + 1;
    const checkbox = document.querySelector('[name="todo-repeat-weekday"][value="' + day + '"]');
    checkbox.checked = true;
  }
  function form(series = null, locked = false, preserve = true) {
    if (preserve) io.drafts.autoSave("todo_series");
    createId = "tr-" + uid(); draftId = "todo_series:" + uid();
    editing = series; ruleLocked = locked; deleteArmed = false; endArmed = false; io.editSerial++;
    const data = series?.data;
    $("todo-repeat-form").reset(); $("todo-repeat-form").hidden = false;
    $("todo-repeat-form-title").textContent = series ? "编辑重复待办" : "新建重复待办";
    $("todo-repeat-version").textContent = series ? "系列 " + series.id + " · 服务器版本 " + series.version : "保存规则不会创建所有未来任务。";
    $("todo-repeat-title").value = data?.title || "";
    $("todo-repeat-start").value = data?.start_date || getCalendar().selected;
    $("todo-repeat-frequency").value = data?.rule.frequency || "daily";
    syncIntervalOptions(data?.rule.interval || 1);
    $("todo-repeat-ending").value = data?.rule.ending.type || "never";
    $("todo-repeat-count").value = data?.rule.ending.count || 10;
    $("todo-repeat-until").value = data?.rule.ending.date || getCalendar().selected;
    document.querySelectorAll('[name="todo-repeat-weekday"]').forEach((checkbox) => {
      checkbox.checked = data?.rule.weekdays.includes(Number(checkbox.value)) || false;
    });
    const relations = data?.relations || { parent_id: null, primary_project_id: null, project_ids: [] };
    projects.taskOptions($("todo-repeat-parent"), relations.parent_id);
    projects.projectOptions($("todo-repeat-project"), relations.primary_project_id);
    const links = $("todo-repeat-links"); links.replaceChildren();
    const choices = projects.projects.slice();
    for (const id of relations.project_ids)
      if (!choices.some((project) => project.id === id)) choices.push({ id, data: { title: id } });
    for (const project of choices) {
      const label = node("label"), check = node("input"); check.type = "checkbox"; check.value = project.id;
      check.checked = relations.project_ids.includes(project.id);
      label.append(check, document.createTextNode(project.data.title)); links.append(label);
    }
    if (!choices.length) links.append(node("p", "暂无项目／时期。", "muted"));
    $("todo-repeat-lock").hidden = !locked;
    $("todo-repeat-lock").textContent = "已有独立发生记录，起始与重复规则已锁定。标题与归属修改仅用于以后尚未建立的任务。";
    $("todo-repeat-end-fields").hidden = !series;
    $("todo-repeat-end-date").value = data?.ended_on || getCalendar().reference?.today || getCalendar().selected;
    $("end-todo-repeat").textContent = data?.ended_on ? "系列已结束" : "结束此系列";
    $("delete-todo-repeat").hidden = !series; $("delete-todo-repeat").textContent = "删除系列";
    $("reload-todo-repeat").hidden = true; $("todo-repeat-error").textContent = "";
    ruleFieldsChanged(); io.lock(); $("todo-repeat-title").focus();
    io.drafts.begin("todo_series");
  }
  async function open(id) {
    if (busy()) return;
    const own = io.session, ticket = ++io.editSerial;
    io.preparing = true; io.lock();
    try {
      const [result] = await Promise.all([io.api("/todo-series/" + id), projects.load()]);
      validateTodoSeries(result.todo_series, safeInteger, failure);
      if (own !== io.session || ticket !== io.editSerial) return;
      io.preparing = false;
      if (!$("todo-repeat-dialog").open) $("todo-repeat-dialog").showModal();
      form(result.todo_series, result.rule_locked === true);
    } finally { if (own === io.session) { io.preparing = false; io.lock(); } }
  }
  function readData() {
    const ending = { type: $("todo-repeat-ending").value };
    if (ending.type === "count") ending.count = Number($("todo-repeat-count").value);
    if (ending.type === "until") ending.date = $("todo-repeat-until").value;
    const relations = { parent_id: $("todo-repeat-parent").value || null,
      primary_project_id: $("todo-repeat-project").value || null,
      project_ids: [...$("todo-repeat-links").querySelectorAll("input:checked")].map((input) => input.value).sort() };
    return { title: $("todo-repeat-title").value, start_date: $("todo-repeat-start").value,
      rule: { frequency: $("todo-repeat-frequency").value, interval: Number($("todo-repeat-interval").value),
        weekdays: $("todo-repeat-frequency").value === "weekly" ? [...document.querySelectorAll('[name="todo-repeat-weekday"]:checked')].map((input) => Number(input.value)) : [], ending },
      relations: relations.parent_id || relations.primary_project_id || relations.project_ids.length ? relations : null,
      ended_on: editing?.data.ended_on || null };
  }
  async function afterWrite(result, refreshViews) {
    const own = io.session;
    const refreshed = await refreshViews(); await load();
    if (own !== io.session) return;
    if (result.todo_series.deleted) { editing = null; $("todo-repeat-form").hidden = true; }
    else {
      const latest = await io.api("/todo-series/" + result.todo_series.id);
      validateTodoSeries(latest.todo_series, safeInteger, failure);
      if (own === io.session) form(latest.todo_series, latest.rule_locked === true, false);
    }
    return refreshed;
  }
  async function save(event) {
    event.preventDefault(); if (busy()) return;
    if (await io.saveOfflineDraft("todo_series", () => $("todo-repeat-dialog").close())) return;
    const interval = $("todo-repeat-interval");
    if (!canSaveInterval(interval.value, editing?.data.rule.interval)) {
      interval.focus();
      throw new ApiFailure("invalid_recurrence_interval");
    }
    const body = { request_id: uid(), base_version: editing?.version || 0, data: readData() };
    if (!editing) body.id = createId;
    const own = io.session, ticket = io.editSerial, path = editing ? "/todo-series/" + editing.id : "/todo-series", method = editing ? "PUT" : "POST";
    io.preparing = true; io.lock();
    try {
      const draft = await io.drafts.saveCurrent("todo_series", { announce: false });
      if (own !== io.session || ticket !== io.editSerial || !$("todo-repeat-dialog").open) throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(path, method, body, afterWrite, { draftId: draft.id, draftRevision: draft.revision });
    } finally { if (own === io.session) { io.preparing = false; io.lock(); } }
  }
  function occurrenceButton(item, style = "chip") {
    const button = node("button", undefined, style === "list" ? "todo-open" : style === "agenda" ? "agenda-card todo-recurring-chip" : "event-chip todo-recurring-chip");
    button.type = "button";
    if (style === "chip") button.textContent = "↻ 待办 · " + item.title;
    else button.append(node("strong", "↻ 未生成 · " + item.title), node("small", "发生日期 " + item.nominal_date + " · 打开后可建立、完成或跳过这一次"));
    button.onclick = () => { try { openOccurrence(item); } catch (error) { showError(error); } };
    return button;
  }
  function openOccurrence(item) {
    if (busy()) throw new Error("请先完成或重试当前操作。");
    validateTodoOccurrence(item, safeInteger, failure); occurrence = structuredClone(item); io.editSerial++;
    $("todo-occurrence-title").textContent = item.title;
    $("todo-occurrence-date").textContent = "发生日期 " + item.nominal_date + " · 系列版本 " + item.series_version;
    $("todo-occurrence-error").textContent = "";
    io.lock(); if (!$("todo-occurrence-dialog").open) $("todo-occurrence-dialog").showModal();
  }
  async function materialize(action) {
    if (!occurrence || busy()) return;
    const own = io.session;
    await io.commit("/todo-series/" + occurrence.series_id + "/occurrences/" + occurrence.nominal_date + "/materialize", "POST", {
      request_id: uid(), series_version: occurrence.series_version, action,
      completed_at: action === "complete" ? new Date().toISOString() : null,
    }, async (result, refreshViews) => {
      $("todo-occurrence-dialog").close(); const refreshed = await refreshViews();
      if (own === io.session && action === "open") await getTodos().open(result.todo.id);
      return refreshed;
    });
  }
  function lock() {
    const locked = !!io.pending || io.busy || io.preparing || io.loading || loadingList;
    $("todo-repeat-form").querySelectorAll("input,select").forEach((input) => { input.disabled = locked; });
    $("todo-repeat-rule-fields").disabled = locked || ruleLocked;
    $("end-todo-repeat").disabled = locked || !io.session || io.session.baseline || !!editing?.data.ended_on;
    for (const id of ["manage-todo-series", "refresh-todo-repeat", "previous-todo-repeat", "next-todo-repeat"])
      $(id).disabled = !io.session || locked;
    for (const id of ["retry-todo-repeat", "retry-todo-occurrence"]) {
      $(id).hidden = !io.writeResultUnknown(); $(id).disabled = io.busy || !io.session;
    }
  }
  function conflict(error, item) {
    if (!item.path.startsWith("/todo-series")) return;
    if (editing && ["version_conflict", "todo_series_rule_locked"].includes(error.code)) $("reload-todo-repeat").hidden = false;
  }
  function reset() {
    listSerial++; loadingList = false;
    rows = []; editing = null; occurrence = null; previous = []; after = null; nextAfter = null;
    $("todo-repeat-form").reset();
    for (const id of ["todo-repeat-parent", "todo-repeat-project", "todo-repeat-links", "todo-occurrence-title", "todo-occurrence-date"])
      $(id).replaceChildren();
    $("todo-repeat-dialog").close(); $("todo-occurrence-dialog").close(); $("todo-repeat-form").hidden = true; renderList();
  }
  function mount() {
    io.drafts.register("todo_series", {
      label: (record) => "重复待办 · " + (record.form.values["todo-repeat-title"] || "未命名"),
      capture: () => !$("todo-repeat-dialog").open || $("todo-repeat-form").hidden ? null : ({ id: draftId,
        entityId: editing?.id || createId, createId, snapshot: editing, form: { values: fieldValues(draftFields), ruleLocked,
          links: checkedLinks("todo-repeat-links"),
          weekdays: [...document.querySelectorAll('[name="todo-repeat-weekday"]:checked')].map((input) => input.value) } }),
      restore: (record) => {
        form(record.snapshot, record.form.ruleLocked); draftId = record.id; createId = record.createId;
        restoreFields(draftFields, record.form.values);
        syncIntervalOptions();
        restoreLinks("todo-repeat-links", record.form.links);
        document.querySelectorAll('[name="todo-repeat-weekday"]').forEach((input) => { input.checked = record.form.weekdays.includes(input.value); });
        ruleFieldsChanged(); io.lock(); if (!$("todo-repeat-dialog").open) $("todo-repeat-dialog").showModal();
      },
    });
    bindDraftForm(io, "todo-repeat-form", "todo_series");
    on("manage-todo-series", "click", manage);
    on("new-todo-repeat", "click", () => { if (!busy()) form(); });
    on("todo-repeat-form", "submit", save);
    on("refresh-todo-repeat", "click", load);
    on("reload-todo-repeat", "click", () => open(editing.id));
    on("todo-repeat-frequency", "change", () => {
      syncIntervalOptions();
      ensureStartWeekday();
      ruleFieldsChanged();
    });
    on("todo-repeat-interval", "change", () => syncIntervalOptions());
    on("todo-repeat-start", "change", ensureStartWeekday);
    on("todo-repeat-ending", "change", ruleFieldsChanged);
    on("todo-repeat-end-date", "change", () => { endArmed = false; $("end-todo-repeat").textContent = "结束此系列"; });
    on("previous-todo-repeat", "click", async () => { after = previous.pop(); await load(); });
    on("next-todo-repeat", "click", async () => { previous.push(after); after = nextAfter; await load(); });
    on("delete-todo-repeat", "click", async () => {
      if (!editing || busy()) return;
      if (!deleteArmed) { deleteArmed = true; $("delete-todo-repeat").textContent = "确认删除系列（保留已建任务）"; return; }
      await io.commit("/todo-series/" + editing.id, "DELETE", { request_id: uid(), base_version: editing.version }, afterWrite);
    });
    on("end-todo-repeat", "click", async () => {
      if (!editing || busy() || editing.data.ended_on) return;
      if (!endArmed) { endArmed = true; $("end-todo-repeat").textContent = "确认结束于 " + $("todo-repeat-end-date").value; return; }
      await io.commit("/todo-series/" + editing.id + "/end", "POST", { request_id: uid(), base_version: editing.version, date: $("todo-repeat-end-date").value }, afterWrite);
    });
    for (const action of ["open", "complete", "skip"])
      on(({ open: "materialize", complete: "complete", skip: "skip" })[action] + "-todo-occurrence", "click", () => materialize(action));
    on("occurrence-source", "click", () => { const id = occurrence.series_id; $("todo-occurrence-dialog").close(); return open(id); });
    for (const [button, dialog] of [["close-todo-repeat", "todo-repeat-dialog"], ["close-todo-occurrence", "todo-occurrence-dialog"]]) {
      on(button, "click", () => { io.drafts.autoSave("todo_series"); io.editSerial++; $(dialog).close(); });
      $(dialog).addEventListener("cancel", () => { io.drafts.autoSave("todo_series"); io.editSerial++; });
    }
    on("retry-todo-repeat", "click", io.sendPending); on("retry-todo-occurrence", "click", io.sendPending);
  }
  return { mount, lock, reset, conflict, open, openOccurrence, occurrenceButton };
}
