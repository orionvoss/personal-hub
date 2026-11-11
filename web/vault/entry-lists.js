import { $, node } from "/assets/shared/dom.js";
import { show } from "./session.js";

// Rendering owns its late-result guard; decrypted values remain in the unlock session.
export function createEntryLists({
  io,
  secrets,
  drafts,
  available,
  open,
  restore,
  controls,
  changed,
}) {
  let renderSerial = 0;
  async function renderDrafts() {
    const serial = ++renderSerial,
      own = io.session;
    const records = await drafts.list();
    if (serial !== renderSerial || own !== io.session) return;
    const list = $("draft-list");
    list.replaceChildren();
    $("draft-count").textContent = own && records.length ? "（" + records.length + "）" : "";
    if (!own) return;
    for (const record of records) {
      const row = node("li"),
        label = node(
          "span",
          "加密草稿 · " +
            record.entityId +
            " · 原版本 " +
            (record.baseSnapshot?.version || 0) +
            " · " +
            (record.deleted ? "删除候选" : "未提交") +
            " · " +
            new Date(record.savedAt).toLocaleString(),
        );
      row.append(label);
      const restoreButton = node("button", "解锁后恢复草稿");
      restoreButton.onclick = () => restore(record).catch(show);
      const removeButton = node("button", "删除本机草稿");
      removeButton.onclick = async () => {
        if (!available()) return;
        if (!confirm("只删除此本机加密草稿？服务器条目不变。")) return;
        await drafts.remove(record.id, record.revision);
        await renderDrafts();
      };
      row.append(restoreButton, removeButton);
      list.append(row);
    }
    if (!records.length) list.append(node("li", "暂无本机加密草稿。"));
    controls();
    changed?.();
  }
  function render() {
    const list = $("entry-list");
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
      button.onclick = () => open(id).catch(show);
      row.append(
        button,
        node("span", [p.username, p.url, p.tags.join(" · ")].filter(Boolean).join(" · ")),
      );
      list.append(row);
      count++;
    }
    if (!count && !list.children.length) list.append(node("li", "没有匹配的条目。"));
    controls();
  }
  return {
    render,
    renderDrafts,
    invalidate() {
      renderSerial++;
    },
  };
}
