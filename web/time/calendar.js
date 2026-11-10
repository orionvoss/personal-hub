import { $, node } from "/assets/shared/dom.js";
import { ApiFailure, safeInteger, notice, showError, on } from "./ui.js";
import { calendarDate, iso, addDays } from "./dates.js";
import { ruleSummary } from "./recurrence.js";

import { validateTodo as validateTodoSnapshot, validateTodoOccurrence } from "./snapshot.js";
const validateTodo = (todo) =>
  validateTodoSnapshot(todo, safeInteger, (code) => new ApiFailure(code));
export function createCalendar({ io, time, todoFeature, openEvent, projects, reminders, todoSeries }) {
  const weekdays = ["一", "二", "三", "四", "五", "六", "日"];
  let zone = "Asia/Hong_Kong",
    view = "month",
    events = [],
    calendarTodos = [],
    calendarPlans = [],
    calendarOccurrences = [],
    listOccurrences = [],
    todos = [],
    loaded = false,
    reference = null;
  let calendarFilter = { categories: "events,todo_plans,todo_deadlines", q: "" };
  const queryText = (value) => value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
  let selected = todayDate();
  $("selected-date").value = selected;
  function todayDate() {
    return reference?.today || time.parts(new Date().toISOString()).date;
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
  async function refresh() {
    const ticket = ++io.loadSerial;
    if (!io.session) {
      render();
      return false;
    }
    io.loading = true;
    io.lock();
    notice("正在加载日历和待办…");
    const [start, end] = range();
    try {
      try { await io.sync?.(); }
      catch (error) { if (!io.session?.offline || error.code !== "network") throw error; }
      const [calendar, list] = await Promise.all([
        io.api(
          "/events?" +
            new URLSearchParams({
              start_date: start,
              end_date: end,
              time_zone: zone,
              ...calendarFilter,
            }),
        ),
        io.api(
          "/todos?" +
            new URLSearchParams({
              status: $("todo-status").value,
              due: $("todo-due").value,
              plan: $("todo-plan-filter").value,
              time_zone: zone,
              include_recurring: $("todo-include-recurring").value,
              start_date: start,
              end_date: end,
            }),
        ),
        projects.load(),
      ]);
      if (ticket !== io.loadSerial) return false;
      calendar.events.forEach((e) => safeInteger(e.version));
      list.todos.forEach(validateTodo);
      calendar.todos.forEach(validateTodo);
      calendar.todo_plans.forEach(validateTodo);
      calendar.todo_occurrences.forEach((item) => validateTodoOccurrence(item, safeInteger, (code) => new ApiFailure(code)));
      (list.occurrences || []).forEach((item) => validateTodoOccurrence(item, safeInteger, (code) => new ApiFailure(code)));
      events = calendar.events;
      calendarTodos = calendar.todos;
      calendarPlans = calendar.todo_plans;
      calendarOccurrences = calendar.todo_occurrences;
      listOccurrences = list.occurrences || [];
      todos = list.todos;
      reference = list.reference;
      loaded = true;
      reminders.update({ events, plans: calendarPlans, deadlines: calendarTodos, occurrences: calendarOccurrences, zone, start, end });
      render();
      io.lock();
      notice(
        io.session.offline
          ? "离线视图 · 仅显示此浏览器已缓存的结果，筛选与分类沿用当时快照。草稿联网后打开核对再提交。"
          : io.session.baseline
          ? "查看已就绪；保存前请明确重建恢复基线。"
          : "已更新 · " +
              events.length +
              " 个可见事件 · " +
              calendarTodos.length +
              " 项待办截止 · " +
              calendarPlans.length +
              " 项待办计划 · " +
              todos.length + " 项已建待办 · " + listOccurrences.length + " 项未生成的重复待办",
      );
      return true;
    } catch (e) {
      if (ticket === io.loadSerial) {
        events = [];
        calendarTodos = [];
        calendarPlans = [];
        calendarOccurrences = []; listOccurrences = [];
        todos = [];
        loaded = false;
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
  function coversDay(t, day) {
    if (t.type === "all_day") return t.start_date <= day && t.end_date > day;
    const start = time.parts(t.start_at),
      end = time.parts(t.end_at);
    const zero =
      end.time === "00:00:00" && !/[1-9]/.test(t.end_at.split(".")[1]?.slice(0, -1) || "");
    return start.date <= day && end.date >= day && !(end.date === day && zero);
  }
  function dayPlans(day) {
    return calendarPlans.filter((t) => coversDay(t.execution_plan ?? t.plan, day));
  }
  function dayEvents(day) {
    return events.filter((e) => coversDay(e.data.time, day));
  }
  function eventButton(event, agenda = false) {
    const t = event.data.time;
    const button = node("button", undefined, agenda ? "agenda-card" : "event-chip");
    button.type = "button";
    if (t.type === "all_day") button.classList.add("all-day");
    if (t.type === "timed" && time.parts(t.start_at).date !== time.parts(t.end_at).date)
      button.classList.add("cross-day");
    if (agenda) {
      button.append(
        node("p", time.timeLabel(event, true), "event-time"),
        node("strong", (event.series_id ? "↻ " : "") + event.data.title),
      );
      if (event.data.location) button.append(node("small", event.data.location));
      if (event.data.description) button.append(node("small", event.data.description));
      if (event.series_id)
        button.append(
          node("small", ruleSummary(event.rule) + (event.exception ? " · 已改单次" : "")),
        );
    } else
      button.textContent =
        (event.series_id ? "↻ " : "") + time.timeLabel(event) + " · " + event.data.title;
    button.addEventListener("click", () => {
      openEvent(event).catch(showError);
    });
    return button;
  }
  function dateButton(day) {
    const button = node("button", String(Number(day.slice(-2))), "date-button");
    button.type = "button";
    button.setAttribute("aria-label", day + " 选择日期");
    button.setAttribute("aria-pressed", String(day === selected));
    if (day === todayDate()) button.classList.add("today");
    button.addEventListener("click", () => {
      selectDay(day).catch(showError);
    });
    return button;
  }
  function render() {
    time.clear();
    calendarFilterLabel();
    const [start, end] = range();
    $("selected-date").value = selected;
    $("period-title").textContent =
      view === "month"
        ? Number(selected.slice(0, 4)) + " 年 " + Number(selected.slice(5, 7)) + " 月"
        : start + " — " + addDays(end, -1);
    $("month-view").setAttribute("aria-pressed", String(view === "month"));
    $("week-view").setAttribute("aria-pressed", String(view === "week"));
    const grid = $("calendar-grid");
    grid.replaceChildren();
    grid.className = view + "-grid";
    if (view === "month")
      weekdays.forEach((day) => grid.append(node("div", "周" + day, "weekday")));
    for (let day = start, i = 0; day < end; day = addDays(day, 1), i++) {
      const cell = node("div", undefined, view === "month" ? "day" : "week-day");
      if (day === selected) cell.classList.add("selected");
      if (day.slice(0, 7) !== selected.slice(0, 7)) cell.classList.add("outside");
      if (view === "week") cell.append(node("div", "周" + weekdays[i], "week-label"));
      cell.append(dateButton(day));
      const items = dayEvents(day);
      if (view === "month") items.forEach((e) => cell.append(eventButton(e)));
      else
        for (const [type, label] of [
          ["all_day", "全天"],
          ["timed", "定时 · 可重叠"],
        ]) {
          cell.append(node("p", label, "week-section-label"));
          const list = items.filter((e) => e.data.time.type === type);
          list.forEach((e) => cell.append(eventButton(e)));
          if (list.length === 0) cell.append(node("p", "—", "empty"));
        }
      const plans = dayPlans(day);
      if (view === "week") cell.append(node("p", "待办计划 · 执行区间", "week-section-label"));
      plans.forEach((t) => cell.append(todoFeature.planButton(t)));
      const dueItems = calendarTodos.filter((t) => todoFeature.day(t) === day);
      if (view === "week") cell.append(node("p", "到期待办 · 截止点", "week-section-label"));
      dueItems.forEach((t) => cell.append(todoFeature.button(t)));
      calendarOccurrences.filter((item) => item.nominal_date === day)
        .forEach((item) => cell.append(todoSeries.occurrenceButton(item)));
      grid.append(cell);
    }
    $("agenda-title").textContent =
      Number(selected.slice(5, 7)) + " 月 " + Number(selected.slice(8)) + " 日";
    const agenda = $("agenda-list");
    agenda.replaceChildren();
    const dayList = dayEvents(selected);
    const selectedPlans = dayPlans(selected);
    const dayTodos = calendarTodos.filter((t) => todoFeature.day(t) === selected);
    const dayOccurrences = calendarOccurrences.filter((item) => item.nominal_date === selected);
    $("agenda-count").textContent = loaded
      ? dayList.length +
        " 个事件 · " +
        dayTodos.length +
        " 项待办截止 · " +
        selectedPlans.length +
        " 项待办计划 · " + dayOccurrences.length + " 项未生成的重复待办 · " +
        zone
      : "连接后加载";
    dayList.forEach((e) => agenda.append(eventButton(e, true)));
    if (selectedPlans.length) {
      agenda.append(node("p", "待办计划 · 执行区间", "week-section-label"));
      selectedPlans.forEach((t) => agenda.append(todoFeature.planButton(t, true)));
    }
    if (dayTodos.length) {
      agenda.append(node("p", "到期待办 · 截止点", "week-section-label"));
      dayTodos.forEach((t) => agenda.append(todoFeature.button(t, true)));
    }
    if (dayOccurrences.length) {
      agenda.append(node("p", "重复待办 · 尚未生成独立记录", "week-section-label"));
      dayOccurrences.forEach((item) => agenda.append(todoSeries.occurrenceButton(item, "agenda")));
    }
    if (dayList.length + dayTodos.length + selectedPlans.length + dayOccurrences.length === 0)
      agenda.append(
        node("p", loaded ? "这一天还没有安排，留点空白也很好。" : "登录后查看日程。", "empty"),
      );
    todoFeature.render(todos, reference, loaded, listOccurrences);
  }
  async function selectDay(day) {
    if (day < "1900-01-01" || day > "9998-12-31")
      throw new Error("页面支持 1900–9998 年，请选择范围内日期。");
    selected = day;
    render();
    io.lock();
    if (io.session) await refresh();
  }
  async function navigate(direction) {
    if (view === "week") return selectDay(addDays(selected, direction * 7));
    const d = calendarDate(selected.slice(0, 8) + "01");
    d.setUTCMonth(d.getUTCMonth() + direction);
    return selectDay(iso(d));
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
    calendarFilterLabel();
    if (io.session) await refresh();
  }
  function lock() {
    for (const id of [
      "previous",
      "next",
      "today",
      "selected-date",
      "month-view",
      "week-view",
      "apply-zone",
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
    events = [];
    calendarTodos = [];
    calendarPlans = [];
    calendarOccurrences = []; listOccurrences = [];
    todos = [];
    reference = null;
    loaded = false;
    reminders.update(null);
    render();
  }
  function mount() {
    on("calendar-filter", "submit", applyCalendarFilter);
    on("clear-keyword", "click", async () => {
      $("calendar-keyword").value = "";
      await applyCalendarFilter();
    });
    on("refresh", "click", refresh);
    on("previous", "click", () => navigate(-1));
    on("next", "click", () => navigate(1));
    on("today", "click", () => selectDay(todayDate()));
    on("selected-date", "change", () => selectDay($("selected-date").value));
    on("month-view", "click", async () => {
      view = "month";
      render();
      io.lock();
      if (io.session) await refresh();
    });
    on("week-view", "click", async () => {
      view = "week";
      render();
      io.lock();
      if (io.session) await refresh();
    });
    on("apply-zone", "click", async () => {
      const candidate = $("display-zone").value;
      try {
        new Intl.DateTimeFormat("en", { timeZone: candidate }).format();
      } catch (_) {
        throw new ApiFailure("unknown_time_zone");
      }
      zone = candidate;
      reference = null;
      render();
      io.lock();
      if (io.session) await refresh();
    });
    for (const id of ["todo-status", "todo-due", "todo-plan-filter", "todo-include-recurring"]) on(id, "change", refresh);
    const canRefresh = () =>
      io.session?.generation &&
      !io.pending &&
      !io.busy &&
      !io.preparing &&
      !io.loading &&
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
    document.addEventListener("visibilitychange", () => {
      if (canRefresh()) refresh();
    });
    window.addEventListener("focus", () => {
      if (canRefresh()) refresh();
    });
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
