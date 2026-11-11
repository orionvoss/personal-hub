import { readPreference, writePreference } from "/assets/shared/preferences.js";

// Only durable display choices belong here. Dates and text searches deliberately
// start fresh, while relative "today" filters are recomputed by the server.
const choices = {
  view: ["month", "week"],
  status: ["all", "incomplete", "completed", "skipped"],
  due: ["all", "today", "overdue", "future", "none"],
  plan: ["all", "today", "none"],
  recurring: ["true", "false"],
};
export function readTimeDisplay() {
  const value = readPreference("time-display", null);
  const result = { view: "month", zone: "Asia/Hong_Kong", status: "all", due: "all",
    plan: "all", recurring: "true", categories: ["events", "todo_plans", "todo_deadlines"] };
  if (!value || typeof value !== "object" || Array.isArray(value)) return result;
  for (const [key, allowed] of Object.entries(choices))
    if (allowed.includes(value[key])) result[key] = value[key];
  if (Array.isArray(value.categories) && value.categories.every((category) => result.categories.includes(category)))
    result.categories = [...new Set(value.categories)];
  if (typeof value.zone === "string" && value.zone.length <= 100) {
    try { new Intl.DateTimeFormat("en", { timeZone: value.zone }).format(); result.zone = value.zone; }
    catch (_) { /* Ignore stale or unsupported display zones. */ }
  }
  return result;
}
export function saveTimeDisplay(value) { writePreference("time-display", value); }
