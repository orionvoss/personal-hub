import { $, node } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";
import { readDisplayZone } from "/assets/shared/preferences.js";

const formatter = (timeZone) => new Intl.DateTimeFormat("zh-CN", {
  timeZone, month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", hourCycle: "h23",
});
let displayZone = readDisplayZone(), mailTime = formatter(displayZone);
window.addEventListener("personal-hub-display-zone", ({ detail }) => {
  displayZone = detail.zone; mailTime = formatter(displayZone);
});
export const mailDisplayZone = () => displayZone;
export function mailTimestamp(value) {
  const date = value ? new Date(value) : null;
  return date && Number.isFinite(date.getTime()) ? mailTime.format(date) : "时间未知";
}

// Presentation state only. Authoritative filters, message content and drafts stay
// with their existing domain owners; switching panes never submits an operation.
const singlePane = matchMedia("(max-width: 980px)");
export function showMailPane(pane, target = null) {
  const inbox = $("mail-inbox");
  if (inbox.hidden) revealPanel("mail-inbox");
  inbox.dataset.mailPane = pane;
  target?.focus();
}

export function mailRowButton(id) {
  return [...$("messages").children].find((row) => row.dataset.messageId === id)
    ?.querySelector("button");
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
  const focused = list.contains(document.activeElement) ? document.activeElement.dataset.folder : null;
  list.replaceChildren();
  for (const option of select.options) {
    const button = node("button", option.textContent);
    button.type = "button";
    button.dataset.folder = option.value;
    button.setAttribute("aria-disabled", String(select.disabled));
    button.setAttribute("aria-current", String(option.value === select.value));
    button.onclick = () => {
      if (select.disabled) return;
      select.value = option.value;
      for (const folder of list.children)
        folder.setAttribute("aria-current", String(folder === button));
      select.dispatchEvent(new Event("change", { bubbles: true }));
      if (singlePane.matches) showMailPane("list", $("mail-list-heading"));
    };
    list.append(button);
  }
  if (focused !== null) {
    const replacement = [...list.children].find((button) => button.dataset.folder === focused);
    (replacement || list.firstElementChild)?.focus({ preventScroll: true });
  }
}

export function renderMailOperationNotice(operations) {
  const attention = operations.filter((item) =>
    ["interrupted", "failed"].includes(item.state));
  $("mail-operation-alert").hidden = !attention.length;
  $("mail-operation-note").textContent = attention.length
    ? attention.length + " 项邮箱同步失败或中断。" : "";
}

export function mountMailWorkspace(leaveReading) {
  $("mail-show-folders").onclick = () => showMailPane("folders", $("filter-account").disabled
    ? $("mail-folder-back") : $("filter-account"));
  $("mail-folder-back").onclick = () => showMailPane("list", $("mail-show-folders"));
  $("mail-back-to-list").onclick = leaveReading;
  $("mail-manage-accounts").onclick = () => {
    revealPanel("mail-settings");
    $("mail-settings-heading").focus();
  };
  $("mail-review-operations").onclick = () => {
    revealPanel("mail-operations");
    $("mail-operations-heading").focus();
  };
  renderMailFolders();
}
