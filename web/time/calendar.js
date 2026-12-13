import { readDisplayZone } from "/assets/shared/preferences.js";
import { bindDateNavigation } from "/assets/shared/date-picker.js";
import { $ } from "/assets/shared/dom.js";
import { ApiFailure, safeInteger, notice, showError, on, restoreScheduleFocus } from "./ui.js";
import { calendarDate, iso, addDays } from "./dates.js";
import { createCalendarView } from "./calendar-view.js";
import { readTimeDisplay, saveTimeDisplay } from "./preferences.js";

import { validateTodo as validateTodoSnapshot, validateTodoOccurrence } from "./snapshot.js";
const validateTodo = (todo) =>
  validateTodoSnapshot(todo, safeInteger, (code) => new ApiFailure(code));
export function createCalendar({ io, time, todoFeature, openEvent, projects, reminders, todoSeries }) {
  const preference = readTimeDisplay();
  let zone = readDisplayZone(),
    view = preference.view,
    events = [],
    calendarTodos = [],
    calendarPlans = [],
    calendarOccurrences = [],
    listOccurrences = [],
    todos = [],
    loaded = false,
    todosLoaded = false,
    reference = null;
  let panelRequested = false;
  let dateNotice = null;
  function showDateNotice(text, error = false) {
    const status = $("status");
    // Restore only our own transient notice, never a newer sync or save error.
    if (!dateNotice || status.firstChild !== dateNotice.node)
      dateNotice = { text: status.textContent, error: status.classList.contains("error") };
    notice(text, error);
    dateNotice.node = status.firstChild;
  }
  function finishDateNotice() {
    if (dateNotice && $("status").firstChild === dateNotice.node)
      notice(dateNotice.text, dateNotice.error);
    dateNotice = null;
  }
  let calendarFilter = { categories: preference.categories.join(",") || "none", q: "" };
  for (const [id, key] of [["todo-status", "status"], ["todo-due", "due"],
    ["todo-plan-filter", "plan"], ["todo-include-recurring", "recurring"]]) $(id).value = preference[key];
  for (const [id, category] of [["category-events", "events"], ["category-plans", "todo_plans"],
    ["category-deadlines", "todo_deadlines"]]) $(id).checked = preference.categories.includes(category);
  const queryText = (value) => value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
  let selected = todayDate();
  $("selected-date").value = selected;
  const drawCalendar = createCalendarView({
    time, todoFeature, todoSeries, openEvent, selectDay, todayDate,
  });
  function todayDate() {
    return reference?.today || time.parts(new Date().toISOString(), zone).date;
  }
  function rememberDisplay() {
    saveTimeDisplay({ view, categories: calendarFilter.categories === "none" ? [] : calendarFilter.categories.split(","),
      status: $("todo-status").value, due: $("todo-due").value,
      plan: $("todo-plan-filter").value, recurring: $("todo-include-recurring").value });
  }
  function range() {
    const d = calendarDate(selected),
      weekday = (d.getUTCDay() + 6) % 7;
    if (view === "week") {
      const start = addDays(selected, -weekday);
      return [start, addDays(start, 7)];
    }
    const first = selected.slice(0, 8) + "01";
    const start = addDays(first, -((calendarDate(first).getUTCDay() + 6) % 7));
    const next = calendarDate(first);
    next.setUTCMonth(next.getUTCMonth() + 1);
    const weeks = Math.ceil((calendarDate(iso(next)) - calendarDate(start)) / 86400000 / 7);
    return [start, addDays(start, weeks * 7)];
  }
  const currentPanel = () => ["calendar-panel", "todos-panel", "projects-panel", "reminders-panel"].find((id) => !$(id).hidden);
  async function refresh({ sync = true, reuse = false } = {}) {
    const ticket = ++io.loadSerial;
    if (!io.session) {
      render();
      return false;
    }
    io.loading = true;
    io.lock();
    notice("正在加载日程…");
    const [start, end] = range();
    const panel = currentPanel();
    if (!reuse) loaded = todosLoaded = false;
    async function loadCalendar() {
      const calendar = await io.api("/events?" + new URLSearchParams({
        start_date: start, end_date: end, time_zone: zone, ...calendarFilter,
      }));
      if (ticket !== io.loadSerial) return;
      calendar.events.forEach((e) => safeInteger(e.version));
      calendar.todos.forEach(validateTodo);
      calendar.todo_plans.forEach(validateTodo);
      calendar.todo_occurrences.forEach((item) => validateTodoOccurrence(item, safeInteger, (code) => new ApiFailure(code)));
      events = calendar.events;
      calendarTodos = calendar.todos;
      calendarPlans = calendar.todo_plans;
      calendarOccurrences = calendar.todo_occurrences;
      loaded = true;
      reminders.update({ events, plans: calendarPlans, deadlines: calendarTodos, occurrences: calendarOccurrences, zone, start, end });
    }
    async function loadTodos() {
      const list = await io.api("/todos?" + new URLSearchParams({
        status: $("todo-status").value, due: $("todo-due").value, plan: $("todo-plan-filter").value,
        time_zone: zone, include_recurring: $("todo-include-recurring").value, start_date: start, end_date: end,
      }));
      if (ticket !== io.loadSerial) return;
      list.todos.forEach(validateTodo);
      (list.occurrences || []).forEach((item) => validateTodoOccurrence(item, safeInteger, (code) => new ApiFailure(code)));
      listOccurrences = list.occurrences || [];
      todos = list.todos;
      reference = list.reference;
      todosLoaded = true;
    }
    try {
      try { if (sync) await io.sync?.(); }
      catch (error) { if (!io.session?.offline || error.code !== "network") throw error; }
      if (ticket !== io.loadSerial) return false;
      if (!loaded && ["calendar-panel", "reminders-panel"].includes(panel)) await loadCalendar();
      else if (!loaded && reminders.enabled) void loadCalendar().catch(() => {
        if (ticket === io.loadSerial) reminders.update(null);
      });
      if (panel === "todos-panel" && !todosLoaded) await loadTodos();
      if (ticket !== io.loadSerial) return false;
      render();
      io.lock();
      notice(
        io.session.offline
          ? "离线视图 · 仅显示此浏览器已缓存的结果，筛选与分类沿用当时快照。草稿联网后打开核对再提交。"
          : io.session.baseline
          ? "查看已就绪；保存前请明确重建恢复基线。"
          : panel === "todos-panel" ? "已更新 · " + todos.length + " 项已建待办 · " + listOccurrences.length + " 项未生成的重复待办"
          : panel === "calendar-panel" ? "已更新 · " + events.length + " 个可见事件 · " + calendarTodos.length +
              " 项待办截止 · " + calendarPlans.length + " 项待办计划" : "已更新日程。",
      );
      projects.loadVisible();
      return true;
    } catch (e) {
      if (ticket === io.loadSerial) {
        events = [];
        calendarTodos = [];
        calendarPlans = [];
        calendarOccurrences = []; listOccurrences = [];
        todos = [];
        loaded = todosLoaded = false;
        reminders.update(null);
        render();
        showError(e);
      }
      return false;
    } finally {
      if (ticket === io.loadSerial) {
        io.loading = false;
        io.lock();
      }
    }
  }
  function render(changingView = false) {
    time.clear();
    calendarFilterLabel();
    const [start, end] = range();
    drawCalendar({
      start, end, selected, view, zone, loaded, unavailable: !io.session ? "登录后查看日程。" :
        changingView ? "正在加载日程…" : "未能读取日程，请刷新重试。",
      events: loaded ? events : [],
      calendarTodos: loaded ? calendarTodos : [],
      calendarPlans: loaded ? calendarPlans : [],
      calendarOccurrences: loaded ? calendarOccurrences : [],
    });
    todoFeature.render(todosLoaded ? todos : [], reference, todosLoaded, todosLoaded ? listOccurrences : []);
  }
  async function selectDay(day) {
    if (day < "1900-01-01" || day > "9998-12-31")
      throw new Error("页面支持 1900–9998 年，请选择范围内日期。");
    const previousStart = range()[0];
    finishDateNotice();
    selected = day;
    // The calendar response covers the entire visible week/month.
    if (loaded && previousStart === range()[0]) {
      render();
      return;
    }
    await refreshView(document.activeElement);
  }
  async function navigate(direction) {
    if (view === "week") return selectDay(addDays(selected, direction * 7));
    const d = calendarDate(selected.slice(0, 8) + "01");
    d.setUTCMonth(d.getUTCMonth() + direction);
    return selectDay(iso(d));
  }
  function switchView(nextView, trigger) {
    view = nextView;
    rememberDisplay();
    return refreshView(trigger);
  }
  async function refreshView(trigger) {
    const focus = trigger !== document.body && document.activeElement === trigger ? new AbortController() : null;
    if (focus) {
      // The read lock disables the trigger. Yield to any intervening navigation.
      const cancel = () => focus.abort();
      const options = { capture: true, signal: focus.signal };
      document.addEventListener("focusin", cancel, options);
      document.addEventListener("pointerdown", cancel, options);
      document.addEventListener("keydown", (event) => {
        if (event.key === "Tab") cancel();
      }, options);
    }
    try {
      loaded = false;
      render(true);
      io.lock();
      if (io.session) await refresh({ sync: false });
    } finally {
      if (focus && !focus.signal.aborted) {
        focus.abort();
        if (document.activeElement === document.body) restoreScheduleFocus(trigger);
      }
    }
  }
  function calendarFilterLabel() {
    const names = { events: "事件（含重复）", todo_plans: "待办计划", todo_deadlines: "待办截止" };
    const [start, end] = range();
    const kinds =
      calendarFilter.categories === "none"
        ? "未选择类别"
        : calendarFilter.categories
            .split(",")
            .map((k) => names[k])
            .join("、");
    $("calendar-filter-state").textContent =
      "日历筛选：" +
      start +
      " 至 " +
      addDays(end, -1) +
      " · " +
      kinds +
      " · " +
      (queryText(calendarFilter.q)
        ? "关键词「" + queryText(calendarFilter.q) + "」"
        : "未限定关键词") +
      " · " +
      zone;
    $("toggle-calendar-options").textContent =
      queryText(calendarFilter.q) || calendarFilter.categories !== "events,todo_plans,todo_deadlines"
        ? "筛选中" : "筛选";
    $("calendar-empty").hidden =
      !loaded || events.length + calendarPlans.length + calendarTodos.length + calendarOccurrences.length !== 0;
  }
  async function applyCalendarFilter(e) {
    e?.preventDefault();
    if (io.pending || io.busy || io.preparing || io.loading) return;
    const categories = [
      ["category-events", "events"],
      ["category-plans", "todo_plans"],
      ["category-deadlines", "todo_deadlines"],
    ]
      .filter(([id]) => $(id).checked)
      .map(([, name]) => name);
    calendarFilter = { categories: categories.join(",") || "none", q: $("calendar-keyword").value };
    rememberDisplay();
    calendarFilterLabel();
    if (io.session) await refresh({ sync: false });
  }
  // An open editor keeps its input zone until it closes, including during a retry.
  function applyWorkspaceZone() {
    const next = readDisplayZone();
    if (zone === next || document.querySelector("dialog[open]") || io.pending || io.busy || io.preparing || io.loading) return;
    const wasToday = selected === todayDate();
    zone = next;
    reference = null;
    reminders.update(null);
    if (wasToday) $("selected-date").value = selected = todayDate();
    loaded = todosLoaded = false;
    if (!io.session) render();
    else if (canLoadSelected()) void refresh({ sync: false });
  }
  function lock() {
    if (zone !== readDisplayZone() && canLoadSelected()) queueMicrotask(applyWorkspaceZone);
    if (panelRequested && canLoadSelected()) queueMicrotask(loadSelected);
    for (const id of [
      "previous",
      "next",
      "today",
      "selected-date",
      "month-view",
      "week-view",
      "todo-status",
      "todo-due",
      "todo-plan-filter",
      "todo-include-recurring",
      "refresh",
    ])
      $(id).disabled = io.loading || io.busy || io.preparing;
    for (const id of [
      "apply-filter",
      "clear-keyword",
      "calendar-keyword",
      "category-events",
      "category-plans",
      "category-deadlines",
    ])
      $(id).disabled = !io.session || io.loading || io.busy || io.preparing || !!io.pending;
  }
  function reset() {
    dateNotice = null;
    events = [];
    calendarTodos = [];
    calendarPlans = [];
    calendarOccurrences = []; listOccurrences = [];
    todos = [];
    reference = null;
    $("calendar-keyword").value = calendarFilter.q = "";
    $("selected-date").value = selected = todayDate();
    calendarFilterLabel();
    loaded = todosLoaded = false;
    panelRequested = false;
    reminders.update(null);
    render();
  }
  function canLoadSelected() {
    return io.session && !io.loading && !io.pending && !io.busy && !io.preparing && !io.accessing && !io.session.syncing;
  }
  function loadSelected() {
    if (!panelRequested || !canLoadSelected()) return;
    panelRequested = false;
    const panel = currentPanel();
    if (panel === "todos-panel" ? !todosLoaded : ["calendar-panel", "reminders-panel"].includes(panel) && !loaded)
      void refresh({ sync: false, reuse: true });
    else if (panel === "calendar-panel") render();
  }
  function mount() {
    document.addEventListener("personal-hub-panel-change", () => {
      panelRequested = true;
      queueMicrotask(loadSelected);
    });
    on("calendar-filter", "submit", applyCalendarFilter);
    on("toggle-calendar-options", "click", (event) => {
      const panel = $("calendar-options");
      panel.hidden = !panel.hidden;
      event.currentTarget.setAttribute("aria-expanded", String(!panel.hidden));
    });
    on("clear-keyword", "click", async () => {
      $("calendar-keyword").value = "";
      await applyCalendarFilter();
    });
    on("refresh", "click", refresh);
    on("previous", "click", () => navigate(-1));
    on("next", "click", () => navigate(1));
    on("today", "click", () => selectDay(todayDate()));
    const date = $("selected-date");
    bindDateNavigation(date, on, () => {
      if (!date.validity.valid) {
        date.value = selected;
        return showDateNotice("页面支持 1900–9998 年，已恢复原日期。", true);
      }
      return selectDay(date.value);
    }, () => showDateNotice("按 Enter 或离开日期框后跳转。"));
    on("month-view", "click", (event) => switchView("month", event.currentTarget));
    on("week-view", "click", (event) => switchView("week", event.currentTarget));
    window.addEventListener("personal-hub-display-zone", applyWorkspaceZone);
    document.addEventListener("close", applyWorkspaceZone, true);
    for (const id of ["todo-status", "todo-due", "todo-plan-filter", "todo-include-recurring"])
      on(id, "change", () => { rememberDisplay(); return refresh({ sync: false }); });
    const canRefresh = () =>
      io.session?.generation &&
      !io.pending &&
      !io.busy &&
      !io.preparing &&
      !io.loading &&
      document.activeElement !== date &&
      !document.querySelector(".hub-picker") &&
      !$("event-dialog").open &&
      !$("todo-dialog").open &&
      !$("series-dialog").open &&
      !$("project-dialog").open &&
      !$("todo-repeat-dialog").open &&
      !$("todo-occurrence-dialog").open &&
      document.visibilityState === "visible";
    setInterval(() => {
      if (canRefresh()) refresh();
    }, 60000);
  }
  return {
    refresh,
    render,
    lock,
    reset,
    mount,
    get zone() {
      return zone;
    },
    get selected() {
      return selected;
    },
    get reference() {
      return reference;
    },
  };
}
