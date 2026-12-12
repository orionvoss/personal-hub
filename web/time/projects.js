import { $, node } from "/assets/shared/dom.js";
import { on, showError, safeInteger, ApiFailure, restoreScheduleFocus } from "./ui.js";
import { validateProject, validateTodo } from "./snapshot.js";
import { fieldValues, restoreFields, bindDraftForm } from "./drafts.js";
import { readPreference, writePreference } from "/assets/shared/preferences.js";
import { revealPanel } from "/assets/shared/shell.js";
const uid = () => crypto.randomUUID();
export function createProjects({ io, getTodos }) {
  let projects = [],
    tasks = [],
    selected = null,
    editing = null,
    armed = false;
  let draftId = null,
    createId = null;
  let projectById = new Map(),
    taskById = new Map();
  let restoreSelection = true;
  let loading = null;
  let dialogTrigger = null;
  let returnToTask = null;
  const draftFields = [
    "project-title",
    "project-kind",
    "project-description",
    "project-start",
    "project-end",
    "project-parent",
  ];
  function latest(kind, id, loaded) {
    const synced = io.session?.state.get(kind + ":" + id);
    return (synced?.version ?? 0) > (loaded?.version ?? 0) ? synced : loaded;
  }
  const title = (id) => latest("project", id, projectById.get(id))?.data?.title || id;
  const taskTitle = (id) => latest("todo", id, taskById.get(id))?.title || id;
  const busy = () => !io.session || io.pending || io.busy || io.preparing || io.loading;
  async function loadFor(own) {
    let p, t;
    if (own.offline && !own.syncIncomplete) {
      const values = [...own.state.entries()]
        .filter(([key, snapshot]) => !snapshot.deleted && (key.startsWith("project:") || key.startsWith("todo:")))
        .sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
      p = { projects: values.filter(([key]) => key.startsWith("project:")).map(([, snapshot]) => snapshot) };
      t = { todos: values.filter(([key]) => key.startsWith("todo:")).map(([, snapshot]) => snapshot) };
    } else {
      [p, t] = await Promise.all([io.api("/projects"), io.api("/todos")]);
    }
    if (own !== io.session) return;
    p.projects.forEach((p) => validateProject(p, safeInteger, (c) => new ApiFailure(c)));
    t.todos.forEach((t) => validateTodo(t, safeInteger, (c) => new ApiFailure(c)));
    projects = p.projects;
    tasks = t.todos;
    // These indexes follow the current arrays and are cleared with them on reset.
    projectById = new Map(projects.map((project) => [project.id, project]));
    taskById = new Map(tasks.map((task) => [task.id, task]));
    if (restoreSelection) {
      const saved = readPreference("time-project", null);
      selected = typeof saved === "string" ? saved : null;
      restoreSelection = false;
    }
    if (selected && !projectById.has(selected)) {
      selected = null;
      writePreference("time-project", null);
    }
    render();
  }
  function load() {
    const own = io.session;
    if (!own) return Promise.resolve();
    if (loading?.own === own) return loading.promise;
    const pending = { own, promise: loadFor(own).finally(() => {
      if (loading === pending) loading = null;
    }) };
    loading = pending;
    return pending.promise;
  }
  function loadVisible() {
    if (io.session?.generation && !io.session.syncing && !$("projects-panel").hidden)
      void load().catch(showError);
  }
  function options(select, items, current, none) {
    select.replaceChildren(new Option(none, ""));
    for (const [id, label] of items) select.append(new Option(label, id));
    if (current && !items.some(([id]) => id === current))
      select.append(new Option(current, current));
    select.value = current || "";
  }
  function projectOptions(select, current, exclude) {
    options(
      select,
      projects
        .filter((p) => p.id !== exclude)
        .map((p) => [
          p.id,
          p.data.title +
            " · " +
            (p.data.kind === "period" ? "时期" : "项目") +
            (p.data.parent_id ? " / " + title(p.data.parent_id) : ""),
        ]),
      current,
      "无",
    );
  }
  function taskOptions(select, current, exclude) {
    options(
      select,
      tasks
        .filter((t) => t.id !== exclude)
        .map((t) => [
          t.id,
          t.title + (t.relations?.parent_id ? " / " + taskTitle(t.relations.parent_id) : ""),
        ]),
      current,
      "无父任务",
    );
  }
  function button(label, action, write = false) {
    const b = node("button", label);
    b.type = "button";
    if (write) b.dataset.write = "";
    b.onclick = () => Promise.resolve().then(() => action(b)).catch(showError);
    return b;
  }
  const selectedRow = () => $("project-list").querySelector('[aria-pressed="true"]');
  function select(id, backToTask = null) {
    if (!projectById.has(id)) return;
    selected = id;
    returnToTask = backToTask;
    writePreference("time-project", id);
    render();
    revealPanel("projects-panel");
    $("project-detail-title")?.focus();
  }
  function render() {
    const list = $("project-list");
    const detail = $("project-detail");
    const active = document.activeElement;
    const focused = (list.contains(active) || detail.contains(active)) && active.dataset.scheduleFocus
      ? active : null;
    list.replaceChildren();
    const children = new Map();
    for (const p of projects) {
      const parent = p.data.parent_id || "";
      if (!children.has(parent)) children.set(parent, []);
      children.get(parent).push(p);
    }
    const stack = (children.get("") || [])
      .slice()
      .reverse()
      .map((p) => [p, 0]);
    while (stack.length) {
      const [p, depth] = stack.pop();
      const b = button(
        (depth ? "↳ " : "") + (p.data.kind === "period" ? "时期 · " : "项目 · ") + p.data.title,
        () => select(p.id),
      );
      b.className = "project-row";
      b.style.setProperty("--project-depth", Math.min(depth, 5));
      b.dataset.scheduleFocus = "project-" + p.id;
      b.setAttribute("aria-pressed", String(selected === p.id));
      b.setAttribute(
        "aria-label",
        p.data.title +
          "，第 " +
          (depth + 1) +
          " 层" +
          (p.data.parent_id ? "，父级 " + title(p.data.parent_id) : ""),
      );
      list.append(b);
      for (const child of (children.get(p.id) || []).slice().reverse())
        stack.push([child, depth + 1]);
    }
    if (!projects.length)
      list.append(node("p", io.session ? "还没有项目／时期。" : "登录后查看项目／时期。", "empty"));
    detail.replaceChildren();
    const p = projects.find((p) => p.id === selected);
    if (!p) {
      detail.append(node("p", "选择一个项目或时期，查看任务。", "empty"));
      return;
    }
    const heading = node("h3", p.data.title);
    heading.id = "project-detail-title";
    heading.dataset.scheduleFocus = "project-heading-" + p.id;
    heading.tabIndex = -1;
    const back = button("‹ 返回项目／时期列表", () => selectedRow()?.focus());
    back.className = "project-list-return";
    detail.append(heading);
    if (returnToTask) {
      const returnButton = button("‹ 返回任务", () => {
        returnToTask?.();
        returnToTask = null;
        returnButton.remove();
      });
      returnButton.className = "project-task-return";
      detail.append(returnButton);
    }
    detail.append(
      back,
      node(
        "p",
        (p.data.start_date || "未设开始") + " — " + (p.data.end_date || "未设结束"),
        "muted",
      ),
    );
    if (p.data.parent_id)
      detail.append(button("父级：" + title(p.data.parent_id), () => select(p.data.parent_id, returnToTask)));
    if (p.data.description) detail.append(node("p", p.data.description));
    const actions = node("div", undefined, "project-actions");
    for (const [label, key, action] of [
      ["编辑／移动", "edit", (trigger) => open(p.id, trigger)],
      ["新建下级", "child", (trigger) => newProject(p.id, trigger)],
      ["在此新建任务", "task", (trigger) => getTodos().newTask({ primary_project_id: p.id }, trigger)],
    ]) {
      const control = button(label, action, true);
      control.dataset.scheduleFocus = "project-action-" + key + "-" + p.id;
      actions.append(control);
    }
    detail.append(actions);
    const linked = tasks.filter(
      (t) => t.relations?.primary_project_id === p.id || t.relations?.project_ids.includes(p.id),
    );
    detail.append(node("h4", "直接归属与关联 · " + linked.length + " 项"));
    for (const t of linked) {
      const b = button(
        (t.source ? "↻ " : "") +
          (t.skipped ? "↷ 已跳过 · " : t.completed ? "☑ " : "☐ ") +
          t.title +
          " · " +
          (t.relations.primary_project_id === p.id ? "主要归属" : "关联"),
        (trigger) => getTodos().open(t.id, trigger),
      );
      b.className = "project-row";
      b.dataset.scheduleFocus = "project-task-" + t.id;
      const row = node("div", undefined, "todo-row");
      b.classList.add("todo-open");
      row.append(b);
      const complete = getTodos().completionButton(t);
      if (complete) row.append(complete);
      detail.append(row);
    }
    if (!linked.length) detail.append(node("p", "暂无直接归属或关联的任务。", "empty"));
    io.lock();
    if (focused) restoreScheduleFocus(focused, selectedRow());
  }
  function form(p = null, parent = null) {
    io.drafts.autoSave("project");
    if (!$("project-dialog").open && !dialogTrigger) dialogTrigger = document.activeElement;
    createId = "p-" + uid();
    draftId = "project:" + uid();
    io.editSerial++;
    editing = p;
    armed = false;
    $("project-form").reset();
    $("project-dialog-title").textContent = p ? "项目／时期详情与编辑" : "新建项目／时期";
    $("project-version").textContent = p ? "服务器版本 " + p.version : "日期、父级和描述一起保存";
    $("project-title").value = p?.data.title || "";
    $("project-kind").value = p?.data.kind || "project";
    $("project-description").value = p?.data.description || "";
    $("project-start").value = p?.data.start_date || "";
    $("project-end").value = p?.data.end_date || "";
    projectOptions($("project-parent"), p?.data.parent_id || parent, p?.id);
    $("project-error").textContent = "";
    $("reload-project").hidden = true;
    $("delete-project").hidden = !p;
    $("delete-project").textContent = "删除项目／时期";
    io.lock();
    if (!$("project-dialog").open) $("project-dialog").showModal();
    $("project-title").focus();
    io.drafts.begin("project");
  }
  async function open(id, trigger = document.activeElement) {
    if (busy()) return;
    const own = io.session,
      ticket = ++io.editSerial;
    io.preparing = true;
    io.lock();
    try {
      const [{ project }] = await Promise.all([io.api("/projects/" + id), load()]);
      validateProject(project, safeInteger, (c) => new ApiFailure(c));
      if (own === io.session && ticket === io.editSerial) {
        io.preparing = false;
        if (!$("project-dialog").open) dialogTrigger = trigger;
        form(project);
      }
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  async function newProject(parent = null, trigger = document.activeElement) {
    if (busy()) return;
    const own = io.session, ticket = ++io.editSerial;
    io.preparing = true;
    io.lock();
    try {
      await load();
      if (own === io.session && ticket === io.editSerial) {
        dialogTrigger = trigger;
        form(null, parent);
      }
    } finally {
      if (own === io.session) { io.preparing = false; io.lock(); }
    }
  }
  async function save(e) {
    e.preventDefault();
    if (busy()) return;
    if (await io.saveOfflineDraft("project", () => $("project-dialog").close())) return;
    const data = {
      kind: $("project-kind").value,
      title: $("project-title").value,
      description: $("project-description").value || null,
      start_date: $("project-start").value || null,
      end_date: $("project-end").value || null,
      parent_id: $("project-parent").value || null,
    };
    const body = { request_id: uid(), base_version: editing?.version || 0, data };
    if (!editing) body.id = createId;
    const own = io.session,
      ticket = io.editSerial,
      path = editing ? "/projects/" + editing.id : "/projects",
      method = editing ? "PUT" : "POST";
    io.preparing = true;
    io.lock();
    try {
      const draft = await io.drafts.saveCurrent("project", { announce: false });
      if (own !== io.session || ticket !== io.editSerial || !$("project-dialog").open)
        throw new ApiFailure("cancelled");
      io.preparing = false;
      await io.commit(
        path,
        method,
        body,
        async (result, refreshViews) => {
          selected = result.project.id;
          writePreference("time-project", selected);
          $("project-dialog").close();
          return refreshViews();
        },
        { draftId: draft.id, draftRevision: draft.revision },
      );
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
  }
  function lock() {
    $("project-form")
      .querySelectorAll("input,select,textarea")
      .forEach((n) => (n.disabled = !!io.pending || io.busy || io.preparing || io.loading));
    $("retry-project").hidden = !io.writeResultUnknown();
    $("retry-project").disabled = io.busy || !io.session;
  }
  function mount() {
    document.addEventListener("personal-hub-panel-change", (event) => {
      if (event.detail.id === "projects-panel") loadVisible();
    });
    io.drafts.register("project", {
      label: (record) => "项目／时期 · " + (record.form.values["project-title"] || "未命名"),
      capture: () =>
        !$("project-dialog").open
          ? null
          : {
              id: draftId,
              entityId: editing?.id || createId,
              createId,
              snapshot: editing,
              form: { values: fieldValues(draftFields) },
            },
      restore: async (record) => {
        const own = io.session;
        await load();
        if (own !== io.session) return;
        form(record.snapshot);
        draftId = record.id;
        createId = record.createId;
        restoreFields(draftFields, record.form.values);
        io.lock();
      },
    });
    bindDraftForm(io, "project-form", "project");
    on("new-project", "click", (event) => newProject(null, event.currentTarget));
    on("project-form", "submit", save);
    for (const id of ["close-project", "cancel-project"])
      on(id, "click", () => {
        io.drafts.autoSave("project");
        io.editSerial++;
        $("project-dialog").close();
      });
    $("project-dialog").addEventListener("cancel", () => {
      io.drafts.autoSave("project");
      io.editSerial++;
    });
    $("project-dialog").addEventListener("close", () => {
      if ($("project-dialog").open || !dialogTrigger) return;
      restoreScheduleFocus(dialogTrigger, selectedRow() || $("new-project"));
      dialogTrigger = null;
    });
    on("retry-project", "click", io.sendPending);
    on("reload-project", "click", () => open(editing.id));
    on("delete-project", "click", async () => {
      if (!editing || busy()) return;
      if (!armed) {
        armed = true;
        $("delete-project").textContent = "确认永久删除";
        return;
      }
      await io.commit(
        "/projects/" + editing.id,
        "DELETE",
        { request_id: uid(), base_version: editing.version },
        async (_result, refreshViews) => {
          $("project-dialog").close();
          return refreshViews();
        },
      );
    });
  }
  return {
    load,
    loadVisible,
    render,
    lock,
    mount,
    open,
    select,
    projectOptions,
    taskOptions,
    title,
    taskTitle,
    get projects() {
      return projects;
    },
    get tasks() {
      return tasks;
    },
    reset() {
      projects = [];
      tasks = [];
      projectById.clear();
      taskById.clear();
      selected = null;
      restoreSelection = true;
      editing = null;
      dialogTrigger = null;
      returnToTask = null;
      $("project-dialog").close();
      $("project-form").reset();
      $("project-parent").replaceChildren();
      render();
    },
    conflict(error, item) {
      if (item.path.startsWith("/projects/") && error.code === "version_conflict")
        $("reload-project").hidden = false;
    },
  };
}
