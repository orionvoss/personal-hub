import { $, node } from "/assets/shared/dom.js";
import { status } from "./session.js";
import { mountDeepLink } from "/assets/shared/references.js";
import { createReferenceList } from "/assets/domains.js";
import { validateMail } from "./snapshot.js";

// Bounded read-only views for account, folder, message, draft and operation targets.
export function createMailReference({ io, accounts, messages, targetPanel, targetLinks }) {
  const targetReferences = createReferenceList({ io, container: targetLinks });
  function reset() {
    targetReferences.reset();
    targetPanel.replaceChildren();
    targetPanel.hidden = true;
  }
  function mount() {
    mountDeepLink(io, {
      allowed: ["object"],
      show: (error) => status(error.message, true),
      open: async (_kind, id) => {
        const own = io.session,
          snapshot = own.offline
            ? own.state.get("mail:" + id)
            : (await io.api("/mail/objects/" + id)).mail;
        if (own !== io.session) return;
        if (!snapshot || snapshot.deleted || snapshot.id !== id)
          throw new Error("这项邮件对象已删除，或未在本机缓存。");
        validateMail(snapshot);
        if (snapshot.kind === "message") {
          await messages.open(snapshot);
          if (own === io.session) $("message-detail").scrollIntoView({ block: "start" });
          return;
        }
        const d = snapshot.data,
          lines = [],
          title = {
            account: "来源邮箱",
            folder: "邮件文件夹",
            draft: "Hub 邮件草稿",
            operation: "邮件操作记录",
          }[snapshot.kind];
        let links = [];
        if (snapshot.kind === "account")
          lines.push(
            d.label,
            d.address || "尚未绑定邮箱地址",
            "来源：" + ({ graph: "Outlook", gmail: "Gmail", hosted: "自建域名邮箱" }[d.provider]),
            "连接状态：" +
              ({
                ready: "已授权",
                authorization_required: "需要授权",
                expired: "授权已过期",
                error: "连接错误",
                disconnected: "已断开",
              }[d.status] || d.status),
            "启用：" + (d.enabled ? "是" : "否"),
            "上次同步：" + (d.last_sync_at || "尚未同步"),
          );
        else if (snapshot.kind === "folder") {
          if (d.remote_missing) throw new Error("此原邮箱文件夹已不存在，引用仍保留。");
          lines.push(
            d.display_name,
            "来源邮箱：" + accounts.label(d.account_id),
            "原邮箱文件夹 ID：" + d.remote_id,
          );
        }
        if (d.error) lines.push("提示：" + d.error);
        targetPanel.replaceChildren(
          node("h2", title),
          node("p", "只读查看 · 版本 " + snapshot.version + " · " + snapshot.id, "meta"),
          node("pre", lines.join("\n")),
          node("h3", "关联"),
          targetLinks,
        );
        targetReferences.render(links);
        targetPanel.hidden = false;
        targetPanel.scrollIntoView({ block: "start" });
      },
    });
  }
  return { controls() {}, reset, mount };
}
