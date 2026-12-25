import { validVersionReceipt } from "@/core/api";
import type { OfflinePolicy } from "@/core/offline";
import type { ModuleSyncSchema } from "@/core/sync";
import {
  HubError,
  type PendingWriteItem,
  type SnapshotRecord,
  type SyncSession,
} from "@/core/types";

export const TIME_ERROR_MESSAGES: Record<string, string> = {
  project_has_children:
    "此项目／时期仍有子级，请先移动子级或解除父级关系，再删除。",
  project_has_tasks:
    "此项目／时期仍被任务引用，请先解除主要归属和关联，再删除。",
  todo_has_children:
    "此任务仍有子任务，请先移动子任务或解除父子关系，再删除。",
  project_cycle: "项目层次不能自引用或形成循环，请另选父级。",
  todo_cycle: "任务层次不能自引用或形成循环，请另选父任务。",
  project_parent_not_found: "父级不存在或已删除，请刷新后重新选择。",
  todo_parent_not_found: "父任务不存在或已删除，请刷新后重新选择。",
  project_not_found: "引用的项目／时期不存在或已删除，请刷新后重新选择。",
  project_deleted: "项目／时期已永久删除，不能恢复原 ID。",
  invalid_project_dates: "结束日期不能早于开始日期。",
  invalid_project_text:
    "名称不能为空且最多 1024 UTF-8 字节；描述最多 8192 字节，不能包含 NUL。",
  invalid_todo_relations:
    "父任务、主要归属或关联无效；最多关联 100 个项目／时期。",
  duplicate_project_link: "关联项目／时期不能重复。",
  project_query_limit: "项目／时期超过 10000 项，未返回不完整清单。",
  todo_query_limit:
    "待办结果超过 10000 项，未返回部分清单。请按完成状态或截止分类缩小结果。",
  calendar_query_limit:
    "日历事件、待办计划与待办截止合计超过 10000 项，未返回部分结果。请缩小日期范围。",
  time_zone_required: "计划和截止分类需要明确的 IANA 显示时区。",
  series_deleted: "整个系列已删除，请刷新日历；旧请求不能恢复它。",
  series_not_found: "系列不存在或已删除，请刷新日历。",
  instance_not_found: "这个发生位置不存在或已取消，请刷新日历。",
  instance_cancelled:
    "这一次已取消，不能直接修改；可从重复系列管理恢复原安排。",
  exception_not_found:
    "该位置没有例外可恢复；另一终端可能已经恢复。请载入最新系列与例外。",
  invalid_keyword: "关键词最多 256 UTF-8 字节，不能包含 NUL。",
  invalid_categories: "日历类别无效或重复。",
  invalid_series_cursor: "系列列表游标无效，请重新查找。",
  invalid_series_page_limit: "系列列表每页须为 1–100 项。",
  series_schedule_locked:
    "已有单次例外，整组只能改标题、描述和地点；规则与时间不能变更。所有单次状态仍保留。",
  invalid_recurrence_interval:
    "新建或修改后的重复间隔必须为 1–11 的整数。已有历史间隔可以原样保留。",
  invalid_recurrence_weekdays: "每周至少选择一个发生日；其他频率不接受星期组合。",
  recurrence_start_weekday_required: "每周发生日必须包含起始日期的星期。",
  invalid_recurrence_count: "总次数必须为 1–1000000 的整数，包含起始实例。",
  invalid_recurrence_until: "结束日期不能早于系列起始本地日期。",
  invalid_recurrence_duration: "重复事件持续时间须大于 0 且不超过 366 天。",
  recurrence_query_limit:
    "查询超过 1000 个活系列、10000 个结果或 50000 个展开位置的上限。未返回不完整结果；请缩小范围或减少活系列。",
  recurrence_exception_limit:
    "系列单次状态已达 256 条或总数据 256 KiB 上限，未保存。",
  recurrence_out_of_range:
    "重复实例超出公历 0001–9999 年的可表示范围，请调整查询或系列。",
  unauthorized: "登录已失效或接入已撤销，请重新粘贴访问密钥。未确认操作仍保留。",
  sync_generation_mismatch:
    "服务器已切换数据库世代，请重新登录。未确认操作仍保留。",
  sync_protocol_upgrade_required:
    "页面与服务同步协议不兼容。请重新加载最新页面后连接。",
  version_conflict:
    "另一终端已修改。服务器上的内容已变更，请核对最新版本后再保存。",
  event_deleted: "事件已被删除，当前输入不能恢复该 ID。需要新建其他事件。",
  todo_deleted: "待办已被删除，请刷新清单。",
  event_not_found: "事件不存在或已删除，请刷新日历。",
  idempotency_key_reused: "请求标识已被用于不同内容，请重新打开表单。",
  invalid_event_title: "标题不能为空或纯空白，且最多 1024 UTF-8 字节。",
  invalid_event_text: "描述最多 8192、地点最多 1024 UTF-8 字节，不能包含 NUL。",
  invalid_plan_interval: "计划结束必须按实际 UTC 时间晚于开始。",
  invalid_todo_plans: "每项任务最多 32 个执行时段；有额外时段时必须保留第一个时段。",
  invalid_completion_time: "完成时间须为有效时间点；未完成任务不能设置完成时间。",
  todo_series_rule_locked:
    "系列已存在独立记录或已结束，起始日期与重复规则不能更改。请载入最新系列；需要新规则时另建系列。",
  todo_series_deleted:
    "重复待办系列已删除；已建立的任务仍可独立查看和编辑。",
  todo_series_not_found:
    "重复待办系列不存在或已删除；已建立的任务不会被连带删除。",
  todo_occurrence_not_found:
    "此日期不再属于当前系列，请刷新日历后重新选择。",
  occurrence_already_materialized:
    "这一次已被其他操作建立，请刷新日历并打开已有任务。",
  todo_skipped: "这一次已跳过，请先恢复为未完成，再记录完成。",
  todo_already_completed: "这一次已完成；如需跳过，请先明确取消完成并保存。",
  todo_not_recurring: "只有重复待办的独立实例可以跳过或恢复。",
  todo_series_already_ended: "此系列已经结束，不能重新开始；请另建系列。",
  invalid_todo_series_title:
    "重复待办标题不能为空、纯空白或超过 1024 UTF-8 字节。",
  todo_series_query_limit:
    "重复待办查询超过允许范围，未返回不完整结果；请缩小日期范围或减少活系列。",
  use_todo_series_end: "结束日期须通过专用结束操作修改。",
  todo_occurrence_identity_taken:
    "该发生项的身份无法核对，未覆盖已有任务。请刷新并检查同步状态。",
  invalid_event_interval: "结束必须晚于开始。全天结束日期不能早于开始日期。",
  invalid_date: "日期无效，请检查年月日。",
  invalid_instant: "时间必须是带明确偏移的有效时间点。",
  invalid_local_time: "本地时间无效，请重新填写。",
  nonexistent_local_time: "该本地时间处于夏令时缺口，并不存在。请另选时间。",
  unknown_time_zone: "未知 IANA 时区，请检查时区名称。",
  invalid_date_range: "查询范围必须为 1–366 天，并使用有效日期。",
  ambiguous_range_boundary:
    "此时区的查询边界午夜不存在或有歧义。请切换显示时区或调整查询范围。",
  invalid_todo_mutation: "待办标题不能为空、纯空白或超过 1024 UTF-8 字节。",
  internal_error: "服务保存失败。请用原请求重试，以确认结果。",
  invalid_json: "输入字段或类型无效，或者请求超过 32 KiB。",
  invalid_query: "日期范围或查询参数无效。",
  network: "连接失败，保存结果可能尚未确认。请检查服务并重试。",
  offline_unavailable: "此操作需要联网。",
  offline_cache_miss:
    "此查询尚无离线副本。请回到已查看的日期或筛选，或联网后加载。",
  offline_pending_requires_connection:
    "上次提交结果未知，请先重新连接并核对会话，再重试原请求。",
  invalid_response:
    "服务器响应无法核对；未使用离线副本替代。请恢复连接后重试。",
  invalid_write_receipt: "服务回执无法核对。请按原请求重试。",
  unsafe_number:
    "服务器版本或序号超出浏览器的精确整数范围，请使用支持完整整数的终端。",
  cancelled: "连接已结束。",
};

