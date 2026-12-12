import { $, node } from "/assets/shared/dom.js";
import { showError } from "./ui.js";
import { addDays } from "./dates.js";
import { ruleSummary } from "./recurrence.js";

// Rendering receives the current view; navigation and asynchronous state stay in calendar.js.
export function createCalendarView({ time, todoFeature, todoSeries, openEvent, selectDay, todayDate }) {
  const weekdays = ["一", "二", "三", "四", "五", "六", "日"];
  function coversDay(t, day) {
    if (t.type === "instant") return time.parts(t.at).date === day;
    if (t.type === "date") return t.date === day;
    if (t.type === "all_day") return t.start_date <= day && t.end_date > day;
    const start = time.parts(t.start_at),
      end = time.parts(t.end_at);
    const zero =
      end.time === "00:00:00" && !/[1-9]/.test(t.end_at.split(".")[1]?.slice(0, -1) || "");
    return start.date <= day && end.date >= day && !(end.date === day && zero);
  }
  function dayPlans(day, calendarPlans) {
    return calendarPlans.filter((t) => coversDay(t.execution_plan ?? t.plan, day));
  }
  function dayEvents(day, events) {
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
  function dateButton(day, selected, count) {
    const button = node("button", String(Number(day.slice(-2))), "date-button");
    button.type = "button";
    button.dataset.date = day;
    button.setAttribute("aria-label", count ? day + "，" + count + " 项" : day);
    button.setAttribute("aria-pressed", String(day === selected));
    if (day === todayDate()) {
      button.classList.add("today");
      button.setAttribute("aria-current", "date");
    }
    button.addEventListener("click", () => {
      selectDay(day).catch(showError);
    });
    return button;
  }
  return function render({
    start, end, selected, view, zone, loaded, unavailable,
    events, calendarTodos, calendarPlans, calendarOccurrences,
  }) {
    $("selected-date").value = selected;
    const lastDate = addDays(end, -1);
    $("period-title").textContent =
      view === "month"
        ? Number(selected.slice(0, 4)) + " 年 " + Number(selected.slice(5, 7)) + " 月"
        : start + " 至 " + (start.slice(0, 4) === lastDate.slice(0, 4) ? lastDate.slice(5) : lastDate);
    $("month-view").setAttribute("aria-pressed", String(view === "month"));
    $("week-view").setAttribute("aria-pressed", String(view === "week"));
    const grid = $("calendar-grid");
    const scroll = $("calendar-scroll");
    scroll.classList.toggle("week-scroll", view === "week");
    if (view === "week") {
      scroll.tabIndex = 0;
      scroll.setAttribute("role", "region");
      scroll.setAttribute("aria-label", "周视图，可横向滚动");
    } else {
      for (const attribute of ["tabindex", "role", "aria-label"]) scroll.removeAttribute(attribute);
    }
    const revealDay = view === "week" && !grid.querySelector(`.week-day.selected [data-date="${selected}"]`);
    const focusedDay = grid.contains(document.activeElement) && document.activeElement.dataset.date;
    grid.replaceChildren();
    grid.className = view + "-grid";
    if (view === "month")
      weekdays.forEach((day) => grid.append(node("div", "周" + day, "weekday")));
    for (let day = start, i = 0; day < end; day = addDays(day, 1), i++) {
      const cell = node("div", undefined, view === "month" ? "day" : "week-day");
      if (day === selected) cell.classList.add("selected");
      if (day.slice(0, 7) !== selected.slice(0, 7)) cell.classList.add("outside");
      const month = view === "month";
      const date = month ? node("div", undefined, "month-date") : cell;
      if (!month) cell.append(node("div", "周" + weekdays[i], "week-label"), dateButton(day, selected));
      else cell.append(date);
      const items = dayEvents(day, events);
      const entries = view === "month" ? node("div", undefined, "month-items") : cell;
      items.forEach((e) => entries.append(eventButton(e)));
      const plans = dayPlans(day, calendarPlans);
      if (!month && plans.length) cell.append(node("p", "执行计划", "week-section-label"));
      plans.forEach((t) => entries.append(todoFeature.planButton(t)));
      const dueItems = calendarTodos.filter((t) => todoFeature.day(t) === day);
      const occurrences = calendarOccurrences.filter((item) => item.nominal_date === day);
      if (!month && (dueItems.length || occurrences.length)) cell.append(node("p", "到期待办", "week-section-label"));
      dueItems.forEach((t) => entries.append(todoFeature.button(t)));
      occurrences.forEach((item) => entries.append(todoSeries.occurrenceButton(item)));
      if (month) {
        const count = entries.childElementCount;
        date.append(dateButton(day, selected, count));
        if (count) {
          const summary = node("p", count + " 项", "month-summary");
          summary.setAttribute("aria-hidden", "true");
          date.append(summary);
          cell.append(entries);
        }
      }
      grid.append(cell);
    }
    if (revealDay && scroll.scrollWidth > scroll.clientWidth) {
      // Move only the week strip, keeping the page and toolbar in place.
      const cell = grid.querySelector(".selected");
      const left = cell.getBoundingClientRect().left - scroll.getBoundingClientRect().left;
      if (left < 0 || left + cell.offsetWidth > scroll.clientWidth)
        scroll.scrollLeft += left - (scroll.clientWidth - cell.offsetWidth) / 2;
    }
    if (focusedDay) grid.querySelector(`[data-date="${focusedDay}"]`)?.focus({ preventScroll: true });
    $("agenda-title").textContent =
      Number(selected.slice(5, 7)) + " 月 " + Number(selected.slice(8)) + " 日";
    const agenda = $("agenda-list");
    agenda.replaceChildren();
    const dayList = dayEvents(selected, events);
    const selectedPlans = dayPlans(selected, calendarPlans);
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
      : "";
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
        node("p", loaded ? "这一天还没有安排，留点空白也很好。" : unavailable, "empty"),
      );
  };
}
