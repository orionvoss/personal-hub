import { $, node } from "/assets/shared/dom.js";
import { referenceHref } from "/assets/domains.js";
import { formatAmount, labels } from "/assets/finance/presentation.js";
import { readDisplayZone } from "/assets/shared/preferences.js";

const nextDay = (day) => new Date(Date.parse(day + "T12:00:00Z") + 86400000).toISOString().slice(0, 10);

export function createDashboard(io) {
  let serial = 0;
  function clear() {
    serial++;
    $("today-tasks").replaceChildren(); $("recent-records").replaceChildren();
    $("today-count").textContent = "";
    $("today-state").textContent = "登录后查看今日计划与截止。";
    $("recent-state").textContent = "登录后查看最近更新的记账流水。";
  }
  function recent(own) {
    if (own.syncIncomplete) {
      $("recent-records").replaceChildren();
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
    $("recent-records").replaceChildren();
    for (const item of records.slice(0, 5)) {
      const data = item.data, row = node("li", undefined, "record-row"), content = node("div");
      const link = node("a", data.category || labels[data.kind]); link.href = referenceHref("finance", item.id);
      content.append(link, node("p", data.date + " · " + labels[data.kind] + (data.note ? " · " + data.note : "")));
      const amounts = node("div", undefined, "record-amount");
      for (const leg of ["from", "to"]) if (data[leg]) amounts.append(node("span", (leg === "from" ? "− " : "+ ") + formatAmount(data[leg].amount) + " " + (endpoints.get(data[leg].endpoint) || "")));
      row.append(content, amounts); $("recent-records").append(row);
    }
    if (!records.length) $("recent-records").append(node("li", "还没有流水，记下第一笔收支。", "empty"));
    $("recent-state").textContent = (own.offline ? "离线副本 · " : "") + "最近更新的流水 · 最多 5 笔 · 原币种金额";
  }
  async function load() {
    const own = io.session, ticket = ++serial;
    if (!own) return;
    const zone = readDisplayZone();
    const dateFormat = new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit" });
    const clockFormat = new Intl.DateTimeFormat("zh-CN", { timeZone: zone, hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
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
        tasks.set(task.id, { ...earlier, task, planned: true });
      }
      for (const task of due.occurrences || []) {
        if (tasks.has(task.todo_id))
          throw new Error("读取期间重复任务已生成，请刷新工作台。");
        tasks.set(task.todo_id, { task, due: true, virtual: true });
      }
      $("today-tasks").replaceChildren();
      for (const { task, due: deadline, planned: plan, virtual } of [...tasks.values()].slice(0, 8)) {
        const row = node("li", undefined, "task-row"), content = node("div"), link = node("a", task.title);
        link.href = virtual ? "/calendar?day=" + day + "#todos-panel" : referenceHref("todo", task.id);
        const parts = [];
        if (deadline) parts.push(task.deadline?.type === "instant" ? clockFormat.format(new Date(task.deadline.at)) + " 截止" : "今日截止");
        if (plan) parts.push("今日计划" + (task.extra_plans?.length ? " · 多执行时段" : ""));
        if (virtual || task.source) parts.push("重复任务");
        content.append(link, node("p", parts.join(" · "))); row.append(node("span", undefined, "task-marker"), content); $("today-tasks").append(row);
      }
      if (!tasks.size) $("today-tasks").append(node("li", "今天没有待处理的计划或截止任务。", "empty"));
      $("today-count").textContent = String(tasks.size);
      $("today-label").textContent = due.reference.today + " · " + zone;
      $("today-state").textContent = (own.offline ? "离线副本 · 分类依据 " + due.reference.today + " · " : "") + "今日计划或到期的未完成任务" + (tasks.size > 8 ? " · 显示前 8 项" : "");
    } catch (error) {
      if (ticket !== serial || own !== io.session) return;
      $("today-tasks").replaceChildren(); $("today-count").textContent = "";
      $("today-state").textContent = own.offline ? "当前离线，尚无此日期的已缓存查询。请在日程查看本机副本。" : "今日任务暂未加载：" + error.message;
    }
  }
  return { load, clear };
}
