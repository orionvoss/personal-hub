import { $, node } from "/assets/shared/dom.js";
import { ApiFailure, safeInteger, showError, on } from "./ui.js";

const uid = () => crypto.randomUUID();
import { validateTodo as validateTodoSnapshot } from "./snapshot.js";
const validateTodo = (todo) =>
  validateTodoSnapshot(todo, safeInteger, (code) => new ApiFailure(code));
export function createTodos({ io, time, getCalendar, projects }) {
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
  const planChoices = new Map();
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
    return todo.plan
      ? "计划 " + time.timeLabel({ data: { time: todo.plan } }, true) + " · " + calendar.zone
      : "未安排";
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
    const state = todo.completed ? "☑ 已完成" : "☐ 未完成";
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
        time.timeLabel({ data: { time: todo.plan } }) +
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
    const state = todo.completed ? "☑ 已完成" : "☐ 待办";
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
  function renderTodos(todos, reference, loaded) {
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
        "。每分钟、返回页面或刷新更新；编辑期间保留当前依据。";
    else $("todo-reference").textContent = "连接后取得服务器分类依据。";
    todos.forEach((todo) => {
      const row = node("div", undefined, "todo-row" + (todo.completed ? " completed" : ""));
      const button = node("button", undefined, "todo-open");
      button.type = "button";
      button.append(
        node("strong", (todo.completed ? "☑ 已完成 · " : "☐ 待办 · ") + todo.title),
        node("small", planLabel(todo) + " · " + deadlineLabel(todo) + (todo.relations?.parent_id?" · 子任务 / "+projects.taskTitle(todo.relations.parent_id):"") + (todo.relations?.primary_project_id?" · 主要归属 / "+projects.title(todo.relations.primary_project_id):"") + " · 打开编辑"),
      );
      button.addEventListener("click", () => openTodo(todo.id).catch(showError));
      row.append(button);
      list.append(row);
    });
    if (!todos.length)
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
    for (const id of ["todo-plan-start", "todo-plan-end", "todo-plan-zone"]) $(id).required = timed;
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
    io.editSerial++;
    todoEdit = todo;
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
    todoKindChanged();
    planKindChanged();
    io.lock();
    if (!$("todo-dialog").open) $("todo-dialog").showModal();
    $("todo-title").focus();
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
    const own = io.session,
      ticket = io.editSerial;
    io.preparing = true;
    io.lock();
    $("todo-error").textContent = "";
    try {
      const deadline = await todoDeadline(),
        plan = await todoPlan();
      const body = {
        request_id: uid(),
        base_version: todoEdit?.version || 0,
        title: $("todo-title").value,
        deadline,
        plan,
        relations:readRelations(),
      };
      if (todoEdit) body.completed = $("todo-completed").checked;
      else body.id = "t-" + uid();
      if (own !== io.session || ticket !== io.editSerial || !$("todo-dialog").open)
        throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(
        todoEdit ? "/todos/" + todoEdit.id + "/organized-details" : "/todos",
        todoEdit ? "PUT" : "POST",
        body,
        async () => {
          $("todo-dialog").close();
          return io.refresh();
        },
      );
    } catch (error) {
      showError(error);
    } finally {
      io.preparing = false;
      io.lock();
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
    $("todo-completed").disabled =
      !todoEdit || !!io.pending || io.busy || io.preparing || io.loading;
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
    planChoices.clear();
    $("todo-dialog").close();
    $("todo-form").reset();
  }
  function conflict(e, item) {
    if (e.code === "version_conflict" && todoEdit && item.path.startsWith("/todos/"))
      $("reload-todo").hidden = false;
  }
  function mount() {
    on("new-todo", "click", () => newTask());
    on("todo-parent","change",relationNavigation);on("todo-primary-project","change",relationNavigation);
    on("open-parent-todo","click",()=>openTodo($("todo-parent").value));
    on("open-primary-project","click",()=>{$("todo-dialog").close();projects.select($("todo-primary-project").value);});
    on("new-subtask","click",()=>newTask({parent_id:todoEdit.id}));
    on("todo-project-search","input",()=>{const q=$("todo-project-search").value.toLocaleLowerCase();for(const label of $("todo-project-links").querySelectorAll("label"))label.hidden=!label.textContent.toLocaleLowerCase().includes(q);});
    on("todo-form", "submit", saveTodo);
    on("todo-kind", "change", todoKindChanged);
    on("todo-plan-kind", "change", planKindChanged);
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
