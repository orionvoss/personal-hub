import { $, node } from "/assets/shared/dom.js";
import { objects } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { renderMailOperationNotice } from "./workspace.js";

const states = { queued: "待执行", in_flight: "同步中", confirmed: "已同步", failed: "失败",
  unknown: "已中断", conflict: "需要核对", cancelled: "已取消" };

export function createSyncJobs({ io, accountLabel }) {
  let timer = null, epoch = 0;
  const jobs = () => objects(io, "operation").filter((item) => item.data.action.type === "sync");

  function reset() {
    epoch++;
    clearTimeout(timer);
    $("operations").replaceChildren();
    renderMailOperationNotice([]);
  }

  function controls() {
    $("operations").querySelectorAll("button").forEach((button) => {
      button.disabled = !io.online();
    });
    $("refresh-operations").disabled = !io.session || io.busy || io.accessing || io.preparing;
  }

  async function run(snapshot) {
    if (!io.online() || snapshot.data.state !== "queued") return;
    const result = await io.commit("/mail/operations/" + snapshot.id + "/execute", "POST", {
      request_id: crypto.randomUUID(),
      base_version: snapshot.version,
      confirm: true,
    });
    if (result) {
      status("同步已启动。");
      schedule();
    }
  }

  async function queue(accountId) {
    if (!io.online()) return;
    const own = io.session;
    const result = await io.commit("/mail/operations", "POST", {
      request_id: crypto.randomUUID(),
      id: crypto.randomUUID(),
      base_version: 0,
      account_id: accountId,
      action: { type: "sync" },
      confirm: true,
    });
    if (own === io.session && result) await run(result.mail);
  }

  function render() {
    const visible = jobs();
    renderMailOperationNotice(visible);
    const list = $("operations");
    list.replaceChildren();
    for (const item of visible.sort((a, b) => b.id.localeCompare(a.id))) {
      const { state, account_id, error } = item.data;
      const row = node("article");
      row.append(node("p", accountLabel(account_id) + " · " + states[state]));
      if (error) row.append(node("p", error, "error"));
      if (state === "queued") {
        const button = node("button", "执行同步");
        button.onclick = () => run(item).catch(show);
        row.append(button);
      }
      list.append(row);
    }
    if (!list.children.length) list.append(node("p", "暂无同步记录。"));
    controls();
    schedule();
  }

  function schedule() {
    clearTimeout(timer);
    if (!io.session || io.session.offline || document.hidden ||
        !jobs().some((item) => item.data.state === "in_flight")) return;
    const serial = epoch;
    timer = setTimeout(async () => {
      if (serial !== epoch) return;
      if (!io.busy && !io.accessing && !io.preparing && !io.pending) {
        try { await io.refresh(); } catch (error) { show(error); }
      }
      if (serial === epoch) schedule();
    }, 2500);
  }

  on("refresh-operations", "click", () => io.refresh());
  document.addEventListener("visibilitychange", schedule);
  return { queue, reset, controls, render };
}
