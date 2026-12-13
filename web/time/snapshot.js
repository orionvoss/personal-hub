// Domain shape validation stays independent of either page's lifecycle and error UI.
import { validVersionReceipt } from "/assets/shared/requests.js";

export function validateTodo(todo, safeInteger, failure) {
  safeInteger(todo.version);
  if ((todo.skipped !== undefined && typeof todo.skipped !== "boolean") ||
      (todo.skipped && (!todo.source || todo.completed || todo.completed_at))) throw failure("invalid_baseline");
  if (todo.source) {
    const source = todo.source;
    safeInteger(source.series_version);
    if (source.series_version < 1 || !/^[A-Za-z0-9_-]{1,64}$/.test(source.series_id) ||
        !/^\d{4}-\d{2}-\d{2}$/.test(source.nominal_date)) throw failure("invalid_baseline");
  }
  const extra = todo.extra_plans ?? [];
  if (!Array.isArray(extra) || extra.length > 31 || (extra.length && !todo.plan)
      || extra.some(p => !p || typeof p.start_at !== "string" || typeof p.end_at !== "string" || typeof p.time_zone !== "string")
      || (todo.completed_at !== undefined && (todo.completed !== true || typeof todo.completed_at !== "string" || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{9}Z$/.test(todo.completed_at)))
      || (todo.deleted && (extra.length || todo.completed_at !== undefined))) throw failure("invalid_baseline");
  if(todo.relations) {
    const r=todo.relations;
    if(todo.deleted || !Array.isArray(r.project_ids) || r.project_ids.length>100
      || [r.parent_id,r.primary_project_id,...r.project_ids].some(id=>id!==null && (typeof id!=="string"||!/^[A-Za-z0-9_-]{1,64}$/.test(id)))
      || new Set(r.project_ids).size!==r.project_ids.length)throw failure("invalid_baseline");
  }
  if (
    todo.plan && !/^\d{4}-\d{2}-\d{2}$/.test(todo.plan.date) &&
    (typeof todo.plan.start_at !== "string" ||
      typeof todo.plan.end_at !== "string" ||
      typeof todo.plan.time_zone !== "string")
  )
    throw failure("sync_protocol_upgrade_required");
  if (todo.deadline && !["date", "instant"].includes(todo.deadline.type))
    throw failure("sync_protocol_upgrade_required");
}

export function validateTodoSeries(series, safeInteger, failure) {
  safeInteger(series.version);
  if (typeof series.id !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(series.id) || typeof series.deleted !== "boolean")
    throw failure("invalid_baseline");
  if (series.deleted) {
    if (series.data !== null) throw failure("invalid_baseline");
    return;
  }
  const data = series.data, rule = data?.rule;
  if (!data || typeof data.title !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(data.start_date) ||
      (data.ended_on !== null && !/^\d{4}-\d{2}-\d{2}$/.test(data.ended_on)) || !rule ||
      !["daily", "weekly", "monthly", "yearly"].includes(rule.frequency) ||
      !Number.isInteger(rule.interval) || rule.interval < 1 || rule.interval > 1000 || !Array.isArray(rule.weekdays) ||
      rule.weekdays.some((day) => !Number.isInteger(day) || day < 1 || day > 7) ||
      new Set(rule.weekdays).size !== rule.weekdays.length ||
      (rule.frequency === "weekly" ? !rule.weekdays.length : rule.weekdays.length > 0) ||
      !["never", "count", "until"].includes(rule.ending?.type) ||
      (rule.ending.type === "count" && (!Number.isInteger(rule.ending.count) || rule.ending.count < 1 || rule.ending.count > 1000000)) ||
      (rule.ending.type === "until" && !/^\d{4}-\d{2}-\d{2}$/.test(rule.ending.date))) throw failure("invalid_baseline");
  validateTodo({ version: series.version, relations: data.relations }, safeInteger, failure);
}

export function validateTodoOccurrence(item, safeInteger, failure) {
  safeInteger(item.series_version);
  if (item.series_version < 1 || item.virtual !== true || typeof item.title !== "string" ||
      !/^[A-Za-z0-9_-]{1,64}$/.test(item.series_id) || !/^[A-Za-z0-9_-]{1,64}$/.test(item.todo_id) ||
      !/^\d{4}-\d{2}-\d{2}$/.test(item.nominal_date) || item.deadline?.type !== "date" ||
      item.deadline.date !== item.nominal_date) throw failure("invalid_baseline");
  validateTodo({ version: item.series_version, relations: item.relations }, safeInteger, failure);
}

export function validateProject(p,safe,failure) {
  safe(p.version);
  if(p.deleted ? p.data!==null : !p.data || !["project","period"].includes(p.data.kind) || typeof p.data.title!=="string"
      || [p.data.start_date,p.data.end_date].some(d=>d!==null && (typeof d!=="string"||!/^\d{4}-\d{2}-\d{2}$/.test(d)))
      || (p.data.parent_id!==null && !/^[A-Za-z0-9_-]{1,64}$/.test(p.data.parent_id)))throw failure("invalid_baseline");
}

function validateDataObject(snapshot, _safe, fail) {
  if (snapshot.deleted ? snapshot.data !== null : !snapshot.data || typeof snapshot.data !== "object" || Array.isArray(snapshot.data))
    throw fail("invalid_baseline");
}
export const validateEvent = validateDataObject;
export const validateSeries = validateDataObject;

