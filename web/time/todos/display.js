import { localTimestamp } from "/assets/shared/preferences.js";
import { $, node } from "/assets/shared/dom.js";
import { showError, restoreScheduleFocus } from "../ui.js";

// Calendar chips and the classified task list, with explicit list commands.
export function createTodoDisplay({ io, time, calendar, projects, getRepeats, openTodo,
  completionButton, occurrenceCompletionButton }) {
  const statusLabel = (todo) =>
    (todo.source ? "↻ " : "") +
    (todo.skipped ? "↷ 已跳过" : todo.completed ? "☑ 已完成" : "☐ 待办");
  const sourceLabel = (todo) => (todo.source ? " · ↻ 重复 / " + todo.source.nominal_date : "");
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
    if (plan?.date) return "计划 " + plan.date + " 全天" + (todo.extra_plans?.length ? " · 另有 " + todo.extra_plans.length + " 个时段" : "");
    return plan
      ? "计划 " +
          time.timeLabel({ data: { time: plan } }, true) +
          " · " +
          calendar.zone +
          (todo.execution_plan
            ? " · 时段 " + (todo.plan_index + 1)
            : todo.extra_plans?.length
              ? " · 共 " + (todo.extra_plans.length + 1) + " 个时段"
              : "")
      : "未安排";
  }
  function completionLabel(todo) {
    if (!todo.completed) return "";
    return todo.completed_at
      ? " · 完成于 " +
          time.parts(todo.completed_at).date +
          " " +
          time.parts(todo.completed_at).time +
          " · " +
          calendar.zone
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
    button.addEventListener("click", () => openTodo(todo.id, button).catch(showError));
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
    button.addEventListener("click", () => openTodo(todo.id, button).catch(showError));
    return button;
  }
  function renderTodos(todos, reference, loaded, occurrences = []) {
    const list = $("todo-list");
    const focused = list.contains(document.activeElement) && document.activeElement.dataset.scheduleFocus
      ? document.activeElement : null;
    list.replaceChildren();
    if (reference && loaded)
      $("todo-reference").textContent =
        "分类依据：" +
        reference.today +
        " · " +
        reference.time_zone +
        " · 服务器 " +
        localTimestamp(reference.as_of) +
        (io.session?.offline
          ? "。离线副本，分类依据未更新。"
          : "。每分钟、返回页面或刷新更新；编辑期间保留当前依据。");
    else $("todo-reference").textContent = "连接后取得服务器分类依据。";
    todos.forEach((todo) => {
      const row = node("div", undefined, "todo-row" + (todo.completed ? " completed" : ""));
      const button = node("button", undefined, "todo-open");
      button.type = "button";
      button.dataset.scheduleFocus = "todo-" + todo.id;
      button.append(
        node("strong", statusLabel(todo) + " · " + todo.title),
        node(
          "small",
          planLabel(todo) +
            " · " +
            deadlineLabel(todo) +
            completionLabel(todo) +
            sourceLabel(todo) +
            (todo.relations?.parent_id
              ? " · 子任务 / " + projects.taskTitle(todo.relations.parent_id)
              : "") +
            (todo.relations?.primary_project_id
              ? " · 主要归属 / " + projects.title(todo.relations.primary_project_id)
              : ""),
        ),
      );
      const associations = todo.relations?.project_ids.filter((id) => id !== todo.relations.primary_project_id) || [];
      if (associations.length)
        button.append(node("small", "关联 / " + associations.map(projects.title).join("、")));
      button.addEventListener("click", () => openTodo(todo.id, button).catch(showError));
      row.append(button);
      const complete = completionButton(todo);
      if (complete) row.append(complete);
      list.append(row);
    });
    for (const occurrence of occurrences) {
      const row = node("div", undefined, "todo-row");
      row.append(getRepeats().occurrenceButton(occurrence, "list"));
      row.append(occurrenceCompletionButton(occurrence));
      list.append(row);
    }
    if (!todos.length && !occurrences.length)
      list.append(node("p", loaded ? "此筛选下没有待办。" : "登录后查看待办。", "empty"));
    if (focused) restoreScheduleFocus(focused, $("todo-heading"));
  }
  return { day: todoDay, button: todoButton, planButton, render: renderTodos };
}
