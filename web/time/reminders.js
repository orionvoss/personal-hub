import { $, node } from "/assets/shared/dom.js";

const SETTINGS_KEY = "personal-hub.time.reminders.v1";
const SEEN_KEY = "personal-hub.time.reminders.seen.v1";
const LOCK_NAME = "personal-hub.time.reminders.claim.v1";
const CATCH_UP_MS = 5 * 60000;

export function parseReminderOffsets(value) {
  const parts = value.split(/[,，]/).map((part) => part.trim());
  if (!parts.length || parts.length > 3 || parts.some((part) => !/^\d{1,5}$/.test(part)))
    throw new Error("请填写 1–3 个提前分钟，用逗号分隔；每项为 0–10080 的整数。");
  const offsets = [...new Set(parts.map(Number))].sort((a, b) => b - a);
  if (offsets.length !== parts.length || offsets.some((value) => value > 10080))
    throw new Error("提前分钟不能重复，且每项须在 0–10080 之间。");
  return offsets;
}

function readSettings() {
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY));
    if (saved?.version === 1 && typeof saved.enabled === "boolean" && Array.isArray(saved.offsets))
      return { enabled: saved.enabled, offsets: parseReminderOffsets(saved.offsets.join(",")) };
  } catch (_) { /* A corrupt or unavailable preference never enables notifications. */ }
  return { enabled: false, offsets: [5, 0] };
}

// Pure scheduling projection: no writes to task/event authority or durable snapshots.
export function dueReminders(items, offsets, after, now) {
  const lower = Math.max(after, now - CATCH_UP_MS);
  return items.flatMap((item) => offsets.map((lead) => ({
    ...item, lead, due: item.at - lead * 60000,
    key: JSON.stringify([item.identity, item.at, lead]),
  }))).filter((item) => item.due > lower && item.due <= now)
    .sort((a, b) => a.due - b.due || a.key.localeCompare(b.key));
}