const VALID_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;
const ISO_DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const UTC_NANOS_RE = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{9}Z$/;
const encoder = new TextEncoder();

export function timeFailure(
  code: string,
  status = 0,
  data?: Record<string, unknown>,
): HubError {
  return new HubError(
    TIME_ERROR_MESSAGES[code] || code || "操作失败，请重试。",
    code,
    status,
    data,
  );
}

export function timeErrorMessage(error: unknown): string {
  if (error instanceof HubError) {
    return TIME_ERROR_MESSAGES[error.code] || error.message || "操作失败，请重试。";
  }
  if (error && typeof error === "object" && "code" in error) {
    const code = (error as { code?: unknown }).code;
    if (typeof code === "string" && TIME_ERROR_MESSAGES[code]) {
      return TIME_ERROR_MESSAGES[code];
    }
  }
  if (error instanceof Error && error.message) return error.message;
  return "操作失败，请重试。";
}

export function safeInteger(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) {
    throw timeFailure("unsafe_number");
  }
  return value;
}

export function validTimeId(id: unknown): id is string {
  return typeof id === "string" && VALID_ID_RE.test(id);
}

export function isValidCalendarDate(day: unknown): day is string {
  if (typeof day !== "string" || !ISO_DATE_RE.test(day)) return false;
  const parsed = new Date(`${day}T00:00:00Z`);
  return (
    Number.isFinite(parsed.getTime()) &&
    parsed.toISOString().slice(0, 10) === day &&
    day >= "1900-01-01" &&
    day <= "9998-12-31"
  );
}

