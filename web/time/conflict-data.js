// Schedule-specific conflict candidates; no DOM or request coordination.
export const labels = {
  relations: "父任务与项目关系",
  parent_id: "父级",
  primary_project_id: "主要归属",
  project_ids: "关联项目／时期",
  title: "标题",
  description: "描述",
  location: "地点",
  time: "事件时间",
  at: "发生时间",
  date: "日期",
  start_at: "开始",
  end_at: "结束",
  time_zone: "时区",
  start_date: "开始日期",
  end_date: "结束日期",
  completed: "已完成",
  completed_at: "完成时间",
  extra_plans: "其他执行时段",
  deadline: "截止",
  plan: "第一个执行时段",
  position: "重复位置",
  cancelled: "已取消",
  rule: "重复规则",
  exceptions: "单次例外",
  event: "默认事件",
  source: "重复待办来源",
  nominal_date: "原定日期",
  series_version: "来源系列版本",
  skipped: "已跳过",
  ended_on: "系列结束日期",
};

const entityKeys = {
  todo: "todo_id",
  event: "event_id",
  series: "series_id",
  todo_series: "todo_series_id",
  project: "project_id",
};
const fieldGroups = {
  todo: [
    ["标题", ["title"]],
    ["完成状态与时间", ["completed", "completed_at"]],
    ["跳过状态", ["skipped"]],
    ["截止信息", ["deadline"]],
    ["全部执行时段", ["plan", "extra_plans"]],
    ["父任务与项目关系", ["relations"]],
  ],
  event: [
    ["标题", ["title"]],
    ["描述", ["description"]],
    ["地点", ["location"]],
    ["事件时间与时区", ["time"]],
  ],
};

function todoDetails(todo) {
  return {
    type: todo.source ? "set_recurring_details" : "set_scheduled_details", title: todo.title, completed: todo.completed,
    ...(todo.source ? {skipped:Boolean(todo.skipped)} : {}),
    completed_at: todo.completed_at ?? null, extra_plans: todo.extra_plans ?? [],
    deadline: todo.deadline ?? null, plan: todo.plan ?? null, relations:todo.relations ?? null,
  };
}

export function canRecreate({ entity_type: kind, local }) {
  return !(kind === "todo" && local.source)
    && !(kind === "todo_series" && local.data?.ended_on)
    && !(kind === "series" && local.data?.exceptions?.length);
}

export function candidateCommand(command, { entity_type: kind, local }, action, newId) {
  if (action === "recreate") {
    command[entityKeys[kind]] = newId;
    if (kind === "todo") {
      command.operation = { ...todoDetails(local), type: "create_scheduled" };
    } else if (["event", "series", "project", "todo_series"].includes(kind)) {
      command.operation.type = "create";
    }
  } else if (!local.deleted && !local.candidate_kind) {
    if (kind === "todo" && command.operation.type !== "set_skipped") command.operation = todoDetails(local);
    if (["event", "series", "project", "todo_series"].includes(kind) && command.operation.type === "create")
      command.operation.type = "replace";
  }
  return command;
}

export function manualFields({ entity_type: kind, local, current, command }) {
  if (command?.operation?.type === "set_skipped") return null;
  const groups = fieldGroups[kind];
  if (!groups) return null;
  return {
    groups,
    left: kind === "todo" ? local : local.data,
    right: kind === "todo" ? current : current.data,
  };
}

export function mergedOperation(data, kind) {
  return kind === "todo" ? todoDetails(data) : { type: kind === "event" ? "replace" : "put", data };
}

export const entityTypes = ["todo", "event", "series", "todo_series", "project"];
export const note = "待办按完整候选提交。系列仍按原操作处理关联。需要组合内容时，请逐项明确选择或通过正式编辑另作决定。";
export const recreateNote = "重复待办来源、已结束系列、系列例外或复杂操作须按正常业务入口另建并逐项核对。原候选仍可查看。";

export function extraComparison(conflict, { openTodo, comparison, run, detail, node }) {
  if (!Object.hasOwn(conflict, "occurrence_local")) return;
  detail.append(
    node("h4", "这一次待办的候选与实际记录"),
    node("p", "下表对比拟建立的任务、冲突时已有的任务和现在的任务。系列操作不会覆盖实际任务；请先核对，再打开实际任务按其版本处理。"),
    comparison({ base: null, local: conflict.occurrence_local, remote: conflict.occurrence_remote, current: conflict.occurrence_current }),
  );
  if (conflict.occurrence_current && !conflict.occurrence_current.deleted && openTodo) {
    const open = node("button", "打开这次实际任务");
    open.onclick = () => run(() => openTodo(conflict.occurrence_current.id));
    detail.append(open);
  }
}
