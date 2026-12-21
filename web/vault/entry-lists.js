import { localTimestamp } from "/assets/shared/preferences.js";
import { $, node } from "/assets/shared/dom.js";
import { notice, show } from "./session.js";

function safeExternalUrl(raw) {
  if (typeof raw !== "string" || !raw) return null;
  try {
    const parsed = new URL(raw);
    if (!["http:", "https:"].includes(parsed.protocol) || parsed.username || parsed.password)
      return null;
    return parsed.href;
  } catch (_) {
    return null;
  }
}

export function createEntryLists({
  secrets,
  available,
  open,
  controls,
}) {
  async function copyField(entryId, field, label) {
    if (!available()) return;
    const token = secrets.ticket();
    const current = secrets.entries.get(entryId);
    const value = current && !current.error ? current.plain?.[field] : "";
    if (!value || !secrets.valid(token)) return;
    try {
      if (!navigator.clipboard?.writeText) throw new Error("clipboard unavailable");
      await navigator.clipboard.writeText(value);
      if (secrets.valid(token)) notice("已复制" + label + "。网页不能撤回系统剪贴板历史。");
    } catch (_) {
      if (secrets.valid(token)) show(new Error("浏览器未允许复制，请打开条目手动复制。"));
    }
  }
  function render() {
    const list = $("entry-list");
    const focused = list.contains(document.activeElement) ? document.activeElement.dataset : null;
    list.replaceChildren();
    if (!secrets.unlocked) return;
    const query = $("search").value.toLocaleLowerCase(),
      tag = $("tag-filter").value.trim().toLocaleLowerCase();
    let count = 0;
    for (const [id, record] of secrets.entries) {
      if (record.error) {
        const li = node("li", "无法认证解密 · " + id + "；未显示为可编辑的空条目。");
        li.className = "error";
        list.append(li);
        continue;
      }
      const p = record.plain;
      if (
        query &&
        ![p.title, p.username, p.url, p.note, ...p.tags].some((v) =>
          v.toLocaleLowerCase().includes(query),
        )
      )
        continue;
      if (tag && !p.tags.some((v) => v.toLocaleLowerCase() === tag)) continue;
      const row = node("li"),
        button = node("button", p.title || "未命名条目");
      button.type = "button";
      button.dataset.entryId = id;
      button.dataset.entryAction = "open";
      button.onclick = () => open(id, button).catch(show);
      row.append(
        button,
        node("span", [p.username, p.url, p.tags.join(" · ")].filter(Boolean).join(" · ")),
      );
      const actions = node("div", "", "entry-quick-actions");
      actions.className = "entry-quick-actions";
      if (p.username) {
        const copyUser = node("button", "复制用户名");
        copyUser.type = "button";
        copyUser.dataset.entryId = id;
        copyUser.dataset.entryAction = "copy-user";
        copyUser.onclick = () => copyField(id, "username", "用户名").catch(show);
        actions.append(copyUser);
      }
      if (p.password) {
        const copyPass = node("button", "复制密码");
        copyPass.type = "button";
        copyPass.dataset.entryId = id;
        copyPass.dataset.entryAction = "copy-password";
        copyPass.onclick = () => copyField(id, "password", "密码").catch(show);
        actions.append(copyPass);
      }
      const href = safeExternalUrl(p.url);
      if (href) {
        const openUrl = node("a", "打开网址");
        openUrl.dataset.entryId = id;
        openUrl.dataset.entryAction = "link";
        openUrl.href = href;
        openUrl.target = "_blank";
        openUrl.rel = "noopener noreferrer";
        actions.append(openUrl);
      }
      if (actions.children.length) row.append(actions);
      list.append(row);
      count++;
    }
    if (!count && !list.children.length) list.append(node("li", "没有匹配的条目。"));
    controls();
    if (focused?.entryId) {
      const replacement = [...list.querySelectorAll("[data-entry-id]")].find((control) =>
        control.dataset.entryId === focused.entryId && control.dataset.entryAction === focused.entryAction);
      (replacement || $("new-entry")).focus();
    }
  }
  return {
    render,
  };
}
