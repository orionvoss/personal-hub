// Domain shape validation stays independent of either page's lifecycle and error UI.
export function validateTodo(todo, safeInteger, failure) {
  safeInteger(todo.version);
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
