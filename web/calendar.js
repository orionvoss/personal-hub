"use strict";
(() => {
  const $ = id => document.getElementById(id);
  const weekdays = ["一","二","三","四","五","六","日"];
  let session = null, pending = null, busy = false, preparing = false, serial = 0, loadSerial = 0, editSerial = 0;
  let zone = "Asia/Hong_Kong", view = "month", events = [], calendarTodos = [], calendarPlans = [], todos = [], loaded = false, loading = false, reference = null;
  let todoEdit = null, todoOriginal = null, todoChoice = null, todoDeleteArmed = false;
  let planOriginal = null, planInputZone = null, deadlineInputZone = null;
  const planChoices = new Map();
  let editing = null, originalLocal = null, deleteArmed = false;
  const choices = new Map();
  let calendarFilter = {categories:"events,todo_plans,todo_deadlines",q:""};
  let seriesSelection = null, seriesQuery = "", seriesNext = "", seriesMore = false, seriesIndex = 0, seriesCursors = [""], seriesSerial = 0;
  class ApiFailure extends Error {
    constructor(code, status = 0) { super(code); this.code = code; this.status = status; }
  }
  const messages = {
    todo_query_limit:"待办结果超过 10000 项，未返回部分清单。请按完成状态或截止分类缩小结果。",
    calendar_query_limit:"日历事件、待办计划与待办截止合计超过 10000 项，未返回部分结果。请缩小日期范围。",
    time_zone_required:"计划和截止分类需要明确的 IANA 显示时区。",
    series_deleted:"整个系列已删除，请刷新日历；旧请求不能恢复它。",
    series_not_found:"系列不存在或已删除，请刷新日历。",
    instance_not_found:"这个发生位置不存在或已取消，请刷新日历。",
    instance_cancelled:"这一次已取消，不能直接修改；可从重复系列管理恢复原安排。",
    exception_not_found:"该位置没有例外可恢复；另一终端可能已经恢复。请载入最新系列与例外。",
    invalid_keyword:"关键词最多 256 UTF-8 字节，不能包含 NUL。",
    invalid_categories:"日历类别无效或重复。",
    invalid_series_cursor:"系列列表游标无效，请重新查找。",
    invalid_series_page_limit:"系列列表每页须为 1–100 项。",
    series_schedule_locked:"已有单次例外，整组只能改标题、描述和地点；规则与时间不能变更。所有单次状态仍保留。",
    invalid_recurrence_interval:"重复间隔必须为 1–1000 的整数。",
    invalid_recurrence_weekdays:"每周至少选择一个发生日；其他频率不接受星期组合。",
    recurrence_start_weekday_required:"每周发生日必须包含起始日期的星期。",
    invalid_recurrence_count:"总次数必须为 1–1000000 的整数，包含起始实例。",
    invalid_recurrence_until:"结束日期不能早于系列起始本地日期。",
    invalid_recurrence_duration:"重复事件持续时间须大于 0 且不超过 366 天。",
    recurrence_query_limit:"查询超过 1000 个活系列、10000 个结果或 50000 个展开位置的上限。未返回不完整结果；请缩小范围或减少活系列。",
    recurrence_exception_limit:"系列单次状态已达 256 条或总数据 256 KiB 上限，未保存。",
    recurrence_out_of_range:"重复实例超出公历 0001–9999 年的可表示范围，请调整查询或系列。",
    unauthorized:"设备凭据已失效或被撤销。请由所有者在本机重新授权，再选择新的凭据文件。",
    sync_generation_mismatch:"服务历史已变化。已退出连接；请使用恢复后新授权的设备，明确重建基线。旧请求不会重发。",
    sync_protocol_upgrade_required:"页面与服务同步协议不兼容。请重新加载最新页面后连接。",
    baseline_required:"需要先重建恢复基线，再保存修改。",
    version_conflict:"版本冲突：另一终端已修改。当前输入尚未保存；请载入最新版本后重新编辑。",
    event_deleted:"事件已被删除，当前输入不能恢复该 ID。需要新建其他事件。",
    todo_deleted:"待办已被删除，请刷新清单。",
    event_not_found:"事件不存在或已删除，请刷新日历。",
    idempotency_key_reused:"请求标识已被用于不同内容，请重新打开表单。",
    invalid_event_title:"标题不能为空或纯空白，且最多 1024 UTF-8 字节。",
    invalid_event_text:"描述最多 8192、地点最多 1024 UTF-8 字节，不能包含 NUL。",
    invalid_plan_interval:"计划结束必须按实际 UTC 时间晚于开始。",
    invalid_event_interval:"结束必须晚于开始。全天结束日期不能早于开始日期。",
    invalid_date:"日期无效，请检查年月日。",
    invalid_instant:"时间必须是带明确偏移的有效时间点。",
    invalid_local_time:"本地时间无效，请重新填写。",
    nonexistent_local_time:"该本地时间处于夏令时缺口，并不存在。请另选时间。",
    unknown_time_zone:"未知 IANA 时区，请检查时区名称。",
    invalid_date_range:"查询范围必须为 1–366 天，并使用有效日期。",
    ambiguous_range_boundary:"此时区的查询边界午夜不存在或有歧义。请切换显示时区或调整查询范围。",
    invalid_todo_mutation:"待办标题不能为空、纯空白或超过 1024 UTF-8 字节。",
    internal_error:"服务保存失败。请用原请求重试，以确认结果。",
    invalid_json:"输入字段或类型无效，或者请求超过 32 KiB。",
    invalid_query:"日期范围或查询参数无效。",
    network:"连接失败，保存结果可能尚未确认。请检查服务并重试。",
    unsafe_number:"服务器版本或序号超出浏览器的精确整数范围，请使用支持完整整数的终端。",
    cancelled:"连接已结束。"
  };
  function message(e) { return messages[e.code] || e.message || "操作失败，请重试。"; }
  function notice(text, error = false) { $("status").textContent = text; $("status").classList.toggle("error", error); }
  function showError(e) {
    if (e.code === "cancelled") return;
    notice(message(e), true);
    if ($("event-dialog").open) $("form-error").textContent = message(e);
    if ($("todo-dialog").open) $("todo-error").textContent = message(e);
    if ($("series-dialog").open) $("series-error").textContent = message(e);
  }
  function on(id, type, action) {
    $(id).addEventListener(type, e => {
      try { Promise.resolve(action(e)).catch(showError); } catch (error) { showError(error); }
    });
  }
  function node(tag, text, className) {
    const n = document.createElement(tag);
    if (text !== undefined) n.textContent = text;
    if (className) n.className = className;
    return n;
  }
  function safeInteger(value) { if (!Number.isSafeInteger(value) || value < 0) throw new ApiFailure("unsafe_number"); }
  function lock() {
    document.querySelectorAll("[data-write]").forEach(n => { n.disabled = !session || session.baseline || busy || preparing || loading || !!pending; });
    $("event-form").querySelectorAll("input,select,textarea").forEach(n => { n.disabled = !!pending || busy || preparing; });
    const scheduleLocked = editing?.scope === "series" && editing.exceptions?.length > 0;
    for (const id of ["event-kind","event-zone","event-start","event-end","event-start-date","event-last-date","repeat-interval","repeat-ending","repeat-count","repeat-until"])
      $(id).disabled = !!pending || busy || preparing || scheduleLocked;
    document.querySelectorAll('[name="repeat-weekday"]').forEach(n => {n.disabled = !!pending || busy || preparing || scheduleLocked;});
    $("event-repeat").disabled = !!pending || busy || preparing || !!editing && (editing.scope !== "series" || scheduleLocked);
    $("edit-scope").disabled = !!pending || busy || preparing;
    $("retry-panel").hidden = !pending;
    $("retry").disabled = busy || !session;
    $("retry-event").hidden = !pending;
    $("retry-event").disabled = busy || !session;
    $("baseline").hidden = !session || !session.baseline;
    $("baseline").disabled = busy || preparing || loading || !!pending;
    for (const id of ["manage-series","apply-filter","clear-keyword","calendar-keyword","category-events","category-plans","category-deadlines","find-series","clear-series","series-keyword","reload-series"])
      $(id).disabled = !session || loading || busy || preparing || !!pending;
    document.querySelectorAll("[data-series-entry]").forEach(n=>{n.disabled = !session || loading || busy || preparing || !!pending;});
    $("series-previous").disabled = !session || loading || busy || preparing || !!pending || seriesIndex === 0;
    $("series-next").disabled = !session || loading || busy || preparing || !!pending || !seriesMore;
    $("retry-series").hidden = !pending;
    $("retry-series").disabled = busy || !session;
    $("todo-form").querySelectorAll("input,select").forEach(n => { n.disabled = !!pending || busy || preparing || loading; });
    $("todo-completed").disabled = !todoEdit || !!pending || busy || preparing || loading;
    $("retry-todo").hidden = !pending;
    $("retry-todo").disabled = busy || !session;
    for (const id of ["previous","next","today","selected-date","month-view","week-view","apply-zone","todo-status","todo-due","todo-plan-filter","refresh"]) $(id).disabled = loading || busy || preparing;
  }
  function disconnect(text = "已退出连接。内存凭据、当前数据和未确认请求已清除。") {
    serial++; loadSerial++; editSerial++; seriesSerial++; preparing = false;
    seriesSelection = null; $("series-list").replaceChildren(); $("series-exceptions").replaceChildren(); $("series-detail").hidden = true; $("series-dialog").close();
    if (session) session.controller.abort();
    session = null; pending = null; events = []; calendarTodos = []; calendarPlans = []; todos = []; reference = null; loaded = false; loading = false; busy = false;
    todoEdit = null; todoOriginal = null; todoChoice = null;
    planOriginal = null; planInputZone = null; deadlineInputZone = null; planChoices.clear();
    editing = null; originalLocal = null; choices.clear();
    $("credential-file").value = ""; $("logout").hidden = true;
    $("connection-label").textContent = "连接你的设备";
    $("connection-help").textContent = "选择本机 device add 生成的凭据文件。仅在此页面内存使用，关闭或退出即清除。";
    $("event-dialog").close(); $("event-form").reset(); $("todo-dialog").close(); $("todo-form").reset();
    render(); lock(); notice(text);
  }
  async function api(path, method = "GET", body, own = session, discovery = false) {
    if (!own || session !== own) throw new ApiFailure("cancelled");
    const headers = {Authorization:own.authorization};
    if (!discovery) {
      headers["X-Personal-Hub-Generation"] = own.generation;
      headers["X-Personal-Hub-Sync-Protocol"] = "8";
    }
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let response;
    try {
      response = await fetch(path, {method, headers, body:body === undefined ? undefined : JSON.stringify(body),
        cache:"no-store", credentials:"omit", redirect:"error", mode:"same-origin", signal:own.controller.signal});
    } catch (_) { if (session !== own) throw new ApiFailure("cancelled"); throw new ApiFailure("network"); }
    if (session !== own) throw new ApiFailure("cancelled");
    let data;
    try { data = await response.json(); } catch (_) { throw new ApiFailure("network"); }
    if (!response.ok) {
      const failure = new ApiFailure(data.error, response.status);
      if (["unauthorized","sync_generation_mismatch","sync_protocol_upgrade_required"].includes(data.error)) disconnect(message(failure));
      if (data.error === "baseline_required" && session) { session.baseline = true; lock(); }
      throw failure;
    }
    return data;
  }
  async function connect() {
    const file = $("credential-file").files[0];
    if (!file) return;
    disconnect("正在验证设备…");
    const token = serial;
    if (file.size > 1024) throw new Error("凭据文件格式无效。");
    const text = await file.text();
    if (token !== serial) return;
    const match = /^Authorization: (Bearer phub1\.[A-Za-z0-9_-]{1,64}\.[0-9a-f]{64})\r?\n?$/.exec(text);
    if (!match) throw new Error("凭据文件格式无效。请直接选择 device add 生成的文件。");
    const own = {authorization:match[1],generation:null,baseline:true,controller:new AbortController(),state:new Map()};
    session = own;
    try {
      const me = await api("/devices/me","GET",undefined,own,true);
      if (me.sync_protocol !== 8) throw new ApiFailure("sync_protocol_upgrade_required");
      safeInteger(me.acknowledged_cursor);
      own.generation = me.sync_generation; own.baseline = me.baseline_required;
      $("credential-file").value = ""; $("logout").hidden = false;
      $("connection-label").textContent = "设备 " + me.device_id + " 已连接";
      $("connection-help").textContent = "凭据仅保存在本页内存。刷新页面需重新选择文件；退出会清除凭据。";
      lock();
      await refresh();
      if (own.baseline) notice("这是恢复后的新授权设备。请点“重建恢复基线”，完成后即可保存。");
    } catch (e) {
      if (session === own) disconnect(message(e));
      throw e;
    }
  }
  function calendarDate(value) {
    const d = new Date(value + "T12:00:00Z");
    if (!Number.isFinite(d.valueOf())) throw new Error("请选择有效日期。");
    return d;
  }
  function iso(d) { return d.toISOString().slice(0,10); }
  function addDays(value, days) { const d = calendarDate(value); d.setUTCDate(d.getUTCDate() + days); return iso(d); }
  // Reuse ICU formatting and per-render projections. No authority or query cache.
  let formatter = null, formatterZone = null;
  const partCache = new Map();
  function parts(instant, tz = zone) {
    const key = tz+"|"+instant;
    if (partCache.has(key)) return partCache.get(key);
    if (formatterZone !== tz) {
      formatter = new Intl.DateTimeFormat("en-CA", {timeZone:tz,year:"numeric",month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",second:"2-digit",hourCycle:"h23",timeZoneName:"shortOffset"});
      formatterZone = tz;
    }
    const p = Object.fromEntries(formatter.formatToParts(new Date(instant)).map(p => [p.type,p.value]));
    const result = {date:p.year.padStart(4,"0")+"-"+p.month+"-"+p.day,time:p.hour+":"+p.minute+":"+p.second,offset:p.timeZoneName};
    partCache.set(key,result);
    return result;
  }
  function todayDate() { return reference?.today || parts(new Date().toISOString()).date; }
  let selected = todayDate();
  $("selected-date").value = selected;
  function range() {
    const d = calendarDate(selected), weekday = (d.getUTCDay()+6)%7;
    if (view === "week") { const start = addDays(selected,-weekday); return [start,addDays(start,7)]; }
    const first = selected.slice(0,8)+"01";
    const start = addDays(first,-((calendarDate(first).getUTCDay()+6)%7));
    const next = calendarDate(first); next.setUTCMonth(next.getUTCMonth()+1);
    const weeks = Math.ceil((calendarDate(iso(next))-calendarDate(start))/86400000/7);
    return [start,addDays(start,weeks*7)];
  }
  async function refresh() {
    const ticket = ++loadSerial;
    if (!session) { render(); return false; }
    loading = true; lock(); notice("正在加载日历和待办…");
    const [start,end] = range();
    try {
      const [calendar,list] = await Promise.all([
        api("/events?"+new URLSearchParams({start_date:start,end_date:end,time_zone:zone,...calendarFilter})),
        api("/todos?"+new URLSearchParams({status:$("todo-status").value,due:$("todo-due").value,plan:$("todo-plan-filter").value,time_zone:zone}))
      ]);
      if (ticket !== loadSerial) return false;
      calendar.events.forEach(e => safeInteger(e.version)); list.todos.forEach(validateTodo); calendar.todos.forEach(validateTodo); calendar.todo_plans.forEach(validateTodo);
      events = calendar.events; calendarTodos = calendar.todos; calendarPlans = calendar.todo_plans; todos = list.todos; reference = list.reference; loaded = true; render(); lock();
      notice(session.baseline ? "查看已就绪；保存前请明确重建恢复基线。" : "已更新 · "+events.length+" 个可见事件 · "+calendarTodos.length+" 项待办截止 · "+calendarPlans.length+" 项待办计划 · "+todos.length+" 项筛选待办");
      return true;
    } catch (e) {
      if (ticket === loadSerial) { events = []; calendarTodos = []; calendarPlans = []; todos = []; loaded = false; render(); showError(e); }
      return false;
    } finally { if (ticket === loadSerial) {loading = false; lock();} }
  }
  function coversDay(t, day) {
      if (t.type === "all_day") return t.start_date <= day && t.end_date > day;
      const start = parts(t.start_at), end = parts(t.end_at);
      const zero = end.time === "00:00:00" && !/[1-9]/.test(t.end_at.split(".")[1]?.slice(0,-1) || "");
      return start.date <= day && end.date >= day && !(end.date === day && zero);
  }
  function dayPlans(day) { return calendarPlans.filter(t => coversDay(t.plan,day)); }
  function dayEvents(day) {
    return events.filter(e => coversDay(e.data.time, day));
  }
  function timeLabel(e, full = false) {
    const t = e.data.time;
    if (t.type === "all_day") return t.end_date === addDays(t.start_date,1) ? "全天" : "全天 · "+t.start_date+" 至 "+addDays(t.end_date,-1);
    const a = parts(t.start_at), b = parts(t.end_at);
    if (a.offset !== b.offset) return a.date+" "+a.time.slice(0,5)+" "+a.offset+" → "+b.date+" "+b.time.slice(0,5)+" "+b.offset;
    if (a.date !== b.date || full) return a.date+" "+a.time.slice(0,5)+" → "+b.date+" "+b.time.slice(0,5);
    return a.time.slice(0,5)+"–"+b.time.slice(0,5);
  }
  function eventButton(event, agenda = false) {
    const t = event.data.time;
    const button = node("button",undefined,agenda ? "agenda-card" : "event-chip");
    button.type = "button";
    if (t.type === "all_day") button.classList.add("all-day");
    if (t.type === "timed" && parts(t.start_at).date !== parts(t.end_at).date) button.classList.add("cross-day");
    if (agenda) {
      button.append(node("p",timeLabel(event,true),"event-time"),node("strong",(event.series_id ? "↻ " : "")+event.data.title));
      if (event.data.location) button.append(node("small",event.data.location));
      if (event.data.description) button.append(node("small",event.data.description));
      if (event.series_id) button.append(node("small",ruleSummary(event.rule)+(event.exception ? " · 已改单次" : "")));
    } else button.textContent = (event.series_id ? "↻ " : "")+timeLabel(event)+" · "+event.data.title;
    button.addEventListener("click",() => { openEvent(event).catch(showError); });
    return button;
  }
  function dateButton(day) {
    const button = node("button",String(Number(day.slice(-2))),"date-button");
    button.type = "button"; button.setAttribute("aria-label",day+" 选择日期");
    button.setAttribute("aria-pressed",String(day === selected));
    if (day === todayDate()) button.classList.add("today");
    button.addEventListener("click",() => { selectDay(day).catch(showError); });
    return button;
  }
  function render() {
    partCache.clear();
    calendarFilterLabel();
    const [start,end] = range();
    $("selected-date").value = selected;
    $("period-title").textContent = view === "month" ? Number(selected.slice(0,4))+" 年 "+Number(selected.slice(5,7))+" 月" : start+" — "+addDays(end,-1);
    $("month-view").setAttribute("aria-pressed",String(view === "month"));
    $("week-view").setAttribute("aria-pressed",String(view === "week"));
    const grid = $("calendar-grid"); grid.replaceChildren(); grid.className = view+"-grid";
    if (view === "month") weekdays.forEach(day => grid.append(node("div","周"+day,"weekday")));
    for (let day = start, i = 0; day < end; day = addDays(day,1), i++) {
      const cell = node("div",undefined,view === "month" ? "day" : "week-day");
      if (day === selected) cell.classList.add("selected");
      if (day.slice(0,7) !== selected.slice(0,7)) cell.classList.add("outside");
      if (view === "week") cell.append(node("div","周"+weekdays[i],"week-label"));
      cell.append(dateButton(day));
      const items = dayEvents(day);
      if (view === "month") items.forEach(e => cell.append(eventButton(e)));
      else for (const [type,label] of [["all_day","全天"],["timed","定时 · 可重叠"]]) {
        cell.append(node("p",label,"week-section-label"));
        const list = items.filter(e => e.data.time.type === type);
        list.forEach(e => cell.append(eventButton(e)));
        if (list.length === 0) cell.append(node("p","—","empty"));
      }
      const plans = dayPlans(day);
      if (view === "week") cell.append(node("p","待办计划 · 执行区间","week-section-label"));
      plans.forEach(t => cell.append(planButton(t)));
      const dueItems = calendarTodos.filter(t => todoDay(t) === day);
      if (view === "week") cell.append(node("p","到期待办 · 截止点","week-section-label"));
      dueItems.forEach(t => cell.append(todoButton(t)));
      grid.append(cell);
    }
    $("agenda-title").textContent = Number(selected.slice(5,7))+" 月 "+Number(selected.slice(8))+" 日";
    const agenda = $("agenda-list"); agenda.replaceChildren();
    const dayList = dayEvents(selected);
    const selectedPlans = dayPlans(selected);
    const dayTodos = calendarTodos.filter(t => todoDay(t) === selected);
    $("agenda-count").textContent = loaded ? dayList.length+" 个事件 · "+dayTodos.length+" 项待办截止 · "+selectedPlans.length+" 项待办计划 · "+zone : "连接后加载";
    dayList.forEach(e => agenda.append(eventButton(e,true)));
    if (selectedPlans.length) {
      agenda.append(node("p","待办计划 · 执行区间","week-section-label"));
      selectedPlans.forEach(t => agenda.append(planButton(t,true)));
    }
    if (dayTodos.length) { agenda.append(node("p","到期待办 · 截止点","week-section-label")); dayTodos.forEach(t => agenda.append(todoButton(t,true))); }
    if (dayList.length + dayTodos.length + selectedPlans.length === 0) agenda.append(node("p",loaded ? "这一天还没有安排，留点空白也很好。" : "连接设备后查看日程。","empty"));
    renderTodos();
  }
  function validateTodo(todo) {
    safeInteger(todo.version);
    if (todo.plan && (typeof todo.plan.start_at !== "string" || typeof todo.plan.end_at !== "string" || typeof todo.plan.time_zone !== "string")) throw new ApiFailure("sync_protocol_upgrade_required");
    if (todo.deadline && !["date","instant"].includes(todo.deadline.type)) throw new ApiFailure("sync_protocol_upgrade_required");
  }
  function todoDay(todo) {
    const d = todo.deadline;
    return !d ? null : d.type === "date" ? d.date : parts(d.at).date;
  }
  function deadlineLabel(todo) {
    const d = todo.deadline;
    if (!d) return "无截止信息";
    return d.type === "date" ? "截止 "+d.date+"（包含当天）" : "截止 "+parts(d.at).date+" "+parts(d.at).time+" · "+zone;
  }
  function planLabel(todo) {
    return todo.plan ? "计划 "+timeLabel({data:{time:todo.plan}},true)+" · "+zone : "未安排";
  }
  function planButton(todo, agenda = false) {
    const button = node("button",undefined,(agenda ? "agenda-card" : "event-chip")+" todo-plan-chip"+(todo.completed ? " completed" : ""));
    button.type = "button";
    const state = todo.completed ? "☑ 已完成" : "☐ 未完成";
    if (agenda) button.append(node("p","待办"+planLabel(todo),"event-time"),node("strong",state+" · "+todo.title));
    else button.textContent = "待办计划 · "+state+" · "+timeLabel({data:{time:todo.plan}})+" · "+todo.title;
    button.addEventListener("click",() => openTodo(todo.id).catch(showError));
    return button;
  }
  function todoButton(todo, agenda = false) {
    const button = node("button",undefined,(agenda ? "agenda-card" : "event-chip")+" todo-chip"+(todo.completed ? " completed" : ""));
    button.type = "button";
    const state = todo.completed ? "☑ 已完成" : "☐ 待办";
    if (agenda) button.append(node("p","待办"+deadlineLabel(todo),"event-time"),node("strong",state+" · "+todo.title));
    else button.textContent = "待办截止 · "+state+" · "+(todo.deadline.type === "instant" ? parts(todo.deadline.at).time.slice(0,5)+" 截止 · " : "")+todo.title;
    button.addEventListener("click",() => openTodo(todo.id).catch(showError));
    return button;
  }
  function renderTodos() {
    const list = $("todo-list"); list.replaceChildren();
    if (reference && loaded) $("todo-reference").textContent = "分类依据："+reference.today+" · "+reference.time_zone+" · 服务器 "+reference.as_of+"。每分钟、返回页面或刷新更新；编辑期间保留当前依据。";
    else $("todo-reference").textContent = "连接后取得服务器分类依据。";
    todos.forEach(todo => {
      const row = node("div",undefined,"todo-row"+(todo.completed?" completed":""));
      const button = node("button",undefined,"todo-open"); button.type = "button";
      button.append(node("strong",(todo.completed ? "☑ 已完成 · " : "☐ 待办 · ")+todo.title),node("small",planLabel(todo)+" · "+deadlineLabel(todo)+" · 打开编辑"));
      button.addEventListener("click",() => openTodo(todo.id).catch(showError));
      row.append(button); list.append(row);
    });
    if (!todos.length) list.append(node("p",loaded?"此筛选下没有待办。":"连接设备后查看待办。","empty"));
  }
  function todoKindChanged() {
    const kind = $("todo-kind").value;
    $("todo-date-fields").hidden = kind !== "date"; $("todo-instant-fields").hidden = kind !== "instant";
    $("todo-date").required = kind === "date";
    $("todo-local").required = $("todo-zone").required = kind === "instant";
  }
  function planKindChanged() {
    const timed = $("todo-plan-kind").value === "timed";
    $("todo-plan-fields").hidden = !timed;
    for (const id of ["todo-plan-start","todo-plan-end","todo-plan-zone"]) $(id).required = timed;
  }
  function clearPlanChoice(which) {
    planChoices.delete(which);
    $("plan-"+which+"-choice").replaceChildren();
    $("plan-"+which+"-choice").hidden = true;
  }
  function planZoneChanged() {
    const tz = $("todo-plan-zone").value;
    if (tz === planInputZone) return;
    try {new Intl.DateTimeFormat("en",{timeZone:tz}).format();}
    catch (_) {throw new ApiFailure("unknown_time_zone");}
    for (const which of ["start","end"]) {
      const original = planOriginal?.[which];
      // Editing metadata preserves determined, untouched endpoints, including nanos.
      if (original && $("todo-plan-"+which).value === original.local) {
        $("todo-plan-"+which).value = localInput(original.at,tz);
        original.local = $("todo-plan-"+which).value; original.zone = tz;
      }
      clearPlanChoice(which);
    }
    planInputZone = tz;
  }
  async function planEndpoint(which) {
    const local = $("todo-plan-"+which).value, tz = $("todo-plan-zone").value;
    const original = planOriginal?.[which], select = $("plan-"+which+"-choice");
    if (original && local === original.local) return original.at;
    const key = local+"|"+tz;
    if (planChoices.get(which) === key && select.value) return select.value;
    const result = await api("/calendar/resolve-time","POST",{local,time_zone:tz});
    if (result.candidates.length === 1) {select.hidden = true; return result.candidates[0].instant;}
    if (planChoices.get(which) !== key) {
      select.replaceChildren(new Option("请选择明确偏移…",""));
      result.candidates.forEach((c,i) => select.append(new Option((i ? "较晚一次 · " : "较早一次 · ")+c.offset_time,c.instant)));
      planChoices.set(which,key); select.hidden = false;
    }
    throw new Error("计划"+(which === "start" ? "开始" : "结束")+"时间存在夏令时歧义，请分别明确选择偏移，再保存。");
  }
  async function todoPlan() {
    if ($("todo-plan-kind").value === "none") return null;
    planZoneChanged();
    const start_at = await planEndpoint("start"), end_at = await planEndpoint("end");
    return {start_at,end_at,time_zone:$("todo-plan-zone").value};
  }
  function openTodoForm(todo = null) {
    editSerial++; todoEdit = todo; todoOriginal = null; todoChoice = null; todoDeleteArmed = false;
    $("todo-form").reset(); $("todo-error").textContent = ""; $("reload-todo").hidden = true; $("todo-choice").hidden = true;
    $("todo-dialog-title").textContent = todo ? "待办详情与编辑" : "新建待办";
    $("todo-version").textContent = todo ? "待办 "+todo.id+" · 服务器版本 "+todo.version : "标题、计划与截止原子创建";
    $("todo-title").value = todo?.title || ""; $("todo-completed").checked = todo?.completed || false;
    $("delete-todo").hidden = !todo; $("delete-todo").textContent = "删除待办";
    const d = todo?.deadline;
    $("todo-kind").value = d?.type || "none";
    $("todo-date").value = d?.type === "date" ? d.date : selected;
    $("todo-zone").value = d?.type === "instant" ? d.time_zone : zone;
    deadlineInputZone = $("todo-zone").value;
    $("todo-local").value = d?.type === "instant" ? localInput(d.at,d.time_zone) : selected+"T17:00:00";
    if (d?.type === "instant") todoOriginal = {local:$("todo-local").value,zone:d.time_zone,deadline:structuredClone(d)};
    const p = todo?.plan;
    planOriginal = null; planChoices.clear();
    $("todo-plan-kind").value = p ? "timed" : "none";
    $("todo-plan-zone").value = p?.time_zone || zone;
    planInputZone = $("todo-plan-zone").value;
    for (const which of ["start","end"]) {
      $("todo-plan-"+which).value = p ? localInput(p[which+"_at"],p.time_zone) : selected+(which === "start" ? "T09:00:00" : "T10:00:00");
      clearPlanChoice(which);
    }
    if (p) planOriginal = Object.fromEntries(["start","end"].map(which => [which,{local:$("todo-plan-"+which).value,zone:p.time_zone,at:p[which+"_at"]}]));
    todoKindChanged(); planKindChanged(); lock();
    if (!$("todo-dialog").open) $("todo-dialog").showModal();
    $("todo-title").focus();
  }
  async function openTodo(id) {
    if (pending || busy || preparing || loading) throw new Error("请先完成或重试当前操作。");
    const own = session, ticket = ++editSerial;
    preparing = true; lock();
    try {
      const result = await api("/todos/"+id);
      if (own !== session || ticket !== editSerial) return;
      validateTodo(result.todo); openTodoForm(result.todo);
    } finally { if (own === session) {preparing = false; lock();} }
  }
  async function todoDeadline() {
    const kind = $("todo-kind").value;
    if (kind === "none") return null;
    if (kind === "date") return {type:"date",date:$("todo-date").value};
    deadlineZoneChanged();
    const local = $("todo-local").value, tz = $("todo-zone").value, select = $("todo-choice");
    if (todoOriginal && local === todoOriginal.local && tz === todoOriginal.zone) return structuredClone(todoOriginal.deadline);
    const key = local+"|"+tz;
    if (todoChoice === key && select.value) return {type:"instant",at:select.value,time_zone:tz};
    const result = await api("/calendar/resolve-time","POST",{local,time_zone:tz});
    if (result.candidates.length === 1) {select.hidden = true; return {type:"instant",at:result.candidates[0].instant,time_zone:tz};}
    if (todoChoice !== key) {
      select.replaceChildren(new Option("请选择明确偏移…",""));
      result.candidates.forEach((c,i) => select.append(new Option((i ? "较晚一次 · " : "较早一次 · ")+c.offset_time,c.instant)));
      todoChoice = key; select.hidden = false;
    }
    throw new Error("截止时间存在夏令时歧义，请明确选择偏移，再保存。");
  }
  async function saveTodo(e) {
    e.preventDefault();
    if (!session || session.baseline || pending || busy || preparing || loading) return;
    const own = session, ticket = editSerial;
    preparing = true; lock(); $("todo-error").textContent = "";
    try {
      const deadline = await todoDeadline(), plan = await todoPlan();
      const body = {request_id:uid(),base_version:todoEdit?.version || 0,title:$("todo-title").value,deadline,plan};
      if (todoEdit) body.completed = $("todo-completed").checked;
      else body.id = "t-"+uid();
      if (own !== session || ticket !== editSerial || !$("todo-dialog").open) throw new ApiFailure("cancelled");
      preparing = false;
      await commit(todoEdit ? "/todos/"+todoEdit.id+"/details" : "/todos",todoEdit ? "PUT" : "POST",body,async () => {
        $("todo-dialog").close(); return refresh();
      });
    } catch (error) {showError(error);} finally {preparing = false; lock();}
  }
  const uid = () => crypto.randomUUID();
  async function commit(path,method,body,success) {
    if (!session || session.baseline || pending || busy || preparing || loading) return;
    pending = {path,method,body:structuredClone(body),own:session,generation:session.generation,success};
    lock(); await sendPending();
  }
  async function sendPending() {
    const item = pending; if (!item || busy || session !== item.own) return;
    if (item.generation !== session.generation) {disconnect(messages.sync_generation_mismatch); return;}
    busy = true; lock();
    try {
      const result = await api(item.path,item.method,item.body,item.own);
      if (result.sequence !== undefined) safeInteger(result.sequence);
      pending = null; busy = false; lock();
      const refreshed = await item.success(result); notice(typeof refreshed === "string" ? refreshed : refreshed === false ? "已保存，但重新加载失败。请点击刷新数据。" : "已保存。", refreshed === false);
    } catch (e) {
      if (session !== item.own) return;
      if (e.status >= 400 && e.status < 500) {
        pending = null;
        if ($("series-dialog").open && ["version_conflict","exception_not_found"].includes(e.code)) $("series-error").textContent = message(e)+" 请点击载入最新系列与例外。";
        if (e.code === "version_conflict" && editing && (item.path.startsWith("/events/") || item.path.startsWith("/event-series/"))) $("reload-event").hidden = false;
        if (e.code === "version_conflict" && todoEdit && item.path.startsWith("/todos/")) $("reload-todo").hidden = false;
      }
      busy = false; lock(); showError(e);
    }
  }
  function currentRule() {
    const ending = $("repeat-ending").value;
    return {frequency:$("event-repeat").value,interval:Number($("repeat-interval").value),
      weekdays:$("event-repeat").value === "weekly" ? [...document.querySelectorAll('[name="repeat-weekday"]:checked')].map(n=>Number(n.value)) : [],
      ending:ending === "count" ? {type:"count",count:Number($("repeat-count").value)} :
        ending === "until" ? {type:"until",date:$("repeat-until").value} : {type:"never"}};
  }
  function ruleSummary(rule) {
    if (!rule) return "单次事件";
    const unit = {daily:"天",weekly:"周",monthly:"月",yearly:"年"}[rule.frequency];
    let text = "每 "+rule.interval+" "+unit;
    if (rule.frequency === "weekly") text += " · "+rule.weekdays.map(d=>"周"+weekdays[d-1]).join("、");
    if (rule.ending.type === "count") text += " · 共 "+rule.ending.count+" 次（含起始）";
    else if (rule.ending.type === "until") text += " · 至 "+rule.ending.date+"（包含）";
    else text += " · 不结束";
    return text;
  }
  function recurrenceChanged() {
    const repeat = $("event-repeat").value !== "none", once = editing?.series_id && editing.scope !== "series";
    $("repeat-configuration").hidden = !repeat || once;
    $("repeat-weekdays").hidden = $("event-repeat").value !== "weekly";
    $("repeat-count-field").hidden = $("repeat-ending").value !== "count";
    $("repeat-until-field").hidden = $("repeat-ending").value !== "until";
    $("repeat-policy").hidden = !repeat;
    if (!editing) $("event-version").textContent = repeat ? "创建重复系列 · 允许与其他事件重叠" : "创建单次事件 · 允许与其他事件重叠";
    $("repeat-summary").textContent = repeat ? ruleSummary(once ? editing.rule : currentRule()) : "单次事件";
    for (const id of ["repeat-interval","repeat-count","repeat-until"]) {
      $(id).required = repeat && !once && (id === "repeat-interval" || (id === "repeat-count" && $("repeat-ending").value === "count") || (id === "repeat-until" && $("repeat-ending").value === "until"));
    }
  }
  async function changeScope() {
    if (!editing?.series_id || pending || preparing || busy || !$("event-dialog").open) return;
    const original = editing, own = session, ticket = ++editSerial, priorLabel = $("event-version").textContent;
    preparing = true; lock(); $("event-version").textContent = "正在载入所选操作范围…";
    try {
      if ($("edit-scope").value === "series") {
        const result = await api("/event-series/"+original.series_id);
        if (own !== session || ticket !== editSerial || !$("event-dialog").open) return;
        safeInteger(result.series.version);
        openForm({...original,version:result.series.version,data:result.series.data.event,rule:result.series.data.rule,exceptions:result.series.data.exceptions,scope:"series"});
      } else await openEvent(original);
    } catch (error) {
      if (session === own && $("event-dialog").open) {$("edit-scope").value = original.scope || "instance"; $("event-version").textContent = priorLabel;}
      throw error;
    } finally { if (session === own) {preparing = false; lock();} }
  }
  function writePath(event) {
    if (!event?.series_id) return event ? "/events/"+event.id : "/events";
    return "/event-series/"+event.series_id+(event.scope === "series" ? "" : "/instances/"+event.position);
  }
  function kindChanged() {
    const all = $("event-kind").value === "all_day";
    $("all-day-fields").hidden = !all; $("timed-fields").hidden = all; $("event-zone-field").hidden = all;
    for (const id of ["event-start","event-end","event-zone"]) $(id).required = !all;
    for (const id of ["event-start-date","event-last-date"]) $(id).required = all;
  }
  function localInput(instant,tz) { const p = parts(instant,tz); return p.date+"T"+p.time; }
  function openForm(event = null) {
    editSerial++; editing = event; deleteArmed = false; choices.clear(); originalLocal = null;
    $("event-form").reset(); $("form-error").textContent = ""; $("reload-event").hidden = true;
    $("start-choice").hidden = true; $("end-choice").hidden = true;
    $("scope-field").hidden = !event?.series_id || event.position === undefined;
    $("edit-scope").value = event?.scope || "instance";
    $("event-repeat").value = event?.rule?.frequency || "none";
    $("event-repeat").options[0].disabled = !!event?.series_id;
    $("repeat-interval").value = event?.rule?.interval || 1;
    $("repeat-ending").value = event?.rule?.ending.type || "never";
    $("repeat-count").value = event?.rule?.ending.count || 10;
    $("repeat-until").value = event?.rule?.ending.date || selected;
    document.querySelectorAll('[name="repeat-weekday"]').forEach(n=>{n.checked = event?.rule?.weekdays.includes(Number(n.value)) || false;});
    if (!event) { const weekday = (calendarDate(selected).getUTCDay()+6)%7+1; document.querySelector('[name="repeat-weekday"][value="'+weekday+'"]').checked = true; }
    $("schedule-lock").hidden = !(event?.scope === "series" && event.exceptions?.length > 0);
    $("event-dialog-title").textContent = event?.series_id ? (event.scope === "series" ? "编辑整个系列" : "仅编辑这一次") : event ? "事件详情与编辑" : "新建事件";
    $("event-version").textContent = event ? "服务器版本 "+event.version+" · 修改日期和时间即可移动日程" : "创建单次事件 · 允许与其他事件重叠";
    $("delete-event").hidden = !event;
    $("delete-event").textContent = event?.series_id ? (event.scope === "series" ? "删除整个系列" : "取消这一次") : "删除事件";
    $("save-event").textContent = event?.series_id ? (event.scope === "series" ? "保存整个系列" : "保存这一次") : "保存事件";
    if (event?.series_id) $("event-version").textContent = "系列 "+event.series_id+" · 版本 "+event.version+" · "+(event.scope === "series" ? "影响所有默认实例，保留单次例外" : "原发生位置 "+event.position+"（"+event.nominal_date+"） · 只影响这一次，改期仍保留原身份");
    $("event-title").value = event?.data.title || "";
    $("event-location").value = event?.data.location || ""; $("event-description").value = event?.data.description || "";
    const t = event?.data.time;
    $("event-kind").value = t?.type || "timed";
    $("event-zone").value = t?.type === "timed" ? t.time_zone : zone;
    $("event-start-date").value = t?.type === "all_day" ? t.start_date : selected;
    $("event-last-date").value = t?.type === "all_day" ? addDays(t.end_date,-1) : selected;
    $("event-start").value = t?.type === "timed" ? localInput(t.start_at,t.time_zone) : selected+"T09:00:00";
    $("event-end").value = t?.type === "timed" ? localInput(t.end_at,t.time_zone) : selected+"T10:00:00";
    if (t?.type === "timed") originalLocal = {start:$("event-start").value,end:$("event-end").value,zone:t.time_zone,time:t};
    kindChanged(); recurrenceChanged(); lock();
    if (!$("event-dialog").open) $("event-dialog").showModal();
    $("event-title").focus();
  }
  async function openEvent(target) {
    if (pending) throw new Error("请先重试上次保存，再打开其他事件。");
    const own = session, ticket = ++editSerial;
    const path = target?.series_id ? "/event-series/"+target.series_id+"/instances/"+target.position : "/events/"+(typeof target === "string" ? target : target.id);
    const result = await api(path), event = result.instance || result.event;
    if (own !== session || ticket !== editSerial) return;
    safeInteger(event.version); openForm(event);
  }

  function eventZoneChanged() {
    const tz = $("event-zone").value;
    try {new Intl.DateTimeFormat("en",{timeZone:tz}).format();} catch(_){throw new ApiFailure("unknown_time_zone");}
    if (!originalLocal || originalLocal.zone === tz) return;
    for (const which of ["start","end"]) {
      if (originalLocal[which] !== null && $("event-"+which).value === originalLocal[which]) {
        $("event-"+which).value = localInput(originalLocal.time[which+"_at"],tz);
        originalLocal[which] = $("event-"+which).value;
      }
      choices.delete(which); $(which+"-choice").hidden = true; $(which+"-choice").replaceChildren();
    }
    originalLocal.zone = tz;
  }
  function deadlineZoneChanged() {
    const tz = $("todo-zone").value;
    if(tz === deadlineInputZone) return;
    try {new Intl.DateTimeFormat("en",{timeZone:tz}).format();} catch(_){throw new ApiFailure("unknown_time_zone");}
    if (todoOriginal && $("todo-local").value === todoOriginal.local) {
      $("todo-local").value = localInput(todoOriginal.deadline.at,tz);
      todoOriginal.local = $("todo-local").value; todoOriginal.zone = tz;
      todoOriginal.deadline.time_zone = tz;
    }
    deadlineInputZone = tz;
    todoChoice = null; $("todo-choice").hidden = true; $("todo-choice").replaceChildren();
  }
  async function resolveField(which) {
    const local = $("event-"+which).value, tz = $("event-zone").value;
    if (originalLocal && local === originalLocal[which] && tz === originalLocal.zone) return originalLocal.time[which+"_at"];
    const key = local+"|"+tz, select = $(which+"-choice");
    if (choices.get(which)?.key === key && select.value) return select.value;
    const result = await api("/calendar/resolve-time","POST",{local,time_zone:tz});
    if (result.candidates.length === 1) {select.hidden = true; return result.candidates[0].instant;}
    if (choices.get(which)?.key !== key) {
      select.replaceChildren(new Option("请选择明确偏移…",""));
      result.candidates.forEach((c,i) => select.append(new Option((i===0?"较早一次 · ":"较晚一次 · ")+c.offset_time,c.instant)));
      choices.set(which,{key}); select.hidden = false;
    }
    throw new Error((which === "start" ? "开始" : "结束")+"时间存在夏令时歧义，请在对应选择框中选择偏移，再保存。");
  }
  async function saveEvent(e) {
    e.preventDefault(); if (pending || busy || preparing || !session || session.baseline) return;
    const own = session, ticket = editSerial;
    preparing = true; lock();
    $("form-error").textContent = "";
    try {
      let time;
      if ($("event-kind").value === "timed") eventZoneChanged();
      if ($("event-kind").value === "all_day") {
        const start = $("event-start-date").value, last = $("event-last-date").value;
        if (!start || !last || last < start) throw new ApiFailure("invalid_event_interval");
        time = {type:"all_day",start_date:start,end_date:addDays(last,1)};
      } else {
        const start_at = await resolveField("start"), end_at = await resolveField("end");
        time = {type:"timed",start_at,end_at,time_zone:$("event-zone").value};
      }
      const data = {title:$("event-title").value,description:$("event-description").value || null,location:$("event-location").value || null,time};
      const body = {request_id:uid(),base_version:editing?.version || 0,data};
      let path = writePath(editing), method = editing ? "PUT" : "POST";
      if (!editing) {
        const repeated = $("event-repeat").value !== "none";
        body.id = (repeated ? "s-" : "e-")+uid();
        if (repeated) {path = "/event-series"; body.rule = currentRule();}
      } else if (editing.scope === "series") body.rule = currentRule();
      if (session !== own || ticket !== editSerial || !$("event-dialog").open) throw new ApiFailure("cancelled");
      preparing = false;
      await commit(path,method,body,async () => {
        $("event-dialog").close(); return refresh();
      });
    } catch (error) {showError(error);} finally { preparing = false; lock(); }
  }
  async function selectDay(day) {
    if (day < "1900-01-01" || day > "9998-12-31") throw new Error("页面支持 1900–9998 年，请选择范围内日期。");
    selected = day; render(); lock(); if (session) await refresh();
  }
  async function navigate(direction) {
    if (view === "week") return selectDay(addDays(selected,direction*7));
    const d = calendarDate(selected.slice(0,8)+"01"); d.setUTCMonth(d.getUTCMonth()+direction); return selectDay(iso(d));
  }
  async function rebuild() {
    if (!session || busy) return;
    const own = session; busy = true; lock(); let cursor = 0;
    try {
      const me = await api("/devices/me","GET",undefined,own,true);
      if (me.sync_generation !== own.generation) throw new ApiFailure("sync_generation_mismatch");
      // Resume only this new device's confirmed baseline pages. The retained map
      // is for this online page, never an offline database or background queue.
      cursor = me.acknowledged_cursor; safeInteger(cursor);
      notice("正在读取并确认所有类型的恢复基线…");
      while (true) {
        const page = await api("/sync/changes?after="+cursor+"&limit=200","GET",undefined,own);
        for (const change of page.changes) {
          if (!["record","todo","event","series","finance"].includes(change.entity_type)) throw new ApiFailure("sync_protocol_upgrade_required");
          safeInteger(change.sequence); safeInteger(change[change.entity_type].version);
          if (change.entity_type === "todo") validateTodo(change.todo);
          if (change.entity_type === "finance") validatePersonalHubFinance(change.finance);
          own.state.set(change.entity_type+":"+change[change.entity_type].id,change[change.entity_type]);
        }
        safeInteger(page.next_cursor);
        await api("/sync/ack","POST",{cursor:page.next_cursor},own);
        cursor = page.next_cursor;
        if (!page.has_more) break;
      }
      const after = await api("/devices/me","GET",undefined,own,true);
      own.baseline = after.baseline_required;
      if (own.baseline) throw new ApiFailure("baseline_required");
      await refresh(); notice("恢复基线已重建，可继续保存新的日程。");
    } catch (e) {showError(e);} finally {busy = false; lock();}
  }

  // Match the server White_Space property; JS trim also strips BOM, which Rust preserves.
  const queryText = value => value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu,"");
  function calendarFilterLabel() {
    const names = {events:"事件（含重复）",todo_plans:"待办计划",todo_deadlines:"待办截止"};
    const [start,end] = range();
    const kinds = calendarFilter.categories === "none" ? "未选择类别" : calendarFilter.categories.split(",").map(k=>names[k]).join("、");
    $("calendar-filter-state").textContent = "日历筛选："+start+" 至 "+addDays(end,-1)+" · "+kinds+" · "+(queryText(calendarFilter.q) ? "关键词「"+queryText(calendarFilter.q)+"」" : "未限定关键词")+" · "+zone;
    $("calendar-empty").hidden = !loaded || events.length+calendarPlans.length+calendarTodos.length !== 0;
  }
  async function applyCalendarFilter(e) {
    e?.preventDefault();
    if (pending || busy || preparing || loading) return;
    const categories = [["category-events","events"],["category-plans","todo_plans"],["category-deadlines","todo_deadlines"]].filter(([id])=>$(id).checked).map(([,name])=>name);
    calendarFilter = {categories:categories.join(",") || "none",q:$("calendar-keyword").value};
    calendarFilterLabel(); if(session) await refresh();
  }
  async function seriesPage(cursor = "") {
    if (!session || pending || busy || preparing || loading) throw new Error("请先完成或重试当前操作。");
    const own = session, ticket = ++seriesSerial;
    preparing = true; lock(); $("series-error").textContent = "";
    try {
      const query = new URLSearchParams({limit:"25",q:seriesQuery});
      if(cursor) query.set("after",cursor);
      const result = await api("/event-series?"+query);
      if(own !== session || ticket !== seriesSerial || !$("series-dialog").open) return;
      const list = $("series-list"); list.replaceChildren();
      for(const summary of result.series) {
        safeInteger(summary.version);
        const card = node("div",undefined,"series-card"), button = node("button",summary.title);
        card.dataset.seriesId = summary.id;
        button.type = "button"; button.dataset.seriesEntry = "";
        button.addEventListener("click",()=>loadSeries(summary.id).catch(showError));
        card.append(button,node("p","系列 "+summary.id+" · "+ruleSummary(summary.rule)+" · "+summary.exception_count+" 条例外","field-help"));
        list.append(card);
      }
      if(!result.series.length) list.append(node("p","没有符合查找条件的活系列。","empty"));
      seriesNext = result.next_after; seriesMore = result.has_more;
      $("series-page-label").textContent = "第 "+(seriesIndex+1)+" 页 · "+result.series.length+" 个活系列"+(seriesMore ? " · 还有下一页" : " · 已到末页")+" · "+(queryText(seriesQuery) ? "查找「"+queryText(seriesQuery)+"」" : "全部活系列")+"；各页为读取时快照，其他终端改动后可重新查找。";
    } finally {if(own === session){preparing=false;lock();}}
  }
  async function manageSeries() {
    if(!session || pending || busy || preparing || loading) throw new Error("请先完成或重试当前操作。");
    seriesSelection = null; seriesIndex = 0; seriesCursors = [""];
    $("series-detail").hidden = true;
    $("series-dialog").showModal(); $("series-heading").focus();
    await seriesPage();
  }

  function managedTimeLabel(time) {
    if(time.type === "all_day") return time.start_date+" 至 "+addDays(time.end_date,-1)+"（全天，日期包含）";
    const a=parts(time.start_at,time.time_zone), b=parts(time.end_at,time.time_zone);
    return a.date+" "+a.time+" "+a.offset+" → "+b.date+" "+b.time+" "+b.offset+" · "+time.time_zone;
  }
  async function loadSeries(id) {
    if(!session || pending || busy || preparing || loading) throw new Error("请先完成或重试当前操作。");
    const own = session, ticket = ++seriesSerial;
    preparing = true; lock(); $("series-error").textContent = "";
    try {
      const result = await api("/event-series/"+id+"/exceptions");
      if(own !== session || ticket !== seriesSerial || !$("series-dialog").open) return;
      safeInteger(result.series.version); seriesSelection = result.series;
      const data = seriesSelection.data;
      const summaryCard = [...document.querySelectorAll(".series-card")].find(card=>card.dataset.seriesId === id);
      if(summaryCard) {summaryCard.querySelector("button").textContent=data.event.title;summaryCard.querySelector(".field-help").textContent="系列 "+id+" · "+ruleSummary(data.rule)+" · "+data.exceptions.length+" 条例外";}
      $("series-detail").hidden = false;
      $("series-detail-title").textContent = data.event.title+" · 系列 "+id+" · 版本 "+seriesSelection.version;
      $("series-rule").textContent = ruleSummary(data.rule)+" · "+data.exceptions.length+" 条例外"+(data.exceptions.length ? " · 整组时间与规则锁定" : " · 无例外，可编辑整组时间与规则");
      $("series-default").textContent = "默认安排："+managedTimeLabel(data.event.time)+(data.event.location ? " · 地点："+data.event.location : "")+(data.event.description ? " · 描述："+data.event.description : "");
      const list = $("series-exceptions"); list.replaceChildren();
      for(const exception of data.exceptions) {
        const position = result.positions.find(p=>p.position === exception.position);
        const card = node("div",undefined,"exception-card");
        card.append(node("strong","原发生位置 "+exception.position+" · "+position.nominal_date));
        card.append(node("p",position.default_time ? "原安排："+managedTimeLabel(position.default_time) : "默认规则在该位置没有实例（DST 缺口）。","field-help"));
        card.append(node("p",exception.cancelled ? "当前：已取消" : "当前："+exception.data.title+" · "+managedTimeLabel(exception.data.time),"field-help"));
        if(!exception.cancelled) {if(exception.data.location) card.append(node("p","地点："+exception.data.location,"field-help")); if(exception.data.description) card.append(node("p","描述："+exception.data.description,"field-help"));}
        const button = node("button","恢复该次原安排");
        button.type = "button"; button.dataset.write = "";
        let armed = false;
        button.addEventListener("click",async()=>{
          if(!session || session.baseline || pending || busy || preparing || loading) return;
          if(!armed){armed=true;button.textContent="确认恢复位置 "+exception.position+"（撤销这条例外）";return;}
          try {
            await commit("/event-series/"+id+"/instances/"+exception.position+"/restore","POST",
              {request_id:uid(),base_version:seriesSelection.version},async()=>{
                const ok = await refresh();
                if(session && $("series-dialog").open) await loadSeries(id);
                return ok === false ? false : position.default_time ? "已恢复该次原安排，稳定身份保持。" : "已撤销该次例外；默认规则在该位置没有实例（DST 缺口），未制造新实例。";
              });
          } catch(error){showError(error);}
        });
        card.append(button); list.append(card);
      }
      if(!data.exceptions.length) list.append(node("p","当前没有单次例外。","empty"));
      $("series-detail-title").focus();
    } finally {if(own === session){preparing=false;lock();}}
  }
  function editManagedSeries() {
    if(!seriesSelection || !session || session.baseline || pending || busy || preparing || loading) return;
    const s = seriesSelection;
    $("series-dialog").close();
    openForm({id:s.id,series_id:s.id,version:s.version,scope:"series",data:s.data.event,rule:s.data.rule,exceptions:s.data.exceptions});
  }
  on("calendar-filter","submit",applyCalendarFilter);
  on("clear-keyword","click",async()=>{$("calendar-keyword").value="";await applyCalendarFilter();});
  on("manage-series","click",manageSeries);
  on("series-search","submit",async e=>{e.preventDefault();seriesQuery=$("series-keyword").value;seriesIndex=0;seriesCursors=[""];seriesSelection=null;$("series-detail").hidden=true;await seriesPage();});
  on("clear-series","click",async()=>{$("series-keyword").value="";seriesQuery="";seriesIndex=0;seriesCursors=[""];await seriesPage();});
  on("series-next","click",async()=>{if(seriesMore){seriesCursors[++seriesIndex]=seriesNext;await seriesPage(seriesNext);}});
  on("series-previous","click",async()=>{if(seriesIndex>0) await seriesPage(seriesCursors[--seriesIndex]);});
  on("reload-series","click",()=>seriesSelection && loadSeries(seriesSelection.id));
  on("edit-series","click",editManagedSeries); on("retry-series","click",sendPending);
  for(const id of ["close-series","return-calendar"]) on(id,"click",()=>{seriesSerial++;$("series-dialog").close();});
  $("series-dialog").addEventListener("cancel",()=>{seriesSerial++;});
  on("credential-file","change",connect);
  on("logout","click",() => disconnect());
  on("baseline","click",rebuild); on("retry","click",sendPending); on("retry-event","click",sendPending);
  on("refresh","click",refresh); on("previous","click",() => navigate(-1)); on("next","click",() => navigate(1));
  on("today","click",() => selectDay(todayDate()));
  on("selected-date","change",() => selectDay($("selected-date").value));
  on("month-view","click",async () => {view="month"; render(); lock(); if(session) await refresh();});
  on("week-view","click",async () => {view="week"; render(); lock(); if(session) await refresh();});
  on("apply-zone","click",async () => {
    const candidate = $("display-zone").value;
    try {new Intl.DateTimeFormat("en",{timeZone:candidate}).format();}
    catch (_) {throw new ApiFailure("unknown_time_zone");}
    zone = candidate; reference = null; render(); lock(); if(session) await refresh();
  });
  on("new-event","click",() => openForm()); on("event-kind","change",kindChanged);
  on("event-zone","change",eventZoneChanged);
  for (const which of ["start","end"]) on("event-"+which,"input",()=>{
    if(originalLocal) originalLocal[which] = null;
    choices.delete(which); $(which+"-choice").hidden = true; $(which+"-choice").replaceChildren();
  });
  on("event-form","submit",saveEvent);
  for (const id of ["close-dialog","cancel-event"]) on(id,"click",() => { editSerial++; $("event-dialog").close(); });
  on("reload-event","click",() => editing?.scope === "series" ? changeScope() : openEvent(editing));
  on("edit-scope","change",changeScope);
  for (const id of ["event-repeat","repeat-interval","repeat-ending","repeat-count","repeat-until"]) on(id,"change",recurrenceChanged);
  document.querySelectorAll('[name="repeat-weekday"]').forEach(n => n.addEventListener("change",recurrenceChanged));
  on("delete-event","click",async () => {
    if (!editing) return;
    if (!deleteArmed) {deleteArmed = true; $("delete-event").textContent = editing.series_id ? (editing.scope === "series" ? "确认删除全部（包括单次例外）" : "确认只取消这一次") : "确认永久删除"; return;}
    await commit(writePath(editing),"DELETE",{request_id:uid(),base_version:editing.version},async () => {
      $("event-dialog").close(); return refresh();
    });
  });
  on("new-todo","click",() => openTodoForm());
  on("todo-form","submit",saveTodo); on("todo-kind","change",todoKindChanged);
  on("todo-plan-kind","change",planKindChanged);
  on("todo-plan-zone","change",planZoneChanged);
  for (const which of ["start","end"]) on("todo-plan-"+which,"input",() => {
    if (planOriginal) planOriginal[which] = null;
    clearPlanChoice(which);
  });
  on("todo-zone","change",deadlineZoneChanged);
  on("todo-local","input",()=>{todoOriginal=null;todoChoice=null;$("todo-choice").hidden=true;$("todo-choice").replaceChildren();});
  on("retry-todo","click",sendPending); on("reload-todo","click",() => openTodo(todoEdit.id));
  for (const id of ["close-todo","cancel-todo"]) on(id,"click",() => {editSerial++; $("todo-dialog").close();});
  for (const id of ["todo-status","todo-due","todo-plan-filter"]) on(id,"change",refresh);
  on("delete-todo","click",async () => {
    if (!todoEdit) return;
    if (!todoDeleteArmed) {todoDeleteArmed = true; $("delete-todo").textContent = "确认永久删除"; return;}
    await commit("/todos/"+todoEdit.id,"DELETE",{request_id:uid(),base_version:todoEdit.version},async () => {
      $("todo-dialog").close(); return refresh();
    });
  });
  $("todo-dialog").addEventListener("cancel",() => {editSerial++;});
  const canRefresh = () => session?.generation && !pending && !busy && !preparing && !loading && !$("event-dialog").open && !$("todo-dialog").open && !$("series-dialog").open && document.visibilityState === "visible";
  setInterval(() => {if (canRefresh()) refresh();},60000);
  document.addEventListener("visibilitychange",() => {if (canRefresh()) refresh();});
  window.addEventListener("focus",() => {if (canRefresh()) refresh();});
  $("event-dialog").addEventListener("cancel",() => { editSerial++; });
  window.addEventListener("pagehide",() => disconnect());
  render(); lock();
})();
