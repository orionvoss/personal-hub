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
  features = [];
const targetPanel = node("section"),
  targetLinks = node("ul");
targetPanel.hidden = true;
targetPanel.id = "mail-reference-detail";
targetPanel.className = "mail-reference-detail";
$("mail-inbox").before(targetPanel);
const io = createMailSession({
  controls: () => features.forEach((f) => f.controls()),
  reset: () => features.forEach((f) => f.reset()),
  async refreshed() {
    accounts.render();
    messages.renderAccounts();
    await Promise.all([messages.load(), syncJobs.load()]);
    if (!io.session?.offline) await accounts.loadConfig();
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
mountMailWorkspace();
window.addEventListener("personal-hub-display-zone", () => {
  messages.renderDetail();
  void io.refresh({ sync: false }).catch(show);
});
io.lock();
