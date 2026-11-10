// Domain shape validation stays independent of either page's lifecycle and error UI.
export function validateTodo(todo, safeInteger, failure) {
  safeInteger(todo.version);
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

export function validateProject(p,safe,failure) {
  safe(p.version);
  if(p.deleted ? p.data!==null : !p.data || !["project","period"].includes(p.data.kind) || typeof p.data.title!=="string"
      || [p.data.start_date,p.data.end_date].some(d=>d!==null && (typeof d!=="string"||!/^\d{4}-\d{2}-\d{2}$/.test(d)))
      || (p.data.parent_id!==null && !/^[A-Za-z0-9_-]{1,64}$/.test(p.data.parent_id)))throw failure("invalid_baseline");
}
