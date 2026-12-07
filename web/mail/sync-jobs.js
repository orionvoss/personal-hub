import { $, node } from "/assets/shared/dom.js";
import { on, show, status } from "./session.js";
import { renderMailOperationNotice } from "./workspace.js";
import { current } from "./snapshot.js";

const states = { running: "同步中", complete: "已同步", failed: "失败", interrupted: "已中断" };

export function createSyncJobs({ io, accountLabel }) {
  let timer, runs = [];
  function controls() {
    $("refresh-operations").disabled = !io.session || io.busy || io.accessing || io.preparing;
    for (const button of $("operations").querySelectorAll("[data-retry-account]"))
      button.setAttribute("aria-disabled", String(!canRetry(button.dataset.retryAccount)));
  }
  function canRetry(account) {
    const source = current(io, account);
    return io.online() && !!source && !source.deleted && source.data.enabled &&
      source.data.status === "ready" && !runs.some((run) => run.account_id === account && run.state === "running");
  }
  function render() {
    renderMailOperationNotice(runs);
    const list = $("operations");
    const focused = list.contains(document.activeElement) ? document.activeElement.dataset : null;
    list.replaceChildren();
    for (const { state, account_id, error } of runs) {
      const row = node("article");
      row.append(node("p", accountLabel(account_id) + " · " + states[state]));
      if (error) row.append(node("p", error, "error"));
      if (state === "failed" || state === "interrupted") {
        row.dataset.attention = "true";
        const retry = node("button", "重新同步邮箱");
        retry.type = "button";
        retry.dataset.retryAccount = account_id;
        retry.onclick = () => { if (canRetry(account_id)) queue(account_id).catch(show); };
        const settings = node("a", "检查邮箱设置");
        settings.href = "#mail-settings";
        settings.dataset.settingsAccount = account_id;
        settings.onclick = (event) => {
          event.preventDefault();
          $("mail-manage-accounts").click();
        };
        const actions = node("div", undefined, "actions");
        actions.append(retry, settings);
        row.append(actions);
      }
      list.append(row);
    }
    if (!list.children.length) list.append(node("p", "暂无同步记录。"));
    controls();
    if (focused) {
      const replacement = [...list.querySelectorAll("button, a")].find((element) =>
        (focused.retryAccount && element.dataset.retryAccount === focused.retryAccount) ||
        (focused.settingsAccount && element.dataset.settingsAccount === focused.settingsAccount));
      (replacement || $("mail-tab-operations")).focus();
    }
  }
  function reset() {
    clearTimeout(timer);
    runs = [];
    render();
  }
  async function queue(account) {
    if (!io.online()) return;
    const result = await io.commit("/mail/accounts/" + account + "/sync", "POST", {
      request_id: crypto.randomUUID(), confirm: true,
    });
    if (result) status("收信请求已受理。");
  }

  async function load() {
    const own = io.session;
    const result = own && !own.offline ? await io.api("/mail/syncs") : {items: []};
    if (own !== io.session) return false;
    const completed = runs.some(run => run.state === "running" &&
      result.items.some(next => next.account_id === run.account_id && next.state !== "running"));
    runs = result.items;
    render();
    schedule();
    return completed;
  }
  function schedule() {
    clearTimeout(timer);
    if (!io.session || io.session.offline || document.hidden || !runs.some((row) => row.state === "running"))
      return;
    timer = setTimeout(async () => {
      if (!io.online()) return schedule();
      const own = io.session;
      try {
        if (await load() && own === io.session) await io.refresh();
      } catch (error) {
        if (own === io.session) show(error);
      } finally {
        if (own === io.session) schedule();
      }
    }, 2500);
  }
  on("refresh-operations", "click", () => io.refresh());
  document.addEventListener("visibilitychange", schedule);
  return { queue, reset, controls, load };
}
