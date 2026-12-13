import { $, node } from "/assets/shared/dom.js";
import { referenceHref } from "/assets/domains.js";
import { formatAmount, labels } from "/assets/finance/presentation.js";
import { readDisplayZone } from "/assets/shared/preferences.js";

const nextDay = (day) => new Date(Date.parse(day + "T12:00:00Z") + 86400000).toISOString().slice(0, 10);

function replaceRows(id, rows) {
  const list = $(id);
  const focused = list.contains(document.activeElement) ? document.activeElement : null;
  list.replaceChildren(...rows);
  if (focused) {
    const replacement = [...list.querySelectorAll("a")].find((link) => link.dataset.objectId === focused.dataset.objectId);
    (replacement || list.parentElement.querySelector(".panel-heading a")).focus();
  }
}

export function createDashboard(io) {
  let serial = 0;
  function clear() {
    serial++;
    $("today-tasks").replaceChildren(); $("recent-records").replaceChildren();
    $("today-count").textContent = "";
    $("today-label").textContent = "";
    $("today-state").textContent = "登录后查看今日计划与截止。";
    $("recent-state").textContent = "登录后查看最近更新的记账流水。";
  }
  function recent(own) {
    if (own.syncIncomplete) {
      replaceRows("recent-records", []);
      $("recent-state").textContent = "同步副本尚未完整，请联网后刷新。";
      return;
    }
    const endpoints = new Map(), records = [];
    for (const [key, item] of own.state) {
      if (!key.startsWith("finance:") || item.deleted) continue;
      if (item.kind === "account") for (const endpoint of item.data.currencies) endpoints.set(endpoint.id, endpoint.currency);
      if (item.kind === "transaction") records.push(item);
    }
    records.sort((a, b) => b.updated_at.localeCompare(a.updated_at) || a.id.localeCompare(b.id));
    const rows = [];
    for (const item of records.slice(0, 5)) {
      const data = item.data, row = node("li", undefined, "record-row"), content = node("div");
      const link = node("a", data.category || labels[data.kind]);
      link.href = referenceHref("finance", item.id);
      link.dataset.objectId = item.id;
      content.append(link, node("p", data.date + " · " + labels[data.kind] + (data.note ? " · " + data.note : "")));
      const amounts = node("div", undefined, "record-amount");
      for (const leg of ["from", "to"]) if (data[leg]) amounts.append(node("span", (leg === "from" ? "− " : "+ ") + formatAmount(data[leg].amount) + " " + (endpoints.get(data[leg].endpoint) || "")));
      row.append(content, amounts);
      rows.push(row);
    }
    if (!rows.length) rows.push(node("li", "还没有记账流水。", "empty"));
    replaceRows("recent-records", rows);
    $("recent-state").textContent = [own.offline ? "离线副本" : "", records.length > 5 ? "显示最近 5 笔" : ""]
      .filter(Boolean).join(" · ");
  }
  async function load() {
    const own = io.session, ticket = ++serial;
    if (!own) return;
    const zone = readDisplayZone();
    const dateFormat = new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit" });
    const clockFormat = new Intl.DateTimeFormat("zh-CN", { timeZone: zone, hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
    const localTime = (value, day) => {
      const date = new Date(value), dateLabel = dateFormat.format(date);
      return (dateLabel === day ? "" : dateLabel + " ") + clockFormat.format(date);
    };
    recent(own);
    $("today-state").textContent = "正在读取今日安排…";
    try {
      const query = (due, plan, day) => "/todos?" + new URLSearchParams({ status: "incomplete", due, plan, time_zone: zone,
        include_recurring: "true", start_date: day, end_date: nextDay(day) });
      const parts = Object.fromEntries(dateFormat.formatToParts(new Date()).map(({ type, value }) => [type, value]));
      let day = parts.year + "-" + parts.month + "-" + parts.day;
      const readToday = (date) => Promise.all([
        io.api(query("today", "all", date)), io.api(query("all", "today", date)),
      ]);
      let [due, planned] = await readToday(day);
      if (ticket !== serial || own !== io.session) return;
      if (!own.offline && due.reference.today !== day) {
        day = due.reference.today;
        [due, planned] = await readToday(day);
      }
      if (ticket !== serial || own !== io.session) return;
      if (due.reference.today !== day || due.reference.today !== planned.reference.today)
        throw new Error("读取期间日期已变化，请刷新工作台。");
      const tasks = new Map();
      for (const task of due.todos) tasks.set(task.id, { task, due: true });
      for (const task of planned.todos) {
        const earlier = tasks.get(task.id);
        if (earlier && earlier.task.version !== task.version)
          throw new Error("读取期间任务已变化，请刷新工作台。");
        tasks.set(task.id, { ...earlier, task });
      }
      for (const task of due.occurrences || []) {
        if (tasks.has(task.todo_id))
          throw new Error("读取期间重复任务已生成，请刷新工作台。");
        tasks.set(task.todo_id, { task, due: true, virtual: true });
      }
      const rows = [];
      for (const { task, due: deadline, virtual } of [...tasks.values()].slice(0, 8)) {
        const row = node("li", undefined, "task-row"), content = node("div"), link = node("a", task.title);
        link.href = virtual ? "/calendar?day=" + day + "#todos-panel" : referenceHref("todo", task.id);
        link.dataset.objectId = virtual ? task.todo_id : task.id;
        const parts = [];
        if (task.deadline?.type === "instant") parts.push(localTime(task.deadline.at, day) + " 截止");
        else if (deadline) parts.push("今日截止");
        else if (task.deadline?.type === "date") parts.push(task.deadline.date + " 截止");
        if (virtual || task.source) parts.push("重复任务");
        content.append(link);
        if (parts.length) content.append(node("p", parts.join(" · ")));
        const slots = [task.plan, ...(task.extra_plans || [])].filter(Boolean);
        if (slots.length) {
          const labels = slots.map(({ date, start_at, end_at }) => date
            ? (date === day ? "全天" : date + " 全天")
            : localTime(start_at, day) + "–" + localTime(end_at, day));
          content.append(node("p", "执行时段 " + labels.join("、")));
        }
        const marker = node("span", undefined, "task-marker");
        marker.setAttribute("aria-hidden", "true");
        row.append(marker, content);
        rows.push(row);
      }
      if (!rows.length) rows.push(node("li", "今天没有待处理的计划或截止任务。", "empty"));
      replaceRows("today-tasks", rows);
      $("today-count").textContent = String(tasks.size);
      $("today-label").textContent = due.reference.today;
      $("today-state").textContent = [own.offline ? "离线副本" : "", tasks.size > 8 ? "显示前 8 项" : ""]
        .filter(Boolean).join(" · ");
    } catch (error) {
      if (ticket !== serial || own !== io.session) return;
      replaceRows("today-tasks", []); $("today-count").textContent = "";
      $("today-state").textContent = own.offline ? "当前离线，尚无此日期的已缓存查询。请在日程查看本机副本。" : "今日任务暂未加载：" + error.message;
    }
  }
  return { load, clear };
}
