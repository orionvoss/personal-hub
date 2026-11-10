import { $, node } from "/assets/shared/dom.js";
import { ApiFailure, safeInteger, showError, on } from "./ui.js";
import { fieldValues, restoreFields, choiceState, restoreChoice, checkedLinks, restoreLinks, bindDraftForm } from "./drafts.js";

const uid = () => crypto.randomUUID();
import { validateTodo as validateTodoSnapshot } from "./snapshot.js";
const validateTodo = (todo) =>
  validateTodoSnapshot(todo, safeInteger, (code) => new ApiFailure(code));
export function createTodos({ io, time, getCalendar, projects, getRepeats }) {
  const calendar = {
    get zone() {
      return getCalendar().zone;
    },
    get selected() {
      return getCalendar().selected;
    },
  };
  let todoEdit = null,
    todoOriginal = null,
    todoChoice = null,
    todoDeleteArmed = false;
  let planOriginal = null,
    planInputZone = null,
    deadlineInputZone = null;
  let extraPlans = [], extraSerial = 0, completionEditor = null, completionInputZone = null;
  let draftId = null, createId = null;
  const draftFields = ["todo-title", "todo-primary-project", "todo-parent", "todo-kind", "todo-date",
    "todo-zone", "todo-local", "todo-plan-kind", "todo-plan-zone", "todo-plan-start", "todo-plan-end",
    "todo-completed-zone", "todo-completed-at"];
  const planChoices = new Map();
  const statusLabel = (todo) => (todo.source ? "↻ " : "") + (todo.skipped ? "↷ 已跳过" : todo.completed ? "☑ 已完成" : "☐ 待办");
  const sourceLabel = (todo) => todo.source ? " · ↻ 重复 / " + todo.source.nominal_date : "";
  function todoDay(todo) {
    const d = todo.deadline;
    return !d ? null : d.type === "date" ? d.date : time.parts(d.at).date;
  }
  function deadlineLabel(todo) {
    const d = todo.deadline;
    if (!d) return "无截止信息";
    return d.type === "date"
      ? "截止 " + d.date + "（包含当天）"
      : "截止 " + time.parts(d.at).date + " " + time.parts(d.at).time + " · " + calendar.zone;
  }
  function planLabel(todo) {
    const plan = todo.execution_plan ?? todo.plan;
    return plan
      ? "计划 " + time.timeLabel({ data: { time: plan } }, true) + " · " + calendar.zone +
        (todo.execution_plan ? " · 时段 " + (todo.plan_index + 1) :
          todo.extra_plans?.length ? " · 共 " + (todo.extra_plans.length + 1) + " 个时段" : "")
      : "未安排";
  }
  function completionLabel(todo) {
    if (!todo.completed) return "";
    return todo.completed_at
      ? " · 完成于 " + time.parts(todo.completed_at).date + " " + time.parts(todo.completed_at).time + " · " + calendar.zone
      : " · 完成时间未记录";
  }
  function planButton(todo, agenda = false) {
    const button = node(
      "button",
      undefined,
      (agenda ? "agenda-card" : "event-chip") +
        " todo-plan-chip" +
        (todo.completed ? " completed" : ""),
    );
    button.type = "button";
    const state = statusLabel(todo);
    if (agenda)
      button.append(
        node("p", "待办" + planLabel(todo), "event-time"),
        node("strong", state + " · " + todo.title),
      );
    else
      button.textContent =
        "待办计划 · " +
        state +
        " · " +
        time.timeLabel({ data: { time: todo.execution_plan ?? todo.plan } }) +
        " · " +
        todo.title;
    button.addEventListener("click", () => openTodo(todo.id).catch(showError));
    return button;
  }
  function todoButton(todo, agenda = false) {
    const button = node(
      "button",
      undefined,
      (agenda ? "agenda-card" : "event-chip") + " todo-chip" + (todo.completed ? " completed" : ""),
    );
    button.type = "button";
    const state = statusLabel(todo);
    if (agenda)
      button.append(
        node("p", "待办" + deadlineLabel(todo), "event-time"),
        node("strong", state + " · " + todo.title),
      );
    else
      button.textContent =
        "待办截止 · " +
        state +
        " · " +
        (todo.deadline.type === "instant"
          ? time.parts(todo.deadline.at).time.slice(0, 5) + " 截止 · "
          : "") +
        todo.title;
    button.addEventListener("click", () => openTodo(todo.id).catch(showError));
    return button;
  }
  function renderTodos(todos, reference, loaded, occurrences = []) {
    const list = $("todo-list");
    list.replaceChildren();
    if (reference && loaded)
      $("todo-reference").textContent =
        "分类依据：" +
        reference.today +
        " · " +
        reference.time_zone +
        " · 服务器 " +
        reference.as_of +
        (io.session?.offline ? "。离线副本，分类依据未更新。" : "。每分钟、返回页面或刷新更新；编辑期间保留当前依据。");
    else $("todo-reference").textContent = "连接后取得服务器分类依据。";
    todos.forEach((todo) => {
      const row = node("div", undefined, "todo-row" + (todo.completed ? " completed" : ""));
      const button = node("button", undefined, "todo-open");
      button.type = "button";
      button.append(
        node("strong", statusLabel(todo) + " · " + todo.title),
        node("small", planLabel(todo) + " · " + deadlineLabel(todo) + completionLabel(todo) + sourceLabel(todo) + (todo.relations?.parent_id?" · 子任务 / "+projects.taskTitle(todo.relations.parent_id):"") + (todo.relations?.primary_project_id?" · 主要归属 / "+projects.title(todo.relations.primary_project_id):"") + " · 打开编辑"),
      );
      button.addEventListener("click", () => openTodo(todo.id).catch(showError));
      row.append(button);
      list.append(row);
    });
    for (const occurrence of occurrences) {
      const row = node("div", undefined, "todo-row");
      row.append(getRepeats().occurrenceButton(occurrence, "list")); list.append(row);
    }
    if (!todos.length && !occurrences.length)
      list.append(node("p", loaded ? "此筛选下没有待办。" : "登录后查看待办。", "empty"));
  }
  function todoKindChanged() {
    const kind = $("todo-kind").value;
    $("todo-date-fields").hidden = kind !== "date";
    $("todo-instant-fields").hidden = kind !== "instant";
    $("todo-date").required = kind === "date";
    $("todo-local").required = $("todo-zone").required = kind === "instant";
  }
  function planKindChanged() {
    const timed = $("todo-plan-kind").value === "timed";
    $("todo-plan-fields").hidden = !timed;
    $("todo-extra-plan-fields").hidden = !timed;
    for (const id of ["todo-plan-start", "todo-plan-end", "todo-plan-zone"]) $(id).required = timed;
    for (const extra of extraPlans)
      for (const input of [extra.zone, extra.start.input, extra.end.input]) input.required = timed;
  }

  // Each endpoint owns its original instant and its own explicit DST choice.
  // A metadata-only edit must not round the stored instant to the input's seconds.
  function endpointEditor(input, select, getZone, label, at = null) {
    const editor = { input, select, original: at ? { at, local: input.value } : null, choice: null };
    editor.clearChoice = () => {
      editor.choice = null;
      select.replaceChildren();
      select.hidden = true;
    };
    editor.setInstant = (instant) => {
      input.value = time.localInput(instant, getZone());
      editor.original = { at: instant, local: input.value };
      editor.clearChoice();
    };
    editor.changeZone = () => {
      if (editor.original && input.value === editor.original.local)
        editor.setInstant(editor.original.at);
      else editor.clearChoice();
    };
    editor.resolve = async () => {
      const local = input.value, tz = getZone();
      if (editor.original && local === editor.original.local) return editor.original.at;
      const key = local + "|" + tz;
      if (editor.choice === key && select.value) return select.value;
      const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
      if (result.candidates.length === 1) {
        select.hidden = true;
        return result.candidates[0].instant;
      }
      if (editor.choice !== key) {
        select.replaceChildren(new Option("请选择明确偏移…", ""));
        result.candidates.forEach((c, i) =>
          select.append(new Option((i ? "较晚一次 · " : "较早一次 · ") + c.offset_time, c.instant)),
        );
        editor.choice = key;
        select.hidden = false;
      }
      throw new Error(label + "存在夏令时歧义，请选择明确偏移，再保存。");
    };
    input.oninput = () => { editor.original = null; editor.clearChoice(); };
    return editor;
  }
  function validZone(tz) {
    try { new Intl.DateTimeFormat("en", { timeZone: tz }).format(); }
    catch (_) { throw new ApiFailure("unknown_time_zone"); }
  }
  function extraPlanLabels() {
    extraPlans.forEach((extra, index) => { extra.legend.textContent = "执行时段 " + (index + 2); });
    $("todo-plan-count").textContent = "共 " + (extraPlans.length + 1) + " 个执行时段，最多 32 个。";
    $("add-todo-plan").disabled = extraPlans.length >= 31 || !io.session || io.session.baseline || !!io.pending || io.busy || io.preparing || io.loading;
  }
  function addExtraPlan(plan = null, focus = true) {
    if (extraPlans.length >= 31) throw new Error("每项任务最多 32 个执行时段。");
    const id = "todo-extra-plan-" + ++extraSerial;
    const fieldset = node("fieldset", undefined, "extra-plan"), legend = node("legend");
    fieldset.append(legend);
    const zoneLabel = node("label", "输入与编辑时区（IANA）"), zone = node("input");
    zone.id = id + "-zone"; zoneLabel.htmlFor = zone.id; zone.setAttribute("list", "zones");
    zone.spellcheck = false; zone.required = true; zone.value = plan?.time_zone || calendar.zone;
    fieldset.append(zoneLabel, zone);
    const row = node("div", undefined, "form-row"), extra = { fieldset, legend, zone, inputZone: zone.value };
    for (const which of ["start", "end"]) {
      const group = node("div"), label = node("label", which === "start" ? "开始时间" : "结束时间");
      const input = node("input"), select = node("select");
      input.id = id + "-" + which; input.type = "datetime-local"; input.step = "1"; input.required = true;
      input.value = plan ? time.localInput(plan[which + "_at"], zone.value)
        : calendar.selected + (which === "start" ? "T09:00:00" : "T10:00:00");
      label.htmlFor = input.id; select.hidden = true;
      select.setAttribute("aria-label", "执行时段" + (which === "start" ? "开始" : "结束") + "时间歧义偏移选择");
      group.append(label, input, select); row.append(group);
      extra[which] = endpointEditor(input, select, () => zone.value,
        "执行时段" + (which === "start" ? "开始时间" : "结束时间"), plan?.[which + "_at"]);
    }
    extra.changeZone = () => {
      if (zone.value === extra.inputZone) return;
      validZone(zone.value);
      extra.start.changeZone(); extra.end.changeZone(); extra.inputZone = zone.value;
    };
    zone.onchange = () => { try { extra.changeZone(); } catch (error) { showError(error); } };
    const remove = node("button", "移除此时段"); remove.type = "button"; remove.dataset.write = "";
    remove.onclick = () => {
      extraPlans = extraPlans.filter((item) => item !== extra); fieldset.remove(); extraPlanLabels();
      io.drafts.autoSave("todo");
      $("add-todo-plan").focus();
    };
    fieldset.append(row, remove); $("todo-extra-plans").append(fieldset); extraPlans.push(extra);
    extraPlanLabels();
    if (focus) extra.start.input.focus();
  }
  function removeFirstPlan() {
    if (!extraPlans.length) { $("todo-plan-kind").value = "none"; planKindChanged(); return; }
    const extra = extraPlans.shift();
    $("todo-plan-zone").value = extra.zone.value; planInputZone = extra.inputZone;
    planOriginal = {};
    for (const which of ["start", "end"]) {
      const endpoint = extra[which], select = $("plan-" + which + "-choice");
      $("todo-plan-" + which).value = endpoint.input.value;
      planOriginal[which] = endpoint.original ? { ...endpoint.original, zone: extra.zone.value } : null;
      clearPlanChoice(which);
      if (endpoint.choice) {
        planChoices.set(which, endpoint.choice);
        select.replaceChildren(...[...endpoint.select.options].map((option) => option.cloneNode(true)));
        select.value = endpoint.select.value; select.hidden = endpoint.select.hidden;
      }
    }
    extra.fieldset.remove(); extraPlanLabels(); $("todo-plan-start").focus();
  }
  function completionChanged(defaultNow = false) {
    const completed = $("todo-completed").checked;
    $("todo-completion-fields").hidden = !completed;
    $("todo-completed-zone").required = completed;
    if (completed && !$("todo-completed-at").value && defaultNow)
      completionEditor.setInstant(new Date().toISOString());
    if (!completed) {
      $("todo-completed-at").value = ""; completionEditor.original = null; completionEditor.clearChoice();
    }
  }
  async function completedAt() {
    if (!$("todo-completed").checked || !$("todo-completed-at").value) return null;
    completionZoneChanged();
    return completionEditor.resolve();
  }
  function completionZoneChanged() {
    const tz = $("todo-completed-zone").value;
    if (tz === completionInputZone) return;
    validZone(tz); completionEditor.changeZone(); completionInputZone = tz;
  }
  function clearPlanChoice(which) {
    planChoices.delete(which);
    $("plan-" + which + "-choice").replaceChildren();
    $("plan-" + which + "-choice").hidden = true;
  }
  function planZoneChanged() {
    const tz = $("todo-plan-zone").value;
    if (tz === planInputZone) return;
    try {
      new Intl.DateTimeFormat("en", { timeZone: tz }).format();
    } catch (_) {
      throw new ApiFailure("unknown_time_zone");
    }
    for (const which of ["start", "end"]) {
      const original = planOriginal?.[which];
      // Editing metadata preserves determined, untouched endpoints, including nanos.
      if (original && $("todo-plan-" + which).value === original.local) {
        $("todo-plan-" + which).value = time.localInput(original.at, tz);
        original.local = $("todo-plan-" + which).value;
        original.zone = tz;
      }
      clearPlanChoice(which);
    }
    planInputZone = tz;
  }
  async function planEndpoint(which) {
    const local = $("todo-plan-" + which).value,
      tz = $("todo-plan-zone").value;
    const original = planOriginal?.[which],
      select = $("plan-" + which + "-choice");
    if (original && local === original.local) return original.at;
    const key = local + "|" + tz;
    if (planChoices.get(which) === key && select.value) return select.value;
    const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
    if (result.candidates.length === 1) {
      select.hidden = true;
      return result.candidates[0].instant;
    }
    if (planChoices.get(which) !== key) {
      select.replaceChildren(new Option("请选择明确偏移…", ""));
      result.candidates.forEach((c, i) =>
        select.append(new Option((i ? "较晚一次 · " : "较早一次 · ") + c.offset_time, c.instant)),
      );
      planChoices.set(which, key);
      select.hidden = false;
    }
    throw new Error(
      "计划" +
        (which === "start" ? "开始" : "结束") +
        "时间存在夏令时歧义，请分别明确选择偏移，再保存。",
    );
  }
  async function todoPlan() {
    if ($("todo-plan-kind").value === "none") return null;
    planZoneChanged();
    const start_at = await planEndpoint("start"),
      end_at = await planEndpoint("end");
    return { start_at, end_at, time_zone: $("todo-plan-zone").value };
  }
  function openTodoForm(todo = null, defaults = {}) {
    io.drafts.autoSave("todo");
    io.editSerial++;
    todoEdit = todo;
    createId = "t-" + uid(); draftId = "todo:" + uid();
    todoOriginal = null;
    todoChoice = null;
    todoDeleteArmed = false;
    $("todo-form").reset();
    $("todo-error").textContent = "";
    $("reload-todo").hidden = true;
    $("todo-choice").hidden = true;
    $("todo-dialog-title").textContent = todo ? "待办详情与编辑" : "新建待办";
    $("todo-version").textContent = todo
      ? "待办 " + todo.id + " · 服务器版本 " + todo.version
      : "标题、计划与截止原子创建";
    $("todo-source").hidden = !todo?.source;
    $("todo-instance-actions").hidden = !todo?.source;
    $("todo-source").textContent = todo?.source
      ? "↻ 重复待办 · 原发生日期 " + todo.source.nominal_date + " · " + (todo.skipped ? "这一次已跳过，可恢复为未完成。" : "这一次独立保存；改期、完成或编辑均不改变其他次。") : "";
    $("skip-todo").textContent = todo?.skipped ? "恢复这一次为未完成" : "跳过这一次";
    $("todo-title").value = todo?.title || "";
    const relation=todo?.relations||{parent_id:null,primary_project_id:null,project_ids:[],...defaults};
    projects.projectOptions($("todo-primary-project"),relation.primary_project_id);
    projects.taskOptions($("todo-parent"),relation.parent_id,todo?.id);
    const links=$("todo-project-links");links.replaceChildren();
    const linkedProjects=projects.projects.slice();
    for(const id of relation.project_ids)if(!linkedProjects.some(p=>p.id===id))linkedProjects.push({id,data:{title:id,kind:"project"}});
    for(const p of linkedProjects){
      const label=node("label"),check=node("input");check.type="checkbox";check.value=p.id;check.checked=relation.project_ids.includes(p.id);
      label.append(check,document.createTextNode(p.data.title+" · "+(p.data.kind==="period"?"时期":"项目")));links.append(label);
    }
    if(!projects.projects.length)links.append(node("p","暂无项目／时期，可先从日程页新建。","muted"));
    $("todo-project-search").value="";
    const children=$("todo-children");children.replaceChildren();
    if(todo){
      const rows=projects.tasks.filter(t=>t.relations?.parent_id===todo.id);
      children.append(node("h3","直接子任务 · "+rows.length+" 项"));
      for(const child of rows){
        const b=node("button",(child.completed?"☑ ":"☐ ")+child.title);b.type="button";
        b.onclick=()=>{openTodo(child.id).catch(showError);};children.append(b);
      }
    }
    $("new-subtask").hidden=!todo;
    relationNavigation();
    $("todo-completed").checked = todo?.completed || false;
    $("todo-completed-zone").value = calendar.zone;
    completionInputZone = calendar.zone;
    $("todo-completed-at").value = todo?.completed_at ? time.localInput(todo.completed_at, calendar.zone) : "";
    $("todo-completed-choice").replaceChildren();
    $("todo-completed-choice").hidden = true;
    completionEditor = endpointEditor($("todo-completed-at"), $("todo-completed-choice"),
      () => $("todo-completed-zone").value, "完成时间", todo?.completed_at);
    completionChanged();
    $("delete-todo").hidden = !todo;
    $("delete-todo").textContent = "删除待办";
    const d = todo?.deadline;
    $("todo-kind").value = d?.type || "none";
    $("todo-date").value = d?.type === "date" ? d.date : calendar.selected;
    $("todo-zone").value = d?.type === "instant" ? d.time_zone : calendar.zone;
    deadlineInputZone = $("todo-zone").value;
    $("todo-local").value =
      d?.type === "instant" ? time.localInput(d.at, d.time_zone) : calendar.selected + "T17:00:00";
    if (d?.type === "instant")
      todoOriginal = {
        local: $("todo-local").value,
        zone: d.time_zone,
        deadline: structuredClone(d),
      };
    const p = todo?.plan;
    planOriginal = null;
    planChoices.clear();
    $("todo-plan-kind").value = p ? "timed" : "none";
    $("todo-plan-zone").value = p?.time_zone || calendar.zone;
    planInputZone = $("todo-plan-zone").value;
    for (const which of ["start", "end"]) {
      $("todo-plan-" + which).value = p
        ? time.localInput(p[which + "_at"], p.time_zone)
        : calendar.selected + (which === "start" ? "T09:00:00" : "T10:00:00");
      clearPlanChoice(which);
    }
    if (p)
      planOriginal = Object.fromEntries(
        ["start", "end"].map((which) => [
          which,
          { local: $("todo-plan-" + which).value, zone: p.time_zone, at: p[which + "_at"] },
        ]),
      );
    extraPlans = []; extraSerial = 0;
    $("todo-extra-plans").replaceChildren();
    for (const plan of todo?.extra_plans || []) addExtraPlan(plan, false);
    extraPlanLabels();
    todoKindChanged();
    planKindChanged();
    io.lock();
    if (!$("todo-dialog").open) $("todo-dialog").showModal();
    $("todo-title").focus();
    io.drafts.begin("todo");
  }
  async function openTodo(id) {
    if (io.pending || io.busy || io.preparing || io.loading)
      throw new Error("请先完成或重试当前操作。");
    const own = io.session,
      ticket = ++io.editSerial;
    io.preparing = true;
    io.lock();
    try {
      const [result] = await Promise.all([io.api("/todos/" + id),projects.load()]);
      if (own !== io.session || ticket !== io.editSerial) return;
      validateTodo(result.todo);
      io.preparing = false;
      openTodoForm(result.todo);
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function todoDeadline() {
    const kind = $("todo-kind").value;
    if (kind === "none") return null;
    if (kind === "date") return { type: "date", date: $("todo-date").value };
    deadlineZoneChanged();
    const local = $("todo-local").value,
      tz = $("todo-zone").value,
      select = $("todo-choice");
    if (todoOriginal && local === todoOriginal.local && tz === todoOriginal.zone)
      return structuredClone(todoOriginal.deadline);
    const key = local + "|" + tz;
    if (todoChoice === key && select.value)
      return { type: "instant", at: select.value, time_zone: tz };
    const result = await io.api("/calendar/resolve-time", "POST", { local, time_zone: tz });
    if (result.candidates.length === 1) {
      select.hidden = true;
      return { type: "instant", at: result.candidates[0].instant, time_zone: tz };
    }
    if (todoChoice !== key) {
      select.replaceChildren(new Option("请选择明确偏移…", ""));
      result.candidates.forEach((c, i) =>
        select.append(new Option((i ? "较晚一次 · " : "较早一次 · ") + c.offset_time, c.instant)),
      );
      todoChoice = key;
      select.hidden = false;
    }
    throw new Error("截止时间存在夏令时歧义，请明确选择偏移，再保存。");
  }
  async function saveTodo(e) {
    e.preventDefault();
    if (!io.session || io.session.baseline || io.pending || io.busy || io.preparing || io.loading)
      return;
    if (await io.saveOfflineDraft("todo", () => $("todo-dialog").close())) return;
    const own = io.session,
      ticket = io.editSerial;
    io.preparing = true;
    io.lock();
    $("todo-error").textContent = "";
    try {
      const deadline = await todoDeadline(),
        plan = await todoPlan();
      const extra_plans = [];
      if (plan) for (const extra of extraPlans) {
        extra.changeZone();
        extra_plans.push({ start_at: await extra.start.resolve(), end_at: await extra.end.resolve(), time_zone: extra.zone.value });
      }
      const body = {
        request_id: uid(),
        base_version: todoEdit?.version || 0,
        title: $("todo-title").value,
        deadline,
        plan,
        extra_plans,
        completed: $("todo-completed").checked,
        completed_at: await completedAt(),
        relations:readRelations(),
      };
      if (!todoEdit) body.id = createId;
      if (own !== io.session || ticket !== io.editSerial || !$("todo-dialog").open)
        throw new ApiFailure("cancelled");
      const draft = await io.drafts.saveCurrent("todo");
      if (own !== io.session || ticket !== io.editSerial || !$("todo-dialog").open)
        throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(
        todoEdit ? "/todos/" + todoEdit.id + "/scheduled-details" : "/todos",
        todoEdit ? "PUT" : "POST",
        body,
        async () => {
          $("todo-dialog").close();
          return io.refresh();
        },
        { draftId: draft.id, draftRevision: draft.revision },
      );
    } catch (error) {
      showError(error);
    } finally {
      if (own === io.session) { io.preparing = false; io.lock(); }
    }
  }
  function deadlineZoneChanged() {
    const tz = $("todo-zone").value;
    if (tz === deadlineInputZone) return;
    try {
      new Intl.DateTimeFormat("en", { timeZone: tz }).format();
    } catch (_) {
      throw new ApiFailure("unknown_time_zone");
    }
    if (todoOriginal && $("todo-local").value === todoOriginal.local) {
      $("todo-local").value = time.localInput(todoOriginal.deadline.at, tz);
      todoOriginal.local = $("todo-local").value;
      todoOriginal.zone = tz;
      todoOriginal.deadline.time_zone = tz;
    }
    deadlineInputZone = tz;
    todoChoice = null;
    $("todo-choice").hidden = true;
    $("todo-choice").replaceChildren();
  }
  function lock() {
    $("todo-form")
      .querySelectorAll("input,select")
      .forEach((n) => {
        n.disabled = !!io.pending || io.busy || io.preparing || io.loading;
      });
    extraPlanLabels();
    if (todoEdit?.skipped) $("todo-completed").disabled = true;
    $("skip-todo").disabled = !io.session || io.session.baseline || !!io.pending || io.busy || io.preparing || io.loading || !!todoEdit?.completed;
    $("retry-todo").hidden = !io.pending;
    $("retry-todo").disabled = io.busy || !io.session;
  }
  function reset() {
    todoEdit = null;
    todoOriginal = null;
    todoChoice = null;
    planOriginal = null;
    planInputZone = null;
    deadlineInputZone = null;
    extraPlans = []; completionEditor = null; completionInputZone = null;
    $("todo-extra-plans").replaceChildren();
    planChoices.clear();
    $("todo-dialog").close();
    $("todo-form").reset();
  }
  function conflict(e, item) {
    if (e.code === "version_conflict" && todoEdit && item.path.startsWith("/todos/"))
      $("reload-todo").hidden = false;
  }
  function mount() {
    const captureEndpoint = (editor) => ({ value: editor.input.value, original: editor.original,
      choice: editor.choice, select: choiceState(editor.select) });
    const restoreEndpoint = (editor, value) => {
      editor.input.value = value.value; editor.original = value.original; editor.choice = value.choice;
      restoreChoice(editor.select, value.select);
    };
    io.drafts.register("todo", {
      label: (record) => "待办 · " + (record.form.values["todo-title"] || "未命名"),
      capture: () => !$("todo-dialog").open ? null : ({ id: draftId, entityId: todoEdit?.id || createId,
        createId, snapshot: todoEdit, form: { values: fieldValues(draftFields), completed: $("todo-completed").checked,
          links: checkedLinks("todo-project-links"), todoOriginal, todoChoice, deadlineInputZone,
          deadlineChoice: choiceState($("todo-choice")), planOriginal, planInputZone, planChoices: [...planChoices],
          startChoice: choiceState($("plan-start-choice")), endChoice: choiceState($("plan-end-choice")),
          completion: captureEndpoint(completionEditor), completionInputZone,
          extraPlans: extraPlans.map((extra) => ({ zone: extra.zone.value, inputZone: extra.inputZone,
            start: captureEndpoint(extra.start), end: captureEndpoint(extra.end) })) } }),
      restore: (record) => {
        openTodoForm(record.snapshot); draftId = record.id; createId = record.createId;
        const form = record.form; restoreFields(draftFields, form.values); $("todo-completed").checked = form.completed;
        restoreLinks("todo-project-links", form.links); todoOriginal = form.todoOriginal; todoChoice = form.todoChoice;
        deadlineInputZone = form.deadlineInputZone; restoreChoice($("todo-choice"), form.deadlineChoice);
        planOriginal = form.planOriginal; planInputZone = form.planInputZone; planChoices.clear();
        for (const [key, value] of form.planChoices) planChoices.set(key, value);
        restoreChoice($("plan-start-choice"), form.startChoice); restoreChoice($("plan-end-choice"), form.endChoice);
        restoreEndpoint(completionEditor, form.completion); completionInputZone = form.completionInputZone;
        extraPlans = []; $("todo-extra-plans").replaceChildren();
        for (const saved of form.extraPlans) {
          addExtraPlan(null, false); const extra = extraPlans.at(-1);
          extra.zone.value = saved.zone; extra.inputZone = saved.inputZone;
          restoreEndpoint(extra.start, saved.start); restoreEndpoint(extra.end, saved.end);
        }
        todoKindChanged(); planKindChanged(); completionChanged(); relationNavigation(); extraPlanLabels(); io.lock();
      },
    });
    bindDraftForm(io, "todo-form", "todo");
    on("new-todo", "click", () => newTask());
    on("todo-parent","change",relationNavigation);on("todo-primary-project","change",relationNavigation);
    on("open-parent-todo","click",()=>openTodo($("todo-parent").value));
    on("open-primary-project","click",()=>{io.drafts.autoSave("todo");$("todo-dialog").close();projects.select($("todo-primary-project").value);});
    on("new-subtask","click",()=>newTask({parent_id:todoEdit.id}));
    on("open-todo-source", "click", () => {
      const id = todoEdit?.source?.series_id;
      if (!id) return;
      io.drafts.autoSave("todo");
      $("todo-dialog").close(); return getRepeats().open(id);
    });
    on("skip-todo", "click", async () => {
      if (!todoEdit?.source || todoEdit.completed) return;
      const own = io.session;
      await io.commit("/todos/" + todoEdit.id + "/skip", "PUT", {
        request_id: uid(), base_version: todoEdit.version, skipped: !todoEdit.skipped,
      }, async (result) => {
        const refreshed = await io.refresh(); if (own === io.session) openTodoForm(result.todo);
        return refreshed;
      });
    });
    on("todo-project-search","input",()=>{const q=$("todo-project-search").value.toLocaleLowerCase();for(const label of $("todo-project-links").querySelectorAll("label"))label.hidden=!label.textContent.toLocaleLowerCase().includes(q);});
    on("todo-form", "submit", saveTodo);
    on("todo-kind", "change", todoKindChanged);
    on("todo-plan-kind", "change", planKindChanged);
    on("add-todo-plan", "click", () => { addExtraPlan(); io.drafts.autoSave("todo"); });
    on("remove-first-todo-plan", "click", () => { removeFirstPlan(); io.drafts.autoSave("todo"); });
    on("todo-completed", "change", () => completionChanged(true));
    on("todo-completed-zone", "change", completionZoneChanged);
    on("todo-plan-zone", "change", planZoneChanged);
    for (const which of ["start", "end"])
      on("todo-plan-" + which, "input", () => {
        if (planOriginal) planOriginal[which] = null;
        clearPlanChoice(which);
      });
    on("todo-zone", "change", deadlineZoneChanged);
    on("todo-local", "input", () => {
      todoOriginal = null;
      todoChoice = null;
      $("todo-choice").hidden = true;
      $("todo-choice").replaceChildren();
    });
    on("retry-todo", "click", io.sendPending);
    on("reload-todo", "click", () => openTodo(todoEdit.id));
    for (const id of ["close-todo", "cancel-todo"])
      on(id, "click", () => {
        io.drafts.autoSave("todo");
        io.editSerial++;
        $("todo-dialog").close();
      });
    on("delete-todo", "click", async () => {
      if (!todoEdit) return;
      if (!todoDeleteArmed) {
        todoDeleteArmed = true;
        $("delete-todo").textContent = "确认永久删除";
        return;
      }
      await io.commit(
        "/todos/" + todoEdit.id,
        "DELETE",
        { request_id: uid(), base_version: todoEdit.version },
        async () => {
          $("todo-dialog").close();
          return io.refresh();
        },
      );
    });
    $("todo-dialog").addEventListener("cancel", () => {
      io.drafts.autoSave("todo");
      io.editSerial++;
    });
  }
  function readRelations(){
    const r={parent_id:$("todo-parent").value||null,primary_project_id:$("todo-primary-project").value||null,project_ids:[...$("todo-project-links").querySelectorAll("input:checked")].map(n=>n.value).sort()};
    return !r.parent_id&&!r.primary_project_id&&!r.project_ids.length?null:r;
  }
  function relationNavigation(){
    $("open-parent-todo").hidden=!$("todo-parent").value;
    $("open-primary-project").hidden=!$("todo-primary-project").value;
  }
  function newTask(defaults={}){
    if(!io.session||io.session.baseline||io.pending||io.busy||io.preparing||io.loading)return;
    openTodoForm(null,defaults);
  }
  return {
    newTask,
    open: openTodo,
    day: todoDay,
    button: todoButton,
    planButton,
    render: renderTodos,
    lock,
    reset,
    conflict,
    mount,
  };
}
