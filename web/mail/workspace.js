import { $, node } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";

const mailTime = new Intl.DateTimeFormat("zh-CN", {
  timeZone: "Asia/Hong_Kong", month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", hourCycle: "h23",
});
export function mailTimestamp(value) {
  const date = value ? new Date(value) : null;
  return date && Number.isFinite(date.getTime()) ? mailTime.format(date) : "时间未知";
}

// Presentation state only. Authoritative filters, message content and drafts stay
// with their existing domain owners; switching panes never submits an operation.
export function showMailPane(pane, focus = false) {
  revealPanel("mail-inbox");
  $("mail-inbox").dataset.mailPane = pane;
  if (focus) {
    const target = pane === "reading" ? $("message-subject")
      : pane === "folders" ? $("filter-account")
      : $("messages").querySelector('[data-selected="true"] button') || $("query");
    target.focus({ preventScroll: true });
  }
}

export function selectMailRow(id) {
  for (const row of $("messages").children) {
    const selected = row.dataset.messageId === id;
    row.dataset.selected = String(selected);
    const button = row.querySelector("button");
    if (button) button.setAttribute("aria-current", String(selected));
  }
}

export function renderMailFolders() {
  const select = $("filter-folder"), list = $("mail-folder-list");
  list.replaceChildren();
  for (const option of select.options) {
    const button = node("button", option.textContent);
    button.type = "button";
    button.disabled = select.disabled;
    button.setAttribute("aria-current", String(option.value === select.value));
    button.onclick = () => {
      select.value = option.value;
      select.dispatchEvent(new Event("change", { bubbles: true }));
      renderMailFolders();
      showMailPane("list", true);
    };
    list.append(button);
  }
}

export function renderMailOperationNotice(operations) {
  const attention = operations.filter((item) =>
    ["unknown", "conflict", "failed"].includes(item.data.state));
  $("mail-operation-alert").hidden = !attention.length;
  $("mail-operation-note").textContent = attention.length
    ? attention.length + " 项操作需要核对。结果未知的邮件不会自动重发。" : "";
}

export function mountMailWorkspace() {
  $("mail-show-folders").onclick = () => showMailPane("folders", true);
  $("mail-folder-back").onclick = () => showMailPane("list", true);
  $("mail-back-to-list").onclick = () => showMailPane("list", true);
  $("mail-manage-accounts").onclick = () => {
    revealPanel("mail-settings");
    $("new-account").focus({ preventScroll: true });
  };
  $("mail-review-operations").onclick = () => {
    revealPanel("mail-operations");
    $("refresh-operations").focus({ preventScroll: true });
  };
  renderMailFolders();
}
