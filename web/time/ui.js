import { $, bindErrors } from "/assets/shared/dom.js";
class ApiFailure extends Error {
  constructor(code, status = 0) {
    super(code);
    this.code = code;
    this.status = status;
  }
}
const messages = {
  project_has_children:"此项目／时期仍有子级，请先移动子级或解除父级关系，再删除。",
  project_has_tasks:"此项目／时期仍被任务引用，请先解除主要归属和关联，再删除。",
  todo_has_children:"此任务仍有子任务，请先移动子任务或解除父子关系，再删除。",
  project_cycle:"项目层次不能自引用或形成循环，请另选父级。",
  todo_cycle:"任务层次不能自引用或形成循环，请另选父任务。",
  project_parent_not_found:"父级不存在或已删除，请刷新后重新选择。",
  todo_parent_not_found:"父任务不存在或已删除，请刷新后重新选择。",
  project_not_found:"引用的项目／时期不存在或已删除，请刷新后重新选择。",
  project_deleted:"项目／时期已永久删除，不能恢复原 ID。",
  invalid_project_dates:"结束日期不能早于开始日期。",
  invalid_project_text:"名称不能为空且最多 1024 UTF-8 字节；描述最多 8192 字节，不能包含 NUL。",
  invalid_todo_relations:"父任务、主要归属或关联无效；最多关联 100 个项目／时期。",
  duplicate_project_link:"关联项目／时期不能重复。",
  project_query_limit:"项目／时期超过 10000 项，未返回不完整清单。",

  todo_query_limit: "待办结果超过 10000 项，未返回部分清单。请按完成状态或截止分类缩小结果。",
  calendar_query_limit:
    "日历事件、待办计划与待办截止合计超过 10000 项，未返回部分结果。请缩小日期范围。",
  time_zone_required: "计划和截止分类需要明确的 IANA 显示时区。",
  series_deleted: "整个系列已删除，请刷新日历；旧请求不能恢复它。",
  series_not_found: "系列不存在或已删除，请刷新日历。",
  instance_not_found: "这个发生位置不存在或已取消，请刷新日历。",
  instance_cancelled: "这一次已取消，不能直接修改；可从重复系列管理恢复原安排。",
  exception_not_found: "该位置没有例外可恢复；另一终端可能已经恢复。请载入最新系列与例外。",
  invalid_keyword: "关键词最多 256 UTF-8 字节，不能包含 NUL。",
  invalid_categories: "日历类别无效或重复。",
  invalid_series_cursor: "系列列表游标无效，请重新查找。",
  invalid_series_page_limit: "系列列表每页须为 1–100 项。",
  series_schedule_locked:
    "已有单次例外，整组只能改标题、描述和地点；规则与时间不能变更。所有单次状态仍保留。",
  invalid_recurrence_interval: "新建或修改后的重复间隔必须为 1–11 的整数。已有历史间隔可以原样保留。",
  invalid_recurrence_weekdays: "每周至少选择一个发生日；其他频率不接受星期组合。",
  recurrence_start_weekday_required: "每周发生日必须包含起始日期的星期。",
  invalid_recurrence_count: "总次数必须为 1–1000000 的整数，包含起始实例。",
  invalid_recurrence_until: "结束日期不能早于系列起始本地日期。",
  invalid_recurrence_duration: "重复事件持续时间须大于 0 且不超过 366 天。",
  recurrence_query_limit:
    "查询超过 1000 个活系列、10000 个结果或 50000 个展开位置的上限。未返回不完整结果；请缩小范围或减少活系列。",
  recurrence_exception_limit: "系列单次状态已达 256 条或总数据 256 KiB 上限，未保存。",
  recurrence_out_of_range: "重复实例超出公历 0001–9999 年的可表示范围，请调整查询或系列。",
  unauthorized: "登录已失效或接入已撤销，请重新粘贴访问密钥。未确认操作仍保留。",
  sync_generation_mismatch:
    "服务历史已变化。请登录后明确重新接入此页面并重建基线；旧上下文和未确认操作会保留供核对。",
  sync_protocol_upgrade_required: "页面与服务同步协议不兼容。请重新加载最新页面后连接。",
  baseline_required: "需要先重建恢复基线，再保存修改。",
  version_conflict: "另一终端已修改。双方候选已保留，请到“并发修改待确认”比较后手动决定。",
  event_deleted: "事件已被删除，当前输入不能恢复该 ID。需要新建其他事件。",
  todo_deleted: "待办已被删除，请刷新清单。",
  event_not_found: "事件不存在或已删除，请刷新日历。",
  idempotency_key_reused: "请求标识已被用于不同内容，请重新打开表单。",
  invalid_event_title: "标题不能为空或纯空白，且最多 1024 UTF-8 字节。",
  invalid_event_text: "描述最多 8192、地点最多 1024 UTF-8 字节，不能包含 NUL。",
  invalid_plan_interval: "计划结束必须按实际 UTC 时间晚于开始。",
  invalid_todo_plans: "每项任务最多 32 个执行时段；有额外时段时必须保留第一个时段。",
  invalid_completion_time: "完成时间须为有效时间点；未完成任务不能设置完成时间。",
  todo_series_rule_locked: "系列已存在独立记录或已结束，起始日期与重复规则不能更改。请载入最新系列；需要新规则时另建系列。",
  todo_series_deleted: "重复待办系列已删除；已建立的任务仍可独立查看和编辑。",
  todo_series_not_found: "重复待办系列不存在或已删除；已建立的任务不会被连带删除。",
  todo_occurrence_not_found: "此日期不再属于当前系列，请刷新日历后重新选择。",
  occurrence_already_materialized: "这一次已被其他操作建立，请刷新日历并打开已有任务。",
  todo_skipped: "这一次已跳过，请先恢复为未完成，再记录完成。",
  todo_already_completed: "这一次已完成；如需跳过，请先明确取消完成并保存。",
  todo_not_recurring: "只有重复待办的独立实例可以跳过或恢复。",
  todo_series_already_ended: "此系列已经结束，不能重新开始；请另建系列。",
  invalid_todo_series_title: "重复待办标题不能为空、纯空白或超过 1024 UTF-8 字节。",
  todo_series_query_limit: "重复待办查询超过允许范围，未返回不完整结果；请缩小日期范围或减少活系列。",
  use_todo_series_end: "结束日期须通过专用结束操作修改。",
  todo_occurrence_identity_taken: "该发生项的身份无法核对，未覆盖已有任务。请刷新并检查同步状态。",
  invalid_event_interval: "结束必须晚于开始。全天结束日期不能早于开始日期。",
  invalid_date: "日期无效，请检查年月日。",
  invalid_instant: "时间必须是带明确偏移的有效时间点。",
  invalid_local_time: "本地时间无效，请重新填写。",
  nonexistent_local_time: "该本地时间处于夏令时缺口，并不存在。请另选时间。",
  unknown_time_zone: "未知 IANA 时区，请检查时区名称。",
  invalid_date_range: "查询范围必须为 1–366 天，并使用有效日期。",
  ambiguous_range_boundary: "此时区的查询边界午夜不存在或有歧义。请切换显示时区或调整查询范围。",
  invalid_todo_mutation: "待办标题不能为空、纯空白或超过 1024 UTF-8 字节。",
  internal_error: "服务保存失败。请用原请求重试，以确认结果。",
  invalid_json: "输入字段或类型无效，或者请求超过 32 KiB。",
  invalid_query: "日期范围或查询参数无效。",
  network: "连接失败，保存结果可能尚未确认。请检查服务并重试。",
  offline_unavailable: "此操作需要联网。表单可保留为本地草稿，联网后打开核对再提交。",
  offline_cache_miss: "此查询尚无离线副本。请回到已查看的日期或筛选，或联网后加载。",
  offline_save_draft: "当前离线，请保存为本机草稿，联网后打开核对再提交。",
  offline_pending_requires_connection: "上次提交结果未知，请先重新连接并核对会话，再重试原请求。",
  invalid_response: "服务器响应无法核对；未使用离线副本替代。请恢复连接后重试。",
  invalid_write_receipt: "服务回执无法核对。请按原请求重试。",
  unsafe_number: "服务器版本或序号超出浏览器的精确整数范围，请使用支持完整整数的终端。",
  cancelled: "连接已结束。",
};
function message(e) {
  return messages[e.code] || e.message || "操作失败，请重试。";
}
function notice(text, error = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
}
function showError(e) {
  if (e.code === "cancelled") return;
  notice(message(e), true);
  if ($("event-dialog").open) $("form-error").textContent = message(e);
  if ($("todo-dialog").open) $("todo-error").textContent = message(e);
  if ($("project-dialog").open) $("project-error").textContent = message(e);
  if ($("series-dialog").open) $("series-error").textContent = message(e);
  if ($("todo-repeat-dialog").open) $("todo-repeat-error").textContent = message(e);
  if ($("todo-occurrence-dialog").open) $("todo-occurrence-error").textContent = message(e);
}

function safeInteger(value) {
  if (!Number.isSafeInteger(value) || value < 0) throw new ApiFailure("unsafe_number");
}

const on = bindErrors(showError);
function restoreScheduleFocus(trigger, fallback) {
  const key = trigger?.dataset.scheduleFocus;
  const target = trigger?.isConnected ? trigger : key
    ? document.querySelector(`[data-schedule-focus="${CSS.escape(key)}"]`) : null;
  const usable = (element) => element && !element.disabled && !element.closest("[hidden], dialog:not([open])");
  if (usable(target)) target.focus();
  else if (usable(fallback)) fallback.focus();
}
export { ApiFailure, safeInteger, messages, message, notice, showError, on, restoreScheduleFocus };
