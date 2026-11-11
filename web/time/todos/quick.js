import { node } from "/assets/shared/dom.js";
import { showError } from "../ui.js";

// List actions use the exact version the person saw. Never update a snapshot
// optimistically or manufacture a fresh request after an uncertain result.
export function createQuickTodoActions(io) {
  const blocked = () => !io.session || io.session.offline || io.session.baseline ||
    io.session.syncing || io.accessing || io.pending || io.busy || io.preparing || io.loading;

  function actionButton(label, title, action) {
    const button = node("button", label, "todo-quick-action");
    button.type = "button";
    button.dataset.write = "";
    button.dataset.todoQuick = "";
    button.setAttribute("aria-label", label + "：" + title);
    button.title = "联网后直接保存；计划、截止与子任务保持独立";
    button.disabled = !!blocked();
    button.addEventListener("click", () => {
      if (!blocked()) Promise.resolve(action()).catch(showError);
    });
    return button;
  }

  function completionButton(todo) {
    if (todo.skipped) return null;
    return actionButton(todo.completed ? "取消完成" : "完成", todo.title, () =>
      io.commit("/todos/" + todo.id + "/scheduled-details", "PUT", {
        request_id: crypto.randomUUID(), base_version: todo.version,
        title: todo.title, deadline: structuredClone(todo.deadline ?? null),
        plan: structuredClone(todo.plan ?? null), extra_plans: structuredClone(todo.extra_plans || []),
        relations: structuredClone(todo.relations ?? null),
        completed: !todo.completed,
        completed_at: todo.completed ? null : new Date().toISOString(),
      }, () => io.refresh()));
  }

  function occurrenceCompletionButton(item) {
    return actionButton("完成这一次", item.title + " · " + item.nominal_date, () =>
      io.commit("/todo-series/" + item.series_id + "/occurrences/" + item.nominal_date + "/materialize", "POST", {
        request_id: crypto.randomUUID(), series_version: item.series_version,
        action: "complete", completed_at: new Date().toISOString(),
      }, () => io.refresh()));
  }

  function lockQuickActions() {
    document.querySelectorAll("[data-todo-quick]").forEach((button) => {
      button.disabled = !!blocked();
    });
  }
  return { completionButton, occurrenceCompletionButton, lockQuickActions };
}
