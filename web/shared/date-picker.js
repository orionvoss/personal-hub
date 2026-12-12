import { node } from "/assets/shared/dom.js";

// Work with civil dates only. UTC is a stable grid for arithmetic, never a
// conversion of an event instant. The owning editor still resolves local times.
const pad = (n) => String(n).padStart(2, "0");
const civil = (day) => new Date(day + "T00:00:00Z");
const iso = (date) => date.toISOString().slice(0, 10);
function shift(day, days, months = 0) {
  const date = civil(day);
  if (months) {
    const original = date.getUTCDate();
    date.setUTCDate(1);
    date.setUTCMonth(date.getUTCMonth() + months + 1, 0);
    date.setUTCDate(Math.min(original, date.getUTCDate()));
  }
  date.setUTCDate(date.getUTCDate() + days);
  if (date.getUTCFullYear() < 1) return "0000-12-31";
  if (date.getUTCFullYear() > 9999) return null;
  return iso(date);
}

function button(text, action, label) {
  const item = node("button", text);
  item.type = "button";
  item.onclick = action;
  if (label) item.setAttribute("aria-label", label);
  return item;
}

function clock(value, seconds) {
  const row = node("div", undefined, "picker-clock");
  const parts = value.split(":");
  const fields = (seconds ? ["时", "分", "秒"] : ["时", "分"]).map((unit, i) => {
    const select = node("select");
    select.setAttribute("aria-label", unit);
    for (let n = 0; n < (i ? 60 : 24); n++) select.add(new Option(pad(n)));
    select.value = parts[i] || "00";
    row.append(select, unit);
    return select;
  });
  return { row, value: () => fields.map((field) => field.value).join(":") };
}

// Segmented native fields emit change for each digit. Only navigation fields
// defer keyboard changes. Editor input/change and draft capture stay native.
export function bindDateNavigation(field, on, apply, pending) {
  let typing = false, dirty = false;
  function finish() {
    typing = false;
    if (!dirty) return;
    dirty = false;
    if (!field.disabled) return apply();
  }
  on(field.id, "keydown", (event) => {
    if (event.key === "Enter") return finish();
    if (/^(\d|Backspace|Delete|ArrowUp|ArrowDown)$/.test(event.key) && !event.altKey) typing = true;
  });
  on(field.id, "change", (event) => {
    dirty = true;
    if (!typing || !event.isTrusted) return finish();
    pending();
  });
  on(field.id, "blur", finish);
}

export function mountDatePicker(reference) {
  // Keep OS wheels on touch devices and native widgets on older engines.
  if (!HTMLElement.prototype.showPopover || !CSS.supports("selector(input::-webkit-calendar-picker-indicator)")) return;
  document.documentElement.classList.add("has-date-picker");
  const desktop = matchMedia("(pointer: fine)");
  let active;
  function trigger(event) {
    const field = event.target;
    if (!(field instanceof HTMLInputElement) || !desktop.matches ||
        !["date", "month", "datetime-local", "time"].includes(field.type) ||
        field.matches(":disabled, [readonly]")) return;
    if (event.type === "keydown" && !(event.key === "F4" || event.key === " " ||
        (event.altKey && event.key === "ArrowDown"))) return;
    event.preventDefault();
    active?.close();
    active = openPicker(field, reference(field), () => { active = null; });
  }
  document.addEventListener("click", trigger);
  document.addEventListener("keydown", trigger);
}

