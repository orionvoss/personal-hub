import { $ } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";

// A quick-create link opens the existing editor only after its normal locks permit it.
export function mountFinanceWorkspace(io) {
  const url = new URL(location.href), requested = url.searchParams.get("create");
  if (requested === null) return;
  const valid = requested === "transaction" && url.searchParams.getAll("create").length === 1 && !url.searchParams.has("open");
  url.searchParams.delete("create");
  history.replaceState(history.state, "", url.pathname + url.search + url.hash);
  if (!valid) return;
  revealPanel("history");
  let pending = true;
  const lock = io.lock;
  io.lock = (...args) => {
    const result = lock(...args);
    if (pending && io.session && io.reference && !io.accessing && !$("new-transaction").disabled) {
      pending = false;
      const own = io.session;
      queueMicrotask(() => {
        if (own === io.session && !$("new-transaction").disabled) $("new-transaction").click();
      });
    }
    return result;
  };
}
