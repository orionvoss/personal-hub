function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function checkEntry(response, failure) {
  if (response.status === 404 && response.headers.get("x-entry-state") === "denied") {
    window.location.replace("/");
    throw failure("unauthorized", 401);
  }
}

export async function requestJSON(path, { method, headers, body, signal }, failure) {
  let response, data;
  try {
    response = await fetch(path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: "same-origin",
      mode: "same-origin",
      redirect: "error",
      cache: "no-store",
      signal,
    });
  } catch (_) {
    throw failure(signal?.aborted ? "cancelled" : "network");
  }
  if (signal?.aborted) throw failure("cancelled");
  checkEntry(response, failure);
  // An HTTP authentication rejection is definitive, even when a proxy replaced its JSON body.
  if (response.status === 401) throw failure("unauthorized", 401);
  try { data = await response.json(); }
  catch (_) { throw failure(signal?.aborted ? "cancelled" : "invalid_response", response.status); }
  if (!isObject(data)) throw failure("invalid_response", response.status);
  if (!response.ok) {
    if (typeof data.error !== "string") throw failure("invalid_response", response.status);
    throw Object.assign(failure(data.error, response.status), { data });
  }
  return data;
}
