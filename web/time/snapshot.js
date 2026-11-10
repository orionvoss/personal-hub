// Domain shape validation stays independent of either page's lifecycle and error UI.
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
    todo.plan &&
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
