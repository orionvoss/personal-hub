import { $ } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";
import { showError } from "./ui.js";

// Navigation only: use the existing feature handlers, locks and draft lifecycle.
export function mountTimeWorkspace(io) {
  const url = new URL(location.href), day = url.searchParams.get("day"),
    create = url.searchParams.get("create");
  const target = new Map([
    ["todo", ["todos-panel", "new-todo"]],
    ["event", ["calendar-panel", "new-event"]],
  ]).get(create);
  if (day !== null) {
    const parsed = /^\d{4}-\d{2}-\d{2}$/.test(day) ? new Date(day + "T00:00:00Z") : null;
    if (url.searchParams.getAll("day").length === 1 && parsed && Number.isFinite(parsed.getTime()) &&
        parsed.toISOString().slice(0, 10) === day && day >= "1900-01-01" && day <= "9998-12-31") {
      $("selected-date").value = day;
      $("selected-date").dispatchEvent(new Event("change"));
      revealPanel("todos-panel");
    } else showError(new Error("日程入口的日期无效，请重新选择日期。"));
    url.searchParams.delete("day");
  }
  const valid = target && url.searchParams.getAll("create").length === 1 && !url.searchParams.has("open");
  if (create !== null) url.searchParams.delete("create");
  if (day !== null || create !== null) history.replaceState(history.state, "", url.pathname + url.search + url.hash);
  if (!valid) return;
  revealPanel(target[0]);
  let pending = true;
  const lock = io.lock;
  io.lock = (...args) => {
    const result = lock(...args);
    if (pending && io.session && !io.accessing && !$(target[1]).disabled) {
      pending = false;
      const own = io.session;
      queueMicrotask(() => {
        if (own === io.session && !$(target[1]).disabled) $(target[1]).click();
      });
    }
    return result;
  };
}