function openPicker(field, today, done) {
  const monthOnly = field.type === "month", timeOnly = field.type === "time";
  const timed = timeOnly || field.type === "datetime-local";
  const original = field.value;
  const [selected, localTime] = original.split("T");
  const start = field.dataset.rangeStart && document.getElementById(field.dataset.rangeStart).value;
  const lower = start && start > field.min ? start : field.min || "0001-01-01";
  const upper = field.max || "9999-12-31";
  const min = monthOnly ? lower.slice(0, 7) + "-01" : lower;
  const max = monthOnly ? upper.slice(0, 7) + "-01" : upper;
  const clamp = (day) => !day || day > max ? max : day < min ? min : day;
  const initial = /^\d{4}-/.test(selected) ? selected : today;
  let cursor = clamp(monthOnly ? initial.slice(0, 7) + "-01" : initial);
  let months = monthOnly;
  const owner = field.closest("dialog") || document.body;
  const panel = node("div", undefined, "hub-picker");
  panel.popover = "manual";
  panel.setAttribute("role", "dialog");
  panel.setAttribute("aria-label", field.labels[0]?.textContent.trim() || field.ariaLabel || "选择日期");
  const controller = new AbortController();
  const { signal } = controller;
  function close(restore = false) {
    controller.abort();
    panel.remove();
    done();
    if (restore) field.focus({ preventScroll: true });
  }
  function commit(value) {
    if (!field.getClientRects().length || field.matches(":disabled, [readonly]") || field.value !== original) {
      close();
      return;
    }
    close(true);
    field.value = value;
    if (field.value === original && value) return;
    for (const type of ["input", "change"]) field.dispatchEvent(new Event(type, { bubbles: true }));
  }

  const header = node("div", undefined, "picker-head");
  const prev = button("‹", () => page(-1, prev));
  const next = button("›", () => page(1, next));
  const year = node("input");
  year.type = "number";
  year.min = min.slice(0, 4);
  year.max = max.slice(0, 4);
  year.setAttribute("aria-label", "年份");
  year.onfocus = () => year.select();
  function setYear() {
    const delta = year.valueAsNumber - Number(cursor.slice(0, 4));
    if (!year.validity.valid || !delta) {
      year.value = cursor.slice(0, 4);
      return;
    }
    cursor = clamp(shift(cursor, 0, delta * 12));
    render();
  }
  year.oninput = () => {
    if (/^\d{4}$/.test(year.value) && year.validity.valid) setYear();
  };
  year.onchange = setYear;
  const month = button("", () => {
    months = !months;
    render(true);
  }, "切换月份");
  month.hidden = monthOnly;
  header.append(prev, year, "年", month, next);
  const grid = node("div");
  if (!timeOnly) panel.append(header, grid);
  const time = timed && clock(timeOnly ? original : localTime || "", field.step === "1");
  if (start) panel.append(node("div", "起始日期 · " + start, "picker-range"));
  if (timed) panel.append(time.row);

  function choose(day) {
    if (monthOnly) commit(day.slice(0, 7));
    else if (months || timed) {
      cursor = day;
      months = false;
      render(true);
    } else commit(day);
  }
  const actions = node("div", undefined, "picker-actions");
  if (!timeOnly) {
    const now = button(monthOnly ? "本月" : "今天", () => {
      months = monthOnly;
      choose(today);
    });
    now.disabled = monthOnly ? today.slice(0, 7) < min.slice(0, 7) || today.slice(0, 7) > max.slice(0, 7)
      : today !== clamp(today);
    actions.append(now);
  }
  if (!field.required) actions.append(button("清除", () => commit("")));
  const cancel = button("取消", () => close(true));
  cancel.className = "picker-cancel";
  actions.append(cancel);
  if (timed) {
    const apply = button("确定", () => commit((timeOnly ? "" : cursor + "T") + time.value()));
    apply.className = "primary";
    actions.append(apply);
  }
  panel.append(actions);

  function page(direction, source) {
    cursor = clamp(shift(cursor, 0, direction * (months ? 12 : 1)));
    render();
    if (source.disabled) focusCell();
  }
  function focusCell() {
    grid.querySelector('[tabindex="0"]').focus({ preventScroll: true });
  }
  function render(focus = false) {
    year.value = cursor.slice(0, 4);
    month.textContent = Number(cursor.slice(5, 7)) + " 月 ▾";
    const unit = months ? 4 : 7;
    prev.disabled = cursor.slice(0, unit) === min.slice(0, unit);
    next.disabled = cursor.slice(0, unit) === max.slice(0, unit);
    prev.setAttribute("aria-label", months ? "上一年" : "上个月");
    next.setAttribute("aria-label", months ? "下一年" : "下个月");
    grid.className = months ? "picker-months" : "picker-days";
    grid.replaceChildren();
    const first = cursor.slice(0, 8) + "01";
    const offset = (civil(first).getUTCDay() + 6) % 7;
    if (!months) for (const name of "一二三四五六日") grid.append(node("span", name));
    for (let i = 0; i < (months ? 12 : 42); i++) {
      const day = months ? cursor.slice(0, 5) + pad(i + 1) + "-01" : shift(first, i - offset);
      if (!day) break;
      const value = months ? day.slice(0, 7) : day;
      const item = button(months ? (i + 1) + " 月" : Number(day.slice(8)), () => {
        choose(months ? clamp(shift(cursor, 0, i + 1 - Number(cursor.slice(5, 7)))) : day);
      }, value);
      item.disabled = !clamp(day).startsWith(value);
      item.tabIndex = cursor.startsWith(value) ? 0 : -1;
      if (!months && !day.startsWith(first.slice(0, 7))) item.className = "adjacent";
      if (today.startsWith(value)) item.setAttribute("aria-current", "date");
      if ((timed ? cursor : selected).startsWith(value)) item.setAttribute("aria-pressed", "true");
      grid.append(item);
    }
    if (focus) focusCell();
    if (panel.isConnected) position();
  }

  function position() {
    if (!field.getClientRects().length || field.matches(":disabled, [readonly]")) return close();
    const anchor = field.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = panel;
    const below = innerHeight - anchor.bottom;
    const top = below >= height + 14 || below >= anchor.top
      ? anchor.bottom + 6 : anchor.top - height - 6;
    panel.style.left = Math.max(8, Math.min(anchor.left, document.documentElement.clientWidth - width - 8)) + "px";
    panel.style.top = Math.max(8, Math.min(top, innerHeight - height - 8)) + "px";
  }
  panel.onkeydown = (event) => {
    const { key, target } = event;
    if (key === "Tab") {
      const controls = panel.querySelectorAll("button:enabled:not([hidden]):not([tabindex='-1']), input, select");
      if (target === controls[event.shiftKey ? 0 : controls.length - 1]) {
        event.preventDefault();
        close(true);
      }
    } else if (key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(true);
    } else if (target === year && key === "Enter") {
      event.preventDefault();
      setYear();
      focusCell();
    } else if (grid.contains(target)) {
      const columns = months ? 3 : 7;
      const delta = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns }[key];
      if (delta) cursor = clamp(shift(cursor, months ? 0 : delta, months ? delta : 0));
      else if (key === "PageUp" || key === "PageDown")
        cursor = clamp(shift(cursor, 0, (key === "PageUp" ? -1 : 1) * (months || event.shiftKey ? 12 : 1)));
      else return;
      event.preventDefault();
      render(true);
      grid.querySelector(":focus")?.scrollIntoView({ block: "nearest" });
    }
  };
  owner.append(panel);
  if (!timeOnly) render();
  panel.showPopover();
  position();
  if (timeOnly) time.row.firstChild.focus();
  else focusCell();
  const outside = (event) => { if (!panel.contains(event.target)) close(); };
  document.addEventListener("pointerdown", outside, { capture: true, signal });
  document.addEventListener("focusin", outside, { signal });
  owner.addEventListener("close", () => close(), { signal });
  document.addEventListener("personal-hub-access-state", (event) => {
    if (event.detail.mode === "signed-out") close();
  }, { signal });
  window.addEventListener("resize", position, { signal });
  document.addEventListener("scroll", (event) => {
    if (!panel.contains(event.target)) position();
  }, { capture: true, signal });
  return { close };
}