export function utf8ByteLength(text: string): number {
  return encoder.encode(text).length;
}

export function trimUnicodeWhitespace(value: string): string {
  return value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function validateTodo(
  todo: Record<string, unknown>,
  safe: (n: number) => number = safeInteger,
  failure: (code: string) => HubError = timeFailure,
): void {
  safe(todo.version as number);
  if (
    (todo.skipped !== undefined && typeof todo.skipped !== "boolean") ||
    (todo.skipped && (!todo.source || todo.completed || todo.completed_at))
  ) {
    throw failure("invalid_snapshot");
  }
  if (todo.source) {
    const source = todo.source as Record<string, unknown>;
    safe(source.series_version as number);
    if (
      (source.series_version as number) < 1 ||
      typeof source.series_id !== "string" ||
      !VALID_ID_RE.test(source.series_id) ||
      typeof source.nominal_date !== "string" ||
      !ISO_DATE_RE.test(source.nominal_date)
    ) {
      throw failure("invalid_snapshot");
    }
  }
  const extra = (todo.extra_plans ?? []) as unknown[];
  if (
    !Array.isArray(extra) ||
    extra.length > 31 ||
    (extra.length && !todo.plan) ||
    extra.some(
      (p) =>
        !isPlainObject(p) ||
        typeof p.start_at !== "string" ||
        typeof p.end_at !== "string" ||
        typeof p.time_zone !== "string",
    ) ||
    (todo.completed_at !== undefined &&
      todo.completed_at !== null &&
      (todo.completed !== true ||
        typeof todo.completed_at !== "string" ||
        !UTC_NANOS_RE.test(todo.completed_at))) ||
    (todo.deleted && (extra.length || todo.completed_at !== undefined))
  ) {
    throw failure("invalid_snapshot");
  }
  if (todo.relations) {
    const r = todo.relations as Record<string, unknown>;
    if (
      todo.deleted ||
      !Array.isArray(r.project_ids) ||
      r.project_ids.length > 100 ||
      [r.parent_id, r.primary_project_id, ...r.project_ids].some(
        (id) =>
          id !== null && (typeof id !== "string" || !VALID_ID_RE.test(id)),
      ) ||
      new Set(r.project_ids).size !== r.project_ids.length
    ) {
      throw failure("invalid_snapshot");
    }
  }
  if (todo.plan && isPlainObject(todo.plan)) {
    const plan = todo.plan;
    const isDate =
      typeof plan.date === "string" && ISO_DATE_RE.test(plan.date);
    if (
      !isDate &&
      (typeof plan.start_at !== "string" ||
        typeof plan.end_at !== "string" ||
        typeof plan.time_zone !== "string")
    ) {
      throw failure("sync_protocol_upgrade_required");
    }
  }
  if (todo.deadline && isPlainObject(todo.deadline)) {
    if (!["date", "instant"].includes(String(todo.deadline.type))) {
      throw failure("sync_protocol_upgrade_required");
    }
  }
}

export function validateTodoSeries(
  series: Record<string, unknown>,
  safe: (n: number) => number = safeInteger,
  failure: (code: string) => HubError = timeFailure,
): void {
  safe(series.version as number);
  if (
    typeof series.id !== "string" ||
    !VALID_ID_RE.test(series.id) ||
    typeof series.deleted !== "boolean"
  ) {
    throw failure("invalid_snapshot");
  }
  if (series.deleted) {
    if (series.data !== null) throw failure("invalid_snapshot");
    return;
  }
  const data = series.data as Record<string, unknown> | null;
  const rule = data?.rule as Record<string, unknown> | undefined;
  const ending = rule?.ending as Record<string, unknown> | undefined;
  if (
    !data ||
    typeof data.title !== "string" ||
    typeof data.start_date !== "string" ||
    !ISO_DATE_RE.test(data.start_date) ||
    (data.ended_on !== null &&
      (typeof data.ended_on !== "string" || !ISO_DATE_RE.test(data.ended_on))) ||
    !rule ||
    !["daily", "weekly", "monthly", "yearly"].includes(String(rule.frequency)) ||
    !Number.isInteger(rule.interval) ||
    (rule.interval as number) < 1 ||
    (rule.interval as number) > 1000 ||
    !Array.isArray(rule.weekdays) ||
    rule.weekdays.some(
      (day) => !Number.isInteger(day) || (day as number) < 1 || (day as number) > 7,
    ) ||
    new Set(rule.weekdays).size !== rule.weekdays.length ||
    (rule.frequency === "weekly"
      ? !rule.weekdays.length
      : rule.weekdays.length > 0) ||
    !ending ||
    !["never", "count", "until"].includes(String(ending.type)) ||
    (ending.type === "count" &&
      (!Number.isInteger(ending.count) ||
        (ending.count as number) < 1 ||
        (ending.count as number) > 1_000_000)) ||
    (ending.type === "until" &&
      (typeof ending.date !== "string" || !ISO_DATE_RE.test(ending.date)))
  ) {
    throw failure("invalid_snapshot");
  }
  validateTodo(
    { version: series.version, relations: data.relations },
    safe,
    failure,
  );
}

export function validateTodoOccurrence(
  item: Record<string, unknown>,
  safe: (n: number) => number = safeInteger,
  failure: (code: string) => HubError = timeFailure,
): void {
  safe(item.series_version as number);
  const deadline = item.deadline as Record<string, unknown> | undefined;
  if (
    (item.series_version as number) < 1 ||
    item.virtual !== true ||
    typeof item.title !== "string" ||
    typeof item.series_id !== "string" ||
    !VALID_ID_RE.test(item.series_id) ||
    typeof item.todo_id !== "string" ||
    !VALID_ID_RE.test(item.todo_id) ||
    typeof item.nominal_date !== "string" ||
    !ISO_DATE_RE.test(item.nominal_date) ||
    deadline?.type !== "date" ||
    deadline.date !== item.nominal_date
  ) {
    throw failure("invalid_snapshot");
  }
  validateTodo(
    { version: item.series_version, relations: item.relations },
    safe,
    failure,
  );
}

export function validateProject(
  p: Record<string, unknown>,
  safe: (n: number) => number = safeInteger,
  failure: (code: string) => HubError = timeFailure,
): void {
  safe(p.version as number);
  if (p.deleted) {
    if (p.data !== null) throw failure("invalid_snapshot");
    return;
  }
  const data = p.data as Record<string, unknown> | null;
  if (
    !data ||
    !["project", "period"].includes(String(data.kind)) ||
    typeof data.title !== "string" ||
    [data.start_date, data.end_date].some(
      (d) => d !== null && (typeof d !== "string" || !ISO_DATE_RE.test(d)),
    ) ||
    (data.parent_id !== null &&
      (typeof data.parent_id !== "string" || !VALID_ID_RE.test(data.parent_id)))
  ) {
    throw failure("invalid_snapshot");
  }
}

function validateDataObject(
  snapshot: SnapshotRecord,
  _safe: (n: number) => number,
  failure: (code: string) => HubError,
): void {
  if (
    snapshot.deleted
      ? snapshot.data !== null
      : !isPlainObject(snapshot.data)
  ) {
    throw failure("invalid_snapshot");
  }
}

export function validateTimeLinks(state: Map<string, SnapshotRecord>): void {
  const active = (kind: string, id: string): SnapshotRecord => {
    const s = state.get(`${kind}:${id}`);
    if (!s || s.deleted) {
      throw new Error("本机副本的项目／子任务关系不完整。");
    }
    return s;
  };
  for (const [key, s] of state) {
    const source = s.source as { series_id?: string; series_version?: number } | undefined;
    if (key.startsWith("todo:") && source?.series_id) {
      const series = state.get(`todo_series:${source.series_id}`);
      if (!series || series.version < (source.series_version ?? 0)) {
        throw new Error("本机副本的重复待办来源不完整。");
      }
    }
    if (s.deleted) continue;
    const kind = key.split(":")[0];
    if (kind === "todo_series") {
      const data = s.data as { relations?: { parent_id?: string | null; primary_project_id?: string | null; project_ids?: string[] } | null } | null;
      const r = data?.relations;
      for (const id of [
        r?.primary_project_id,
        ...(r?.project_ids ?? []),
      ].filter((v): v is string => Boolean(v))) {
        active("project", id);
      }
      if (r?.parent_id) active("todo", r.parent_id);
      continue;
    }
    if (kind !== "todo" && kind !== "project") continue;
    if (kind === "todo") {
      const r = s.relations as { parent_id?: string | null; primary_project_id?: string | null; project_ids?: string[] } | null | undefined;
      for (const id of [
        r?.primary_project_id,
        ...(r?.project_ids ?? []),
      ].filter((v): v is string => Boolean(v))) {
        active("project", id);
      }
    }
    const seen = new Set<string>([s.id]);
    let parent =
      kind === "todo"
        ? ((s.relations as { parent_id?: string | null } | null | undefined)?.parent_id ?? null)
        : ((s.data as { parent_id?: string | null } | null | undefined)?.parent_id ?? null);
    while (parent) {
      if (seen.has(parent)) throw new Error("本机副本含循环层次。");
      seen.add(parent);
      const p = active(kind, parent);
      parent =
        kind === "todo"
          ? ((p.relations as { parent_id?: string | null } | null | undefined)?.parent_id ?? null)
          : ((p.data as { parent_id?: string | null } | null | undefined)?.parent_id ?? null);
    }
  }
}

export const timeSync: ModuleSyncSchema = {
  entities: {
    todo: (item, safe, failure) => validateTodo(item, safe, failure),
    event: validateDataObject,
    series: validateDataObject,
    project: (item, safe, failure) => validateProject(item, safe, failure),
    todo_series: (item, safe, failure) => validateTodoSeries(item, safe, failure),
  },
  linkValidators: [validateTimeLinks],
};

const TIME_GET_RE =
  /^\/(?:todos(?:\/[\w-]+)?|projects(?:\/[\w-]+)?|events(?:\/[\w-]+)?|event-series(?:\/[\w-]+(?:\/exceptions|\/instances\/\d+)?)?|todo-series(?:\/(?:occurrences|[\w-]+))?)$/;
const TIME_ITEM_RE =
  /^\/(todos|projects|events|event-series|todo-series)\/([\w-]+)$/;

export const timeOffline: OfflinePolicy = {
  isCacheable(url: URL, method = "GET"): boolean {
    if (method === "POST") {
      return url.pathname === "/calendar/resolve-time" && !url.search;
    }
    return method === "GET" && TIME_GET_RE.test(url.pathname);
  },
  readSnapshot(
    own: SyncSession,
    url: URL,
    deleted: symbol,
  ): unknown | symbol | null {
    const match = TIME_ITEM_RE.exec(url.pathname);
    if (match) {
      const area = match[1];
      const id = match[2];
      if (!area || !id) return null;
      const typeMap: Record<string, string> = {
        todos: "todo",
        projects: "project",
        events: "event",
        "event-series": "series",
        "todo-series": "todo_series",
      };
      const type = typeMap[area];
      if (!type) return null;
      const snapshot = own.state.get(`${type}:${id}`);
      if (!snapshot) return null;
      if (snapshot.deleted) return deleted;
      const response: Record<string, unknown> = {
        [type]: structuredClone(snapshot),
      };
      if (type === "todo_series") {
        const data = snapshot.data as { ended_on?: string | null } | null;
        response.rule_locked =
          Boolean(data?.ended_on) ||
          [...own.state.values()].some(
            (item) =>
              (item.source as { series_id?: string } | undefined)?.series_id ===
              snapshot.id,
          );
      }
      return response;
    }
    if (url.pathname === "/projects") {
      return {
        projects: [...own.state.entries()]
          .filter(([key, value]) => key.startsWith("project:") && !value.deleted)
          .map(([, value]) => structuredClone(value)),
      };
    }
    if (url.pathname === "/todos") {
      return {
        todos: [...own.state.entries()]
          .filter(([key, value]) => key.startsWith("todo:") && !value.deleted)
          .map(([, value]) => structuredClone(value)),
      };
    }
    return null;
  },
};

export async function validTimeReceipt(
  item: PendingWriteItem,
  data: Record<string, unknown>,
): Promise<boolean> {
  const [, area, target, part3, date] = item.path.split("/");
  const body = item.body;
  if (
    area === "todo-series" &&
    part3 === "occurrences" &&
    item.path.endsWith("/materialize")
  ) {
    const todo = data.todo as Record<string, unknown> | null | undefined;
    const input = encoder.encode(
      `personal-hub:todo-occurrence:v1\0${target}\0${date}`,
    );
    const digest = await crypto.subtle.digest("SHA-256", input);
    const id = [...new Uint8Array(digest)]
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
    const source = todo?.source as
      | { series_id?: string; nominal_date?: string; series_version?: number }
      | undefined;
    return (
      isPlainObject(todo) &&
      todo.id === id &&
      source?.series_id === target &&
      source?.nominal_date === date &&
      typeof todo.version === "number" &&
      Number.isSafeInteger(todo.version) &&
      todo.version > 0 &&
      (data.existing === true
        ? body.action === "open" && data.sequence === null
        : todo.version === 1 &&
          source?.series_version === body.series_version &&
          !todo.deleted &&
          todo.completed === (body.action === "complete") &&
          Boolean(todo.skipped) === (body.action === "skip") &&
          (body.action !== "complete" ||
            (typeof todo.completed_at === "string" &&
              Date.parse(todo.completed_at) ===
                Date.parse(String(body.completed_at)))) &&
          typeof data.sequence === "number" &&
          Number.isSafeInteger(data.sequence) &&
          data.sequence > 0)
    );
  }
  const fieldMap: Record<string, string> = {
    projects: "project",
    todos: "todo",
    events: "event",
    "event-series": "series",
    "todo-series": "todo_series",
  };
  const field = area ? fieldMap[area] : undefined;
  if (!field) return false;
  return validVersionReceipt(
    data,
    field,
    String(body.id ?? target),
    Number(body.base_version),
  );
}
