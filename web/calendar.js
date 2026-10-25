"use strict";
(() => {
  const $ = id => document.getElementById(id);
  const weekdays = ["一","二","三","四","五","六","日"];
  let session = null, pending = null, busy = false, preparing = false, serial = 0, loadSerial = 0, editSerial = 0;
  let zone = "Asia/Hong_Kong", view = "month", events = [], todos = [], loaded = false;
  let editing = null, originalLocal = null, deleteArmed = false;
  const choices = new Map();
  class ApiFailure extends Error {
    constructor(code, status = 0) { super(code); this.code = code; this.status = status; }
  }
  const messages = {
    series_deleted:"整个系列已删除，请刷新日历；旧请求不能恢复它。",
    series_not_found:"系列不存在或已删除，请刷新日历。",
    instance_not_found:"这个发生位置不存在或已取消，请刷新日历。",
    instance_cancelled:"这一次已取消，不能再次修改或恢复。",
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
    document.querySelectorAll("[data-write]").forEach(n => { n.disabled = !session || session.baseline || busy || preparing || !!pending; });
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
    $("baseline").disabled = busy;
  }
  function disconnect(text = "已退出连接。内存凭据、当前数据和未确认请求已清除。") {
    serial++; loadSerial++; editSerial++; preparing = false;
    if (session) session.controller.abort();
    session = null; pending = null; events = []; todos = []; loaded = false; busy = false;
    editing = null; originalLocal = null; choices.clear();
    $("credential-file").value = ""; $("logout").hidden = true;
    $("connection-label").textContent = "连接你的设备";
    $("connection-help").textContent = "选择本机 device add 生成的凭据文件。仅在此页面内存使用，关闭或退出即清除。";
    $("event-dialog").close(); $("event-form").reset(); $("todo-create").reset();
    render(); lock(); notice(text);
  }
  async function api(path, method = "GET", body, own = session, discovery = false) {
    if (!own || session !== own) throw new ApiFailure("cancelled");
    const headers = {Authorization:own.authorization};
    if (!discovery) {
      headers["X-Personal-Hub-Generation"] = own.generation;
      headers["X-Personal-Hub-Sync-Protocol"] = "4";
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
      if (me.sync_protocol !== 4) throw new ApiFailure("sync_protocol_upgrade_required");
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
  function parts(instant, tz = zone) {
    const format = new Intl.DateTimeFormat("en-CA", {timeZone:tz,year:"numeric",month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",second:"2-digit",hourCycle:"h23"});
    const p = Object.fromEntries(format.formatToParts(new Date(instant)).map(p => [p.type,p.value]));
    return {date:p.year.padStart(4,"0")+"-"+p.month+"-"+p.day,time:p.hour+":"+p.minute+":"+p.second};
  }
  function todayDate() { return parts(new Date().toISOString()).date; }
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
    notice("正在加载日历和待办…");
    const [start,end] = range();
    try {
      const [calendar,list] = await Promise.all([
        api("/events?"+new URLSearchParams({start_date:start,end_date:end,time_zone:zone})),
        api("/todos")
      ]);
      if (ticket !== loadSerial) return false;
      calendar.events.forEach(e => safeInteger(e.version)); list.todos.forEach(t => safeInteger(t.version));
      events = calendar.events; todos = list.todos; loaded = true; render(); lock();
      notice(session.baseline ? "查看已就绪；保存前请明确重建恢复基线。" : "已更新 · "+events.length+" 个可见事件 · "+todos.length+" 项待办");
      return true;
    } catch (e) {
      if (ticket === loadSerial) { events = []; todos = []; loaded = false; render(); showError(e); }
      return false;
    }
  }
  function dayEvents(day) {
    return events.filter(e => {
      const t = e.data.time;
      if (t.type === "all_day") return t.start_date <= day && t.end_date > day;
      const start = parts(t.start_at), end = parts(t.end_at);
      const zero = end.time === "00:00:00" && !/[1-9]/.test(t.end_at.split(".")[1]?.slice(0,-1) || "");
      return start.date <= day && end.date >= day && !(end.date === day && zero);
    });
  }
  function timeLabel(e, full = false) {
    const t = e.data.time;
    if (t.type === "all_day") return t.end_date === addDays(t.start_date,1) ? "全天" : "全天 · "+t.start_date+" 至 "+addDays(t.end_date,-1);
    const a = parts(t.start_at), b = parts(t.end_at);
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
      grid.append(cell);
    }
    $("agenda-title").textContent = Number(selected.slice(5,7))+" 月 "+Number(selected.slice(8))+" 日";
    const agenda = $("agenda-list"); agenda.replaceChildren();
    const dayList = dayEvents(selected);
    $("agenda-count").textContent = loaded ? dayList.length+" 个事件 · "+zone : "连接后加载";
    dayList.forEach(e => agenda.append(eventButton(e,true)));
    if (dayList.length === 0) agenda.append(node("p",loaded ? "这一天还没有安排，留点空白也很好。" : "连接设备后查看日程。","empty"));
    renderTodos();
  }
  function renderTodos() {
    const list = $("todo-list"); list.replaceChildren();
    todos.forEach(todo => {
      const row = node("div",undefined,"todo-row"+(todo.completed?" completed":""));
      const check = node("input"); check.type = "checkbox"; check.checked = todo.completed;
      check.setAttribute("aria-label",(todo.completed?"取消完成：":"完成：")+todo.title); check.dataset.write = "";
      check.addEventListener("change",() => {
        commit("/todos/"+todo.id+"/completion","PUT",{request_id:uid(),base_version:todo.version,completed:check.checked},refresh).catch(showError);
      });
      const title = node("input"); title.type = "text"; title.value = todo.title; title.setAttribute("aria-label","修改待办标题"); title.dataset.write = "";
      const save = node("button","保存标题"); save.dataset.write = "";
      const saveTitle = () => commit("/todos/"+todo.id+"/title","PUT",{request_id:uid(),base_version:todo.version,title:title.value},refresh).catch(showError);
      save.addEventListener("click",saveTitle);
      title.addEventListener("keydown",e => { if (e.key === "Enter") {e.preventDefault(); saveTitle();} });
      const remove = node("button","删除","danger"); remove.dataset.write = ""; let armed = false;
      remove.addEventListener("click",() => {
        if (!armed) {armed = true; remove.textContent = "确认删除"; return;}
        commit("/todos/"+todo.id,"DELETE",{request_id:uid(),base_version:todo.version},refresh).catch(showError);
      });
      row.append(check,title,save,remove); list.append(row);
    });
    if (!todos.length) list.append(node("p",loaded?"待办清单是空的。添加一件想做的事吧。":"连接设备后查看待办。","empty"));
  }
  const uid = () => crypto.randomUUID();
  async function commit(path,method,body,success) {
    if (!session || session.baseline || pending || busy || preparing) return;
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
      const refreshed = await item.success(result); notice(refreshed === false ? "已保存，但重新加载失败。请点击刷新数据。" : "已保存。", refreshed === false);
    } catch (e) {
      if (session !== item.own) return;
      if (e.status >= 400 && e.status < 500) {
        pending = null;
        if (e.code === "version_conflict" && editing && (item.path.startsWith("/events/") || item.path.startsWith("/event-series/"))) $("reload-event").hidden = false;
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
    $("scope-field").hidden = !event?.series_id;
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
    if (event?.series_id) $("event-version").textContent = "系列版本 "+event.version+" · 原发生位置 "+event.position+"（"+event.nominal_date+"） · "+(event.scope === "series" ? "影响所有默认实例，保留单次例外" : "只影响这一次，改期仍保留原身份");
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
          if (!["record","todo","event","series"].includes(change.entity_type)) throw new ApiFailure("sync_protocol_upgrade_required");
          safeInteger(change.sequence); safeInteger(change[change.entity_type].version);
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
    zone = candidate; render(); lock(); if(session) await refresh();
  });
  on("new-event","click",() => openForm()); on("event-kind","change",kindChanged);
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
  on("todo-create","submit",async e => {
    e.preventDefault();
    await commit("/todos","POST",{request_id:uid(),id:"t-"+uid(),base_version:0,title:$("todo-new-title").value},async () => {
      $("todo-create").reset(); return refresh();
    });
  });
  $("event-dialog").addEventListener("cancel",() => { editSerial++; });
  window.addEventListener("pagehide",() => disconnect());
  render(); lock();
})();
