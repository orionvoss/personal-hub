import { $, node } from "/assets/shared/dom.js";
import { createDraftManager } from "/assets/shared/drafts.js";
import { createMailSession, status } from "./session.js";
import { createAccounts } from "./accounts.js";
import { createMessages } from "./messages.js";
import { createCompose } from "./compose.js";
import { createOutbox } from "./outbox.js";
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
  compose,
  outbox,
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
    compose.render(messages.accountId);
    outbox.render(messages.accountId);
    await messages.load();
    if (!io.session?.offline) await accounts.loadConfig();
  },
  activated() {
    if (!authorizationNotice) return false;
    status(authorizationNotice.text, authorizationNotice.error);
    authorizationNotice = null;
    return true;
  },
  confirmed: (result, item) => compose.confirmed(result, item),
  rejected: (error) => status(error.message, true),
});
outbox = createOutbox({
  io,
  accountLabel: (id) => accounts.label(id),
  openIndependentDraft: (operation) => compose.openIndependentDraft(operation),
});
accounts = createAccounts({
  io,
  queue: outbox.queue,
  select: async (id) => {
    await messages.select(id);
    compose.render(id);
    outbox.render(id);
  },
});
messages = createMessages({
  io,
  accountLabel: accounts.label,
  queue: outbox.queue,
  compose: (mode, detail) => compose.open(mode, detail),
});
compose = createCompose({
  io,
  queue: outbox.queue,
  accountLabel: accounts.label,
  getAccount: () => messages.accountId,
});
conflicts = createMailConflicts({ io });
features = [accounts, messages, compose, outbox, conflicts];
const reference = createMailReference({ io, accounts, messages, targetPanel, targetLinks });
features.push(reference);
createDraftManager({ io, area: "mail", show: status, pendingNote: "邮件的外部发送结果另见操作记录。" });
messages.mountDrafts();
compose.mountDrafts();
$("filter-account").addEventListener("change", () => {
  compose.render($("filter-account").value);
  outbox.render($("filter-account").value);
});
reference.mount();
mountMailWorkspace();
io.lock();