export function createReminders({ io, time, openTodo, openEvent, openOccurrence, showError }) {
  let settings = readSettings(), source = null, revision = 0, lastCheck = Date.now(), scanning = false;
  let persistenceWarning = "", dataWarning = "", sourceSession = null;
  const dateCache = new Map(), memorySeen = new Map(), notifications = new Set();
  const displayed = [];

  function permission() {
    return "Notification" in window ? Notification.permission : "unsupported";
  }
  function render() {
    $("reminder-toggle").textContent = settings.enabled ? "停用本浏览器提醒" : "启用本浏览器提醒";
    $("reminder-toggle").setAttribute("aria-pressed", String(settings.enabled));
    const granted = permission();
    $("reminder-permission").disabled = granted === "granted" || granted === "unsupported";
    $("reminder-permission").textContent = granted === "granted" ? "系统通知已获准" : "允许系统通知";
    const delivery = granted === "granted" ? "页内提醒与系统通知" : "页内提醒；系统通知" +
      (granted === "denied" ? "被拒绝，可在浏览器站点设置中更改" : granted === "unsupported" ? "不受此浏览器支持" : "尚未授权");
    const running = !settings.enabled ? "已关闭" : !io.session ? "已启用，等待登录" : !source ? "已启用，等待日历加载" : "已启用";
    $("reminder-state").textContent = running + " · " + delivery +
      (source ? " · 范围 " + source.start + " 至 " + source.end + "（不含结束日），" + source.zone : "") +
      (dataWarning ? "。" + dataWarning : "") + (persistenceWarning ? "。" + persistenceWarning : "");
  }
  function saveSettings() {
    try {
      localStorage.setItem(SETTINGS_KEY, JSON.stringify({ version: 1, ...settings }));
      persistenceWarning = "";
    } catch (_) { persistenceWarning = "浏览器存储不可用，设置仅在本页有效"; }
    $("reminder-offsets").value = settings.offsets.join(", "); render();
  }
  function renderList() {
    const list = $("reminder-list"); list.replaceChildren();
    for (const item of displayed) {
      const row = node("li", undefined, "reminder-item"), button = node("button");
      const when = time.parts(new Date(item.at).toISOString(), item.zone);
      button.type = "button";
      button.append(node("strong", item.kind + " · " + item.title),
        node("small", when.date + " " + when.time.slice(0, 5) + " · " + item.zone +
          (item.lead ? " · 提前 " + item.lead + " 分钟" : " · 到点提醒")));
      button.onclick = () => {
        if (!io.session) return;
        Promise.resolve().then(() => item.occurrence ? openOccurrence(item.occurrence)
          : item.todoId ? openTodo(item.todoId) : openEvent(item.event)).catch(showError);
      };
      row.append(button); list.append(row);
    }
    $("reminder-empty").hidden = displayed.length > 0;
    $("reminder-clear").disabled = !displayed.length;
    $("reminder-count").textContent = displayed.length ? "本页最近 " + displayed.length + " 条提醒" : "";
  }
  async function atNine(date, zone, own) {
    const key = date + "|" + zone;
    if (!dateCache.has(key)) {
      const result = await io.api("/calendar/resolve-time", "POST", { local: date + "T09:00:00", time_zone: zone });
      if (own !== io.session) return null;
      // A rare historical zone transition at 09:00 must not silently pick an offset.
      dateCache.set(key, result.candidates.length === 1 ? Date.parse(result.candidates[0].instant) : null);
    }
    return dateCache.get(key);
  }
  async function project(now, own) {
    const items = [], zone = source.zone;
    const earliest = time.parts(new Date(now - CATCH_UP_MS).toISOString(), zone).date;
    const latest = time.parts(new Date(now + Math.max(...settings.offsets) * 60000).toISOString(), zone).date;
    const add = (identity, at, kind, title, target) => {
      if (Number.isFinite(at)) items.push({ identity, at, kind, title, zone, ...target });
    };
    const dateItem = async (date, identity, kind, title, target) => {
      if (date < earliest || date > latest) return;
      try {
        const at = await atNine(date, zone, own);
        if (at !== null) add(identity, at, kind, title, target);
        else dataWarning = "个别日期的当地 09:00 存在歧义，未为其推测提醒时间";
      } catch (error) {
        if (own !== io.session) return;
        if (error.code === "nonexistent_local_time") {
          dateCache.set(date + "|" + zone, null);
          dataWarning = "个别日期的当地 09:00 不存在，已跳过该提醒";
        } else throw error;
      }
    };
    for (const event of source.events) {
      const t = event.data.time, identity = ["event", event.id];
      if (t.type === "all_day") await dateItem(t.start_date, identity, "全天事件", event.data.title, { event });
      else if (t.type === "date") await dateItem(t.date, identity, "关键节点", event.data.title, { event });
      else if (t.type === "instant") add(identity, Date.parse(t.at), "关键节点", event.data.title, { event });
      else add(identity, Date.parse(t.start_at), "事件开始", event.data.title, { event });
    }
    for (const todo of source.plans) {
      if (todo.completed || todo.skipped) continue;
      const plan = todo.execution_plan ?? todo.plan;
      if (plan.date) await dateItem(plan.date, ["todo-plan", todo.id, plan.date], "全天任务", todo.title, { todoId: todo.id });
      else add(["todo-plan", todo.id, plan.start_at, plan.end_at], Date.parse(plan.start_at), "任务计划", todo.title, { todoId: todo.id });
    }
    for (const todo of source.deadlines) {
      if (todo.completed || todo.skipped) continue;
      const d = todo.deadline, identity = ["todo-deadline", todo.id];
      if (d.type === "date") await dateItem(d.date, identity, "任务截止（当日 09:00 提醒）", todo.title, { todoId: todo.id });
      else add(identity, Date.parse(d.at), "任务截止", todo.title, { todoId: todo.id });
    }
    for (const item of source.occurrences || [])
      await dateItem(item.nominal_date, ["todo-deadline", item.todo_id], "重复待办（当日 09:00 提醒）", item.title, { occurrence: item });
    return items;
  }
  async function claim(due, own, ownRevision, now) {
    const run = () => {
      if (!settings.enabled || own !== io.session || ownRevision !== revision) return [];
      let seen = [];
      try {
        const saved = JSON.parse(localStorage.getItem(SEEN_KEY));
        if (Array.isArray(saved)) seen = saved.filter((row) => Array.isArray(row) &&
          typeof row[0] === "string" && Number.isFinite(row[1]) && row[1] > now - 2 * 86400000);
      } catch (_) { /* The in-page map remains effective if storage is unavailable. */ }
      const stored = new Map(seen), fresh = [];
      for (const item of due) {
        const key = own.generation + "|" + item.key;
        if (stored.has(key) || memorySeen.has(key)) continue;
        fresh.push(item); stored.set(key, now); memorySeen.set(key, now);
      }
      const bounded = [...stored].slice(-5000);
      try { localStorage.setItem(SEEN_KEY, JSON.stringify(bounded)); }
      catch (_) { persistenceWarning = "浏览器存储不可用，只能在本页去重"; }
      for (const [key, at] of memorySeen) if (at <= now - 2 * 86400000) memorySeen.delete(key);
      while (memorySeen.size > 5000) memorySeen.delete(memorySeen.keys().next().value);
      return fresh;
    };
    return navigator.locks ? navigator.locks.request(LOCK_NAME, { ifAvailable: true }, (lock) => lock ? run() : null) : run();
  }
  function show(items) {
    if (!items.length) return;
    displayed.unshift(...items.slice().reverse()); displayed.splice(50);
    renderList();
    $("reminder-announcement").textContent = "收到 " + items.length + " 条日程提醒，可在提醒列表查看。";
    if (permission() !== "granted") return;
    try {
      const notification = new Notification("Personal Hub · 日程提醒", {
        body: items.length === 1 ? items[0].kind + "：" + items[0].title : items.length + " 项日程提醒，请回到日程页查看。",
        tag: "personal-hub-schedule", silent: false,
      });
      notifications.add(notification);
      notification.onclose = () => notifications.delete(notification);
      notification.onclick = () => {
        if (io.session) { window.focus(); $("reminders-panel").scrollIntoView({ behavior: "smooth" }); }
        notification.close();
      };
    } catch (_) { dataWarning = "系统通知未能显示，已保留页内提醒"; }
  }
  async function tick() {
    if (scanning || !settings.enabled || !io.session || !source || sourceSession !== io.session) return;
    const now = Date.now(), own = io.session, ownRevision = revision;
    scanning = true;
    try {
      const items = await project(now, own);
      if (own !== io.session || ownRevision !== revision || !settings.enabled) return;
      const fresh = await claim(dueReminders(items, settings.offsets, lastCheck, now), own, ownRevision, now);
      if (fresh === null) return; // Another tab holds only this reminder lock; retry next tick.
      if (own !== io.session || ownRevision !== revision || !settings.enabled) return;
      lastCheck = now;
      show(fresh);
      render();
    } catch (_) {
      if (own === io.session && ownRevision === revision) {
        dataWarning = "提醒数据暂不可用；恢复后仅补查最近 5 分钟"; render();
      }
    } finally { scanning = false; }
  }
  function update(next) {
    if (next && sourceSession !== io.session) lastCheck = Date.now();
    if (next?.zone !== source?.zone || next?.start !== source?.start || next?.end !== source?.end) dateCache.clear();
    source = next; if (next) sourceSession = io.session; revision++; dataWarning = "";
    render(); tick();
  }
  function reset() {
    source = null; sourceSession = null; revision++; lastCheck = Date.now(); dateCache.clear();
    displayed.length = 0; notifications.forEach((notification) => notification.close()); notifications.clear();
    dataWarning = ""; $("reminder-announcement").textContent = ""; renderList(); render();
  }
  function mount() {
    $("reminder-toggle").onclick = () => {
      settings.enabled = !settings.enabled; lastCheck = Date.now(); revision++; saveSettings(); tick();
    };
    $("reminder-settings").onsubmit = (event) => {
      event.preventDefault(); $("reminder-error").textContent = "";
      try {
        settings.offsets = parseReminderOffsets($("reminder-offsets").value);
        lastCheck = Date.now(); revision++; saveSettings(); tick();
      } catch (error) { $("reminder-error").textContent = error.message; }
    };
    $("reminder-permission").onclick = async () => {
      if (!("Notification" in window)) return;
      try { await Notification.requestPermission(); }
      catch (_) { dataWarning = "无法申请系统通知权限，页内提醒仍可使用"; }
      render();
    };
    $("reminder-clear").onclick = () => { displayed.length = 0; renderList(); $("reminder-announcement").textContent = "已清除本页显示的提醒，去重记录保留。"; };
    document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") tick(); });
    window.addEventListener("storage", (event) => {
      if (event.key !== SETTINGS_KEY) return;
      settings = readSettings(); lastCheck = Date.now(); revision++;
      $("reminder-offsets").value = settings.offsets.join(", "); render(); tick();
    });
    $("reminder-offsets").value = settings.offsets.join(", ");
    setInterval(tick, 15000); render(); renderList();
  }
  return { mount, update, reset, get enabled() { return settings.enabled; } };
}
