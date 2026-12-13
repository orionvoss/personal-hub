import { taskRecurrence } from "../recurrence.js";
import { $, node } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";
import { ApiFailure, safeInteger, showError, on, restoreScheduleFocus } from "../ui.js";
import {
  fieldValues,
  restoreFields,
  choiceState,
  restoreChoice,
  checkedLinks,
  restoreLinks,
  bindDraftForm,
} from "../drafts.js";
import { createTodoSchedule } from "./schedule.js";

const uid = () => crypto.randomUUID();
import { validateTodo as validateTodoSnapshot } from "../snapshot.js";
const validateTodo = (todo) =>
  validateTodoSnapshot(todo, safeInteger, (code) => new ApiFailure(code));
export function createTodoEditor({ io, time, calendar, projects, getRepeats }) {
  let todoEdit = null,
    todoOriginal = null,
    todoChoice = null,
    todoDeleteArmed = false;
  let draftId = null,
    createId = null;
  let dialogTrigger = null;
  const previousTasks = [];
  const draftFields = [
    "todo-title",
    "todo-primary-project",
    "todo-parent",
    "todo-kind",
    "todo-date",
    "todo-zone",
    "todo-local",
    "todo-plan-kind",
    "todo-plan-zone",
    "todo-plan-start",
    "todo-plan-end",
    "todo-completed-zone",
    "todo-completed-at",
  ];
  const schedule = createTodoSchedule({ io, time, calendar, onPlanChange: () => repeat.render() });
  const repeat = taskRecurrence(schedule.move, () => !!todoEdit);
  function todoKindChanged() {
    const kind = $("todo-kind").value;
    $("todo-add-deadline").hidden = kind !== "none";
    $("todo-deadline").hidden = kind === "none";
    $("todo-date-fields").hidden = kind !== "date";
    $("todo-instant-fields").hidden = kind !== "instant";
    $("todo-date").required = kind === "date";
    $("todo-local").required = kind === "instant";
    repeat.render();
  }
  function openTodoForm(todo = null, defaults = {}) {
    io.drafts.autoSave("todo");
    const dialog = $("todo-dialog");
    if (!dialog.open && !dialogTrigger) dialogTrigger = document.activeElement;
    io.editSerial++;
    todoEdit = todo;
    createId = "t-" + uid();
    draftId = "todo:" + uid();
    todoOriginal = null;
    todoChoice = null;
    todoDeleteArmed = false;
    $("todo-form").reset();
    $("todo-error").textContent = "";
    $("reload-todo").hidden = true;
    $("todo-choice").hidden = true;
    $("todo-dialog-title").textContent = todo ? "任务详情与编辑" : "新建任务";
    $("todo-tabs").hidden = !!todo || !!defaults.parent_id || !!defaults.primary_project_id;
    $("todo-info").hidden = !todo;
    $("todo-input-zone").hidden = true;
    $("back-todo").hidden = !previousTasks.length;
    $("todo-advanced-details").open = !!(todo?.completed || todo?.extra_plans?.length);
    $("todo-context").hidden = !defaults.primary_project_id && !defaults.parent_id;
    $("todo-context").textContent = defaults.parent_id
      ? "新建子任务 · " + projects.taskTitle(defaults.parent_id)
      : defaults.primary_project_id ? "主要归属 · " + projects.title(defaults.primary_project_id) : "";
    $("todo-version").textContent = todo
      ? "待办 " + todo.id + " · 服务器版本 " + todo.version
      : "标题、计划与截止原子创建";
    $("todo-source").hidden = !todo?.source;
    $("todo-instance-actions").hidden = !todo?.source;
    $("todo-source").textContent = todo?.source
      ? "↻ 重复待办 · 原发生日期 " +
        todo.source.nominal_date +
        " · " +
        (todo.skipped
          ? "这一次已跳过，可恢复为未完成。"
          : "这一次独立保存；改期、完成或编辑均不改变其他次。")
      : "";
    $("skip-todo").textContent = todo?.skipped ? "恢复这一次为未完成" : "跳过这一次";
    $("todo-title").value = todo?.title || "";
    const relation = todo?.relations || {
      parent_id: null,
      primary_project_id: null,
      project_ids: [],
      ...defaults,
    };
    projects.projectOptions($("todo-primary-project"), relation.primary_project_id);
    $("todo-primary-project").options[0].textContent = "我的任务";
    projects.taskOptions($("todo-parent"), relation.parent_id, todo?.id);
    const links = $("todo-project-links");
    links.replaceChildren();
    const linkedProjects = projects.projects.slice();
    for (const id of relation.project_ids)
      if (!linkedProjects.some((p) => p.id === id))
        linkedProjects.push({ id, data: { title: id, kind: "project" } });
    for (const p of linkedProjects) {
      const label = node("label"),
        check = node("input");
      check.type = "checkbox";
      check.value = p.id;
      check.checked = relation.project_ids.includes(p.id);
      label.append(
        check,
        document.createTextNode(
          p.data.title + " · " + (p.data.kind === "period" ? "时期" : "项目"),
        ),
      );
      links.append(label);
    }
    if (!projects.projects.length)
      links.append(node("p", "暂无项目／时期，可先从日程页新建。", "muted"));
    $("todo-project-search").value = "";
    const children = $("todo-children");
    children.replaceChildren();
    if (todo) {
      const rows = projects.tasks.filter((t) => t.relations?.parent_id === todo.id);
      children.append(node("h3", "直接子任务 · " + rows.length + " 项"));
      for (const child of rows) {
        const b = node("button", (child.completed ? "☑ " : "☐ ") + child.title);
        b.type = "button";
        b.dataset.scheduleFocus = "child-" + child.id;
        b.onclick = () => openTodo(child.id, b, previousTask(b)).catch(showError);
        children.append(b);
      }
    }
    $("new-subtask").hidden = !todo;
    $("todo-relations-details").open = !!todo || !!relation.parent_id || !!relation.primary_project_id || !!relation.project_ids.length;
    relationNavigation();
    schedule.initializeCompletion(todo);
    $("delete-todo").hidden = !todo;
    $("delete-todo").textContent = "删除待办";
    const d = todo?.deadline;
    $("todo-kind").value = d?.type || "none";
    $("todo-date").value = d?.type === "date" ? d.date : calendar.selected;
    $("todo-zone").value = calendar.zone;
    $("todo-local").value =
      d?.type === "instant" ? time.localInput(d.at, calendar.zone) : calendar.selected + "T17:00:00";
    if (d?.type === "instant")
      todoOriginal = {
        local: $("todo-local").value,
        zone: calendar.zone,
        deadline: structuredClone(d),
      };
    schedule.initializePlan(todo);
    repeat.reset();
    todoKindChanged();
    schedule.kindChanged();
    io.lock();
    if (!dialog.open) dialog.showModal();
    dialog.scrollTop = 0;
    $("todo-title").focus();
    io.drafts.begin("todo");
  }
  function previousTask(trigger) {
    return {
      record: captureTodo(),
      trigger,
      advanced: $("todo-advanced-details").open,
      relations: $("todo-relations-details").open,
    };
  }
  async function openTodo(id, trigger = document.activeElement, from = null) {
    if (io.pending || io.busy || io.preparing || io.loading)
      throw new Error("请先完成或重试当前操作。");
    const own = io.session,
      ticket = ++io.editSerial;
    io.preparing = true;
    io.lock();
    try {
      const [result] = await Promise.all([io.api("/todos/" + id), projects.load()]);
      if (own !== io.session || ticket !== io.editSerial) return;
      validateTodo(result.todo);
      io.preparing = false;
      if (from) previousTasks.push(from);
      if (!$("todo-dialog").open) dialogTrigger = trigger;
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
      const rule = repeat.rule();
      const body = { request_id: uid(), base_version: todoEdit?.version || 0 };
      const title = $("todo-title").value, relations = readRelations();
      if (rule) {
        body.data = { title, relations, start_date: $("todo-plan-start-date").value, rule, ended_on: null };
      } else {
        const deadline = await todoDeadline(), plan = await schedule.plan();
        Object.assign(body, { title, relations, deadline, plan, extra_plans: await schedule.extra(plan),
          completed: $("todo-completed").checked, completed_at: await schedule.completedAt() });
      }
      if (!todoEdit) body.id = createId;
      if (own !== io.session || ticket !== io.editSerial || !$("todo-dialog").open)
        throw new ApiFailure("cancelled");
      const draft = await io.drafts.saveCurrent("todo", { announce: false });
      if (own !== io.session || ticket !== io.editSerial || !$("todo-dialog").open)
        throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(
        rule ? "/todo-series" : todoEdit ? "/todos/" + todoEdit.id + "/scheduled-details" : "/todos",
        todoEdit ? "PUT" : "POST",
        body,
        async (_result, refreshViews) => {
          $("todo-dialog").close();
          return refreshViews();
        },
        { draftId: draft.id, draftRevision: draft.revision },
      );
    } catch (error) {
      showError(error);
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  function lock() {
    $("back-todo").disabled = !!io.pending || io.busy || io.preparing || io.loading;
    $("todo-form")
      .querySelectorAll("input,select,.quick-tabs button,.quick-add,#todo-add-time,#todo-plan-expand,#todo-repeat-quick")
      .forEach((n) => {
        n.disabled = !!io.pending || io.busy || io.preparing || io.loading;
      });
    schedule.labels();
    if (todoEdit?.skipped) $("todo-completed").disabled = true;
    $("skip-todo").disabled =
      !io.session ||
      io.session.baseline ||
      !!io.pending ||
      io.busy ||
      io.preparing ||
      io.loading ||
      !!todoEdit?.completed;
    $("retry-todo").hidden = !io.writeResultUnknown();
    $("retry-todo").disabled = io.busy || !io.session;
  }
  function reset() {
    dialogTrigger = null;
    previousTasks.length = 0;
    todoEdit = null;
    todoOriginal = null;
    todoChoice = null;
    schedule.reset();
    $("todo-dialog").close();
    $("todo-form").reset();
  }
  function conflict(e, item) {
    if (e.code === "version_conflict" && todoEdit && item.path.startsWith("/todos/"))
      $("reload-todo").hidden = false;
  }
  function captureTodo() {
    if (!$("todo-dialog").open) return null;
    return {
      id: draftId,
      entityId: todoEdit?.id || createId,
      createId,
      snapshot: todoEdit,
      form: {
        values: fieldValues(draftFields),
        completed: $("todo-completed").checked,
        links: checkedLinks("todo-project-links"),
        todoOriginal,
        todoChoice,
        deadlineChoice: choiceState($("todo-choice")),
        ...schedule.capture(),
        repeat: repeat.capture(),
      },
    };
  }
  function restoreTodo(record) {
    openTodoForm(record.snapshot);
    draftId = record.id;
    createId = record.createId;
    $("todo-tabs").hidden = true;
    const form = record.form;
    restoreFields(draftFields, form.values);
    $("todo-completed").checked = form.completed;
    restoreLinks("todo-project-links", form.links);
    todoOriginal = form.todoOriginal;
    todoChoice = form.todoChoice;
    const zone = $("todo-plan-zone").value;
    $("todo-input-zone").hidden = zone === calendar.zone;
    $("todo-input-zone").textContent = "此草稿使用 " + zone;
    restoreChoice($("todo-choice"), form.deadlineChoice);
    schedule.restore(form);
    repeat.reset(form.repeat);
    $("todo-advanced-details").open = true;
    todoKindChanged();
    schedule.kindChanged();
    schedule.completionChanged();
    relationNavigation();
    schedule.labels();
    io.lock();
  }
  function returnToTask(from) {
    restoreTodo(from.record);
    $("todo-advanced-details").open = from.advanced;
    $("todo-relations-details").open = from.relations;
    restoreScheduleFocus(from.trigger, $("todo-title"));
  }
  function mount() {
    io.drafts.register("todo", {
      label: (record) => "待办 · " + (record.form.values["todo-title"] || "未命名"),
      capture: captureTodo,
      restore: async (record) => {
        const own = io.session;
        await projects.load();
        if (own !== io.session) return;
        restoreTodo(record);
      },
    });
    bindDraftForm(io, "todo-form", "todo");
    on("new-todo", "click", (event) => newTask({}, event.currentTarget));
    on("todo-parent", "change", relationNavigation);
    on("todo-primary-project", "change", relationNavigation);
    on("open-parent-todo", "click", (event) => {
      const trigger = event.currentTarget;
      return openTodo($("todo-parent").value, trigger, previousTask(trigger));
    });
    on("back-todo", "click", () => {
      const from = previousTasks.pop();
      if (from) returnToTask(from);
    });
    on("open-primary-project", "click", (event) => {
      const project = $("todo-primary-project").value;
      if (!projects.projects.some(({ id }) => id === project))
        throw new Error("此项目／时期已不可用。");
      const from = previousTask(event.currentTarget);
      const previous = previousTasks.splice(0);
      const trigger = dialogTrigger;
      const panel = document.querySelector('[data-workspace-tab][aria-selected="true"]')?.dataset.workspaceTab;
      dialogTrigger = null;
      io.drafts.autoSave("todo");
      $("todo-dialog").close();
      projects.select(project, () => {
        if (io.pending || io.busy || io.preparing || io.loading)
          throw new Error("请先完成或重试当前操作。");
        if (panel) revealPanel(panel);
        previousTasks.push(...previous);
        dialogTrigger = trigger;
        returnToTask(from);
      });
    });
    on("new-subtask", "click", (event) => {
      const trigger = event.currentTarget;
      return newTask({ parent_id: todoEdit.id }, trigger, previousTask(trigger));
    });
    on("open-todo-source", "click", () => {
      const id = todoEdit?.source?.series_id;
      if (!id) return;
      io.drafts.autoSave("todo");
      dialogTrigger = null;
      $("todo-dialog").close();
      return getRepeats().open(id);
    });
    on("skip-todo", "click", async () => {
      if (!todoEdit?.source || todoEdit.completed) return;
      const own = io.session;
      await io.commit(
        "/todos/" + todoEdit.id + "/skip",
        "PUT",
        {
          request_id: uid(),
          base_version: todoEdit.version,
          skipped: !todoEdit.skipped,
        },
        async (result, refreshViews) => {
          const refreshed = await refreshViews();
          if (own === io.session) openTodoForm(result.todo);
          return refreshed;
        },
      );
    });
    on("todo-project-search", "input", () => {
      const q = $("todo-project-search").value.toLocaleLowerCase();
      for (const label of $("todo-project-links").querySelectorAll("label"))
        label.hidden = !label.textContent.toLocaleLowerCase().includes(q);
    });
    on("todo-form", "submit", saveTodo);
    on("todo-add-deadline", "click", () => {
      const date = $("todo-plan-kind").value === "none" ? calendar.selected : $("todo-plan-start-date").value;
      $("todo-kind").value = "date";
      $("todo-date").value = date;
      todoKindChanged();
      $("todo-date").focus();
      io.drafts.autoSave("todo");
    });
    on("todo-kind", "change", () => {
      if ($("todo-kind").value === "instant" && $("todo-date").value)
        $("todo-local").value = $("todo-date").value + "T" + ($("todo-local").value.split("T")[1] || "17:00:00");
      if ($("todo-kind").value === "date" && $("todo-local").value)
        $("todo-date").value = $("todo-local").value.slice(0, 10);
      todoKindChanged();
      if ($("todo-kind").value === "none") $("todo-add-deadline").focus();
    });
    on("todo-completed", "change", repeat.render);
    schedule.mount();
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
        async (_result, refreshViews) => {
          $("todo-dialog").close();
          return refreshViews();
        },
      );
    });
    $("todo-dialog").addEventListener("cancel", () => {
      io.drafts.autoSave("todo");
      io.editSerial++;
    });
    $("todo-dialog").addEventListener("close", () => {
      if ($("todo-dialog").open) return;
      if (dialogTrigger && !$("event-dialog").open) {
        const fallback = $("todos-panel").hidden
          ? document.querySelector('[data-workspace-tab][aria-selected="true"]') : $("todo-heading");
        restoreScheduleFocus(dialogTrigger, fallback);
      }
      dialogTrigger = null;
      previousTasks.length = 0;
    });
  }
  function readRelations() {
    const r = {
      parent_id: $("todo-parent").value || null,
      primary_project_id: $("todo-primary-project").value || null,
      project_ids: [...$("todo-project-links").querySelectorAll("input:checked")]
        .map((n) => n.value)
        .sort(),
    };
    return !r.parent_id && !r.primary_project_id && !r.project_ids.length ? null : r;
  }
  function relationNavigation() {
    $("open-parent-todo").hidden = !$("todo-parent").value;
    $("open-primary-project").hidden = !$("todo-primary-project").value;
  }
  async function newTask(defaults = {}, trigger = document.activeElement, from = null) {
    if (!io.session || io.session.baseline || io.pending || io.busy || io.preparing || io.loading)
      return;
    const own = io.session, ticket = ++io.editSerial;
    io.preparing = true;
    io.lock();
    try {
      await projects.load();
      if (own === io.session && ticket === io.editSerial) {
        if (from) previousTasks.push(from);
        if (!$("todo-dialog").open) dialogTrigger = trigger;
        io.preparing = false;
        openTodoForm(null, defaults);
      }
    } finally {
      if (own === io.session) { io.preparing = false; io.lock(); }
    }
  }
  function shareable() {
    return !repeat.rule() && $("todo-plan-kind").value === "all_day" && $("todo-kind").value === "none" &&
      !$("todo-completed").checked && !readRelations() && !$("todo-extra-plans").childElementCount;
  }
  return {
    newTask,
    draftForSwitch: () => ({ id: draftId, simple: shareable() }),
    fromEvent(title, date, trigger, sourceDraft) {
      if (!sourceDraft.simple && sourceDraft.id === draftId) draftId = "todo:" + uid();
      else if (sourceDraft.simple && shareable() && (title || date !== calendar.selected)) draftId = sourceDraft.id;
      if (!$("todo-dialog").open) $("todo-dialog").showModal();
      dialogTrigger = trigger;
      $("todo-title").value = title;
      if (date && date !== $("todo-plan-start-date").value) {
        schedule.move(date);
        repeat.dateChanged();
      }
      io.drafts.autoSave("todo");
      $("todo-title").focus();
    },
    open: openTodo,
    lock,
    reset,
    conflict,
    mount,
  };
}
