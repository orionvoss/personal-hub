import { $, node } from "/assets/shared/dom.js";
import { createDraftManager } from "/assets/shared/drafts.js";
import { createMailSession, show, status } from "./session.js";
import { createAccounts } from "./accounts.js";
import { createMessages } from "./messages.js";
import { createSyncJobs } from "./sync-jobs.js";
import { createMailConflicts } from "./conflicts.js";
import { createMailReference } from "./reference.js";
import { mountMailWorkspace } from "./workspace.js";
const pageUrl = new URL(window.location.href),
  authorization = pageUrl.searchParams.get("authorization");
let authorizationNotice =
  authorization === "complete"
    ? { text: "邮箱授权已完成，可同步读取邮件。", error: false }
    : authorization === "failed"
      ? { text: "邮箱授权未完成，请在账户设置中重新授权。", error: true }
      : null;
if (authorizationNotice) {
  pageUrl.searchParams.delete("authorization");
  history.replaceState(history.state, "", pageUrl.pathname + pageUrl.search + pageUrl.hash);
  status(authorizationNotice.text, authorizationNotice.error);
}
let accounts,
  messages,
  syncJobs,
  conflicts,
  features = [],
  inboxDirty = true,
  requestedPanel = null;
const targetPanel = node("section"),
  targetLinks = node("ul");
targetPanel.hidden = true;
targetPanel.id = "mail-reference-detail";
targetPanel.className = "mail-reference-detail";
$("mail-inbox").before(targetPanel);
const io = createMailSession({
  controls: () => {
    features.forEach((f) => f.controls());
    if (requestedPanel && readyForPanel()) queueMicrotask(loadRequestedPanel);
  },
  reset: () => features.forEach((f) => f.reset()),
  async refreshed() {
    const own = io.session;
    accounts.render();
    messages.renderAccounts();
    inboxDirty = true;
    const reads = [];
    if (!$("mail-settings").hidden) reads.push(accounts.loadConfig());
    if (!$("mail-operations").hidden) reads.push(readJobs());
    if (!$("mail-inbox").hidden && !io.pending) reads.push(readInbox());
    await Promise.all(reads);
    // Job failures are also shown above the inbox, and active jobs must keep polling.
    if (own === io.session && $("mail-operations").hidden) setTimeout(() => {
      if (own === io.session && $("mail-operations").hidden) void readJobs();
    }, 0);
  },
  activated() {
    if (!authorizationNotice) return false;
    status(authorizationNotice.text, authorizationNotice.error);
    authorizationNotice = null;
    return true;
  },
  rejected: (error) => status(error.message, true),
});
syncJobs = createSyncJobs({ io, accountLabel: (id) => accounts.label(id) });
accounts = createAccounts({ io, queue: syncJobs.queue, select: (id) => messages.select(id) });
messages = createMessages({ io, accountLabel: accounts.label });
conflicts = createMailConflicts({ io });
features = [accounts, messages, syncJobs, conflicts];
const reference = createMailReference({ io, accounts, messages, targetPanel, targetLinks });
features.push(reference);
createDraftManager({ io, area: "mail", show: status });
messages.mountDrafts();
reference.mount();
mountMailWorkspace(messages.leaveReading);
async function readJobs() {
  const own = io.session;
  try { await syncJobs.load(); }
  catch (error) { if (own && own === io.session) $("operations").textContent = "同步记录暂未加载：" + error.message; }
}
async function readInbox() {
  const own = io.session;
  inboxDirty = false;
  try { await messages.load(); }
  catch (error) { if (own === io.session) inboxDirty = true; throw error; }
}
function loadRequestedPanel() {
  if (!readyForPanel()) return;
  const id = requestedPanel;
  requestedPanel = null;
  if (id === "mail-settings") void accounts.loadConfig();
  if (id === "mail-operations") void readJobs();
  if (id === "mail-inbox" && inboxDirty && !io.pending) void readInbox().catch(show);
}
function readyForPanel() {
  return io.session && !io.accessing && !io.busy && !io.session.syncing;
}
document.addEventListener("personal-hub-panel-change", ({ detail }) => {
  requestedPanel = detail.id;
  loadRequestedPanel();
});
window.addEventListener("personal-hub-display-zone", () => {
  messages.renderDetail();
  if (readyForPanel()) void io.refresh({ sync: false }).catch(show);
});
io.lock();
