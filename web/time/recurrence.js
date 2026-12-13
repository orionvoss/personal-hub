import { addDays, calendarDate } from "./dates.js";

const weekdays = ["一", "二", "三", "四", "五", "六", "日"];
const units = { daily: "天", weekly: "周", monthly: "个月", yearly: "年" };
const single = { daily: "每天", weekly: "每周", monthly: "每月", yearly: "每年" };
const maxNewInterval = 11;

function intervalLabel(frequency, interval) {
  return interval === 1 ? single[frequency] : "每 " + interval + " " + units[frequency];
}

export function setIntervalOptions(select, frequency, savedInterval, value = select.value) {
  const options = Array.from({ length: maxNewInterval }, (_, index) => {
    const interval = index + 1;
    return new Option(intervalLabel(frequency, interval), interval, interval === 1);
  });
  if (savedInterval > maxNewInterval)
    options.push(new Option(intervalLabel(frequency, savedInterval) + "（历史间隔）", savedInterval));
  const selected = String(value);
  if (selected && !options.some((option) => option.value === selected))
    options.push(new Option(intervalLabel(frequency, selected) + "（原草稿值）", selected));
  select.replaceChildren(...options);
  select.value = selected;
}

export function canSaveInterval(value, savedInterval) {
  const interval = Number(value);
  return Number.isInteger(interval) && interval >= 1 &&
    (interval <= maxNewInterval || interval === savedInterval);
}

export function ruleSummary(rule) {
  if (!rule) return "单次事件";
  if (!rule.interval) return "请选择重复间隔";
  let text = intervalLabel(rule.frequency, rule.interval);
  if (rule.frequency === "weekly")
    text += rule.weekdays.length === 1 && rule.interval === 1
      ? weekdays[rule.weekdays[0] - 1]
      : " · " + rule.weekdays.map((d) => "周" + weekdays[d - 1]).join("、");
  if (rule.ending.type === "count") text += " · 共 " + rule.ending.count + " 次（含起始）";
  else if (rule.ending.type === "until") text += " · 至 " + rule.ending.date + "（包含）";
  else text += " · 不结束";
  return text;
}

// Start with the selected day as a suggestion. The first explicit weekday
// replaces it; subsequent selections form a weekly set. Always seek from the
// user's date, so toggling days cannot keep pushing the series into next week.
export function weeklySelection(name, date, move, changed) {
  const inputs = [...document.querySelectorAll('[name="' + name + '"]')];
  let anchor = "", suggested = false;
  const weekday = (value) => (calendarDate(value).getUTCDay() + 6) % 7 + 1;
  function select(days, initial = date.value) {
    anchor = initial;
    suggested = !days?.length;
    const checked = suggested && anchor ? [weekday(anchor)] : (days || []).map(Number);
    for (const box of inputs) box.checked = checked.includes(Number(box.value));
  }
  function align() {
    if (!anchor) return;
    const days = inputs.filter((box) => box.checked).map((box) => Number(box.value));
    if (!days.length) return;
    const first = Math.min(...days.map((n) => (n - weekday(anchor) + 7) % 7));
    move(addDays(anchor, first));
  }
  for (const box of inputs) box.addEventListener("change", () => {
    if (suggested && box.checked) {
      for (const other of inputs) other.checked = other === box;
    }
    if (!inputs.some((item) => item.checked)) box.checked = true;
    suggested = false;
    align();
    changed();
  });
  return {
    select,
    dateChanged(weekly) {
      if (!date.value) return;
      anchor = date.value;
      if (!weekly || suggested) select([]);
      else align();
    },
    get anchor() { return anchor; },
    get suggested() { return suggested; },
  };
}

export function readRule(frequency, prefix) {
  const input = (suffix) => document.getElementById(prefix + "-" + suffix);
  const ending = { type: input("ending").value };
  if (ending.type === "count") ending.count = Number(input("count").value);
  if (ending.type === "until") ending.date = input("until").value;
  const selected = input("weekdays").querySelectorAll("input:checked");
  return { frequency, interval: Number(input("interval").value), ending,
    weekdays: frequency === "weekly" ? [...selected].map((box) => Number(box.value)) : [] };
}

// Recurring tasks are date-based. Only offer a series when the whole form
// can be represented by the series contract, including its task relations.
export function taskRecurrence(move, editing) {
  const field = (id) => document.getElementById(id);
  const frequency = field("todo-repeat-quick"), date = field("todo-plan-start-date");
  weekdays.forEach((day, i) => {
    const label = document.createElement("label"), box = document.createElement("input");
    box.type = "checkbox"; box.name = "task-weekday"; box.value = i + 1;
    label.append(box, "周" + day);
    field("task-weekdays").append(label);
  });
  const weekly = weeklySelection("task-weekday", date, move, render);
  const rule = () => frequency.value ? readRule(frequency.value, "task") : null;
  function render() {
    const recurring = !!frequency.value, ending = field("task-ending").value;
    field("task-rule").hidden = !recurring;
    field("task-weekdays").hidden = frequency.value !== "weekly";
    for (const key of ["count", "until"]) {
      field("task-" + key + "-field").hidden = ending !== key;
      field("task-" + key).required = recurring && ending === key;
    }
    field("task-summary").textContent = recurring ? ruleSummary(rule()) : "";
    field("todo-plan-date-label").textContent = recurring ? "首次" : "日期";
    field("todo-add-time").hidden = recurring || field("todo-plan-kind").value === "timed";
    field("remove-first-todo-plan").hidden = recurring;
    field("todo-add-deadline").hidden = recurring || field("todo-kind").value !== "none";
    field("todo-extra-plan-fields").hidden = recurring || field("todo-plan-kind").value === "none";
    field("todo-completed").closest("label").hidden = recurring;
    field("todo-advanced-details").querySelector("summary").textContent = recurring ? "关联与子任务" : "完成状态、更多时段与子任务";
    frequency.hidden = editing() || field("todo-plan-kind").value !== "all_day" ||
      field("todo-kind").value !== "none" || field("todo-completed").checked || !!field("todo-extra-plans").childElementCount;
  }
  function reset(saved) {
    const data = saved?.rule;
    frequency.value = data?.frequency || "";
    setIntervalOptions(field("task-interval"), frequency.value || "daily", null, data?.interval || 1);
    field("task-ending").value = data?.ending.type || "never";
    field("task-count").value = data?.ending.count ?? 10;
    field("task-until").value = data?.ending.date || date.value;
    field("task-options").open = !!data && (data.interval !== 1 || data.ending.type !== "never");
    weekly.select(saved?.suggested ? [] : data?.weekdays, saved?.anchor);
    render();
  }
  function dateChanged() {
    weekly.dateChanged(frequency.value === "weekly");
    render();
  }
  date.addEventListener("change", dateChanged);
  frequency.addEventListener("change", () => {
    weekly.select([]);
    setIntervalOptions(field("task-interval"), frequency.value || "daily", null);
    render();
  });
  field("task-ending").addEventListener("change", () => {
    if (field("task-until").value < date.value) field("task-until").value = date.value;
  });
  field("task-rule").addEventListener("change", render);
  return { reset, render, rule, dateChanged, capture: () => frequency.value
    ? { rule: rule(), anchor: weekly.anchor, suggested: weekly.suggested } : null };
}
