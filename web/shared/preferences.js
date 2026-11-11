// Optional presentation/input preferences only. Never store drafts, secrets or commands here.
const prefix = "personal-hub-preference-v1:";

export function readPreference(key, fallback = null) {
  try {
    const value = localStorage.getItem(prefix + key);
    return value === null ? fallback : JSON.parse(value);
  } catch (_) { return fallback; }
}

export function writePreference(key, value) {
  try { localStorage.setItem(prefix + key, JSON.stringify(value)); }
  catch (_) { /* Blocked/full storage must not prevent editing or saving business data. */ }
}