export function validateTimeLinks(state) {
  const active = (kind, id) => {
    const s = state.get(kind + ":" + id);
    if (!s || s.deleted) throw new Error("恢复基线的项目／子任务关系不完整。");
    return s;
  };
  for (const [key, s] of state) {
    if (key.startsWith("todo:") && s.source) {
      const series = state.get("todo_series:" + s.source.series_id);
      if (!series || series.version < s.source.series_version) throw new Error("恢复基线的重复待办来源不完整。");
    }
    if (s.deleted) continue;
    const kind = key.split(":")[0];
    if (kind === "todo_series") {
      const r = s.data.relations;
      for (const id of [r?.primary_project_id, ...(r?.project_ids || [])].filter(Boolean)) active("project", id);
      if (r?.parent_id) active("todo", r.parent_id);
      continue;
    }
    if (kind !== "todo" && kind !== "project") continue;
    if (kind === "todo") for (const id of [s.relations?.primary_project_id, ...(s.relations?.project_ids || [])].filter(Boolean)) active("project", id);
    const seen = new Set([s.id]);
    let parent = kind === "todo" ? s.relations?.parent_id : s.data.parent_id;
    while (parent) {
      if (seen.has(parent)) throw new Error("恢复基线含循环层次。");
      seen.add(parent);
      const p = active(kind, parent);
      parent = kind === "todo" ? p.relations?.parent_id : p.data.parent_id;
    }
  }
}

export const timeSync = {
  entities: {
    todo: validateTodo,
    event: validateEvent,
    series: validateSeries,
    project: validateProject,
    todo_series: validateTodoSeries,
  },
  linkValidators: [validateTimeLinks],
};

export const timeOffline = {
  isCacheable(url, method = "GET") {
    if (method === "POST") return url.pathname === "/calendar/resolve-time" && !url.search;
    return method === "GET" && /^\/(?:todos(?:\/[\w-]+)?|projects(?:\/[\w-]+)?|events(?:\/[\w-]+)?|event-series(?:\/[\w-]+(?:\/exceptions|\/instances\/\d+)?)?|todo-series(?:\/(?:occurrences|[\w-]+))?)$/.test(url.pathname);
  },
  readSnapshot(own, url, deletedSnapshot) {
    const match = /^\/(todos|projects|events|event-series|todo-series)\/([\w-]+)$/.exec(url.pathname);
    if (match) {
      const type = { todos: "todo", projects: "project", events: "event", "event-series": "series", "todo-series": "todo_series" }[match[1]];
      const snapshot = own.state.get(type + ":" + match[2]);
      if (!snapshot) return null;
      if (snapshot.deleted) return deletedSnapshot;
      const response = { [type]: structuredClone(snapshot) };
      if (type === "todo_series") response.rule_locked = !!snapshot.data.ended_on ||
        [...own.state.values()].some((item) => item.source?.series_id === snapshot.id);
      return response;
    }
    if (url.pathname === "/projects") return { projects: [...own.state.entries()].filter(([key, value]) => key.startsWith("project:") && !value.deleted).map(([, value]) => structuredClone(value)) };
    if (url.pathname === "/todos") return { todos: [...own.state.entries()].filter(([key, value]) => key.startsWith("todo:") && !value.deleted).map(([, value]) => structuredClone(value)) };
    return null;
  },
};

export async function validTimeReceipt(item, data) {
  const [, area, target, part3, date] = item.path.split("/");
  const body = item.body;
  if (area === "todo-series" && part3 === "occurrences" && item.path.endsWith("/materialize")) {
    const todo = data.todo;
    const input = new TextEncoder().encode("personal-hub:todo-occurrence:v1\0" + target + "\0" + date);
    const id = [...new Uint8Array(await crypto.subtle.digest("SHA-256", input))].map((b) => b.toString(16).padStart(2, "0")).join("");
    return todo !== null && typeof todo === "object" && !Array.isArray(todo)
      && todo.id === id
      && todo.source?.series_id === target && todo.source?.nominal_date === date
      && Number.isSafeInteger(todo.version) && todo.version > 0
      && (data.existing === true ? body.action === "open" && data.sequence === null
        : todo.version === 1 && todo.source.series_version === body.series_version && !todo.deleted
          && todo.completed === (body.action === "complete") && Boolean(todo.skipped) === (body.action === "skip")
          && (body.action !== "complete" || typeof todo.completed_at === "string" && Date.parse(todo.completed_at) === Date.parse(body.completed_at))
          && Number.isSafeInteger(data.sequence) && data.sequence > 0);
  }
  const field = { projects: "project", todos: "todo", events: "event", "event-series": "series", "todo-series": "todo_series" }[area];
  return !!field && validVersionReceipt(data, field, body.id ?? target, body.base_version);
}

export const timeReferences = [
  { kind: "todo", label: "日程任务", href: (id) => "/calendar?" + new URLSearchParams({ open: "todo", id }), cachedTitle: (s) => (s.data || s).title },
  { kind: "project", label: "项目／时期", href: (id) => "/calendar?" + new URLSearchParams({ open: "project", id }), cachedTitle: (s) => (s.data || s).title },
  { kind: "event", label: "事件", href: (id) => "/calendar?" + new URLSearchParams({ open: "event", id }), cachedTitle: (s) => (s.data || s).title },
];
