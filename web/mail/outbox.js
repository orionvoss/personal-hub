import { $, node } from "/assets/shared/dom.js";
import { objects, current, validateMail } from "./snapshot.js";
import { on, show, status } from "./session.js";
import { recipientSummary } from "./compose-data.js";
import { renderMailOperationNotice } from "./workspace.js";
const labels = {
  sync: "同步原邮箱",
  save_draft: "保存到原邮箱草稿",
  send: "发送邮件",
  set_read: "更新已读状态",
  move: "移动邮件",
  delete: "删除原邮箱邮件",
};
const states = {
  queued: "已建立，等待明确执行",
  in_flight: "执行中",
  accepted: "原邮箱已接受，尚未确认送达",
  confirmed: "已核对完成",
  failed: "失败",
  unknown: "结果未知，禁止自动重发",
  conflict: "原邮箱内容已变化，需重新核对",
  cancelled: "已取消",
};
export function createOutbox({ io, accountLabel, changed, openIndependentDraft }) {
  let timer = null,
    epoch = 0;
  function reset() {
    epoch++;
    clearTimeout(timer);
    timer = null;
    $("operations").replaceChildren();
    renderMailOperationNotice([]);
  }
  function controls() {
    $("operations")
      .querySelectorAll("button")
      .forEach((b) => {
        b.disabled = b.dataset.localDraft === "true" ? !io.available() : !io.online();
      });
    $("refresh-operations").disabled = !io.session || io.busy || io.accessing || io.preparing;
  }
  async function queue(accountId, action, { execute = true } = {}) {
    if (!io.online()) return;
    const own = io.session;
    const result = await io.commit("/mail/operations", "POST", {
      request_id: crypto.randomUUID(),
      id: crypto.randomUUID(),
      base_version: 0,
      account_id: accountId,
      action,
      confirm: true,
    });
    if (own !== io.session || !result) return;
    if (execute) await run(result.mail);
    return result.mail;
  }
  async function run(snapshot) {
    if (!io.online() || snapshot.data.state !== "queued") return;
    const result = await io.commit("/mail/operations/" + snapshot.id + "/execute", "POST", {
      request_id: crypto.randomUUID(),
      base_version: snapshot.version,
      confirm: true,
    });
    if (result) {
      status("任务已明确启动。原邮箱结果由操作记录核对；不承诺已送达。");
      schedule();
    }
    return result;
  }
  async function resolve(snapshot, resolution) {
    if (!io.online()) return;
    const label = {
      mark_sent: "确认已在原邮箱核对为已发送",
      mark_not_sent: "确认已核对未发送／未执行成功",
      cancel: "取消尚未执行任务",
    }[resolution];
    if (!confirm(label + "？这不会再次调用原邮箱发送接口。")) return;
    await io.commit("/mail/operations/" + snapshot.id + "/resolve", "POST", {
      request_id: crypto.randomUUID(),
      base_version: snapshot.version,
      resolution,
      confirm: true,
    });
  }
  async function retry(snapshot) {
    if (!io.online()) return;
    const data = snapshot.data;
    if (data.action.type !== "send") return;
    if (
      !confirm("原发送可能已经成功，再次发送可能产生重复邮件。确认建立新的发送任务并再发送一次？")
    )
      return;
    await queue(data.account_id, {
      type: "send",
      draft_id: data.action.draft_id,
      draft_version: data.action.draft_version,
      retry_of: snapshot.id,
      duplicate_warning_ack: true,
    });
  }
  function render() {
    renderMailOperationNotice(objects(io, "operation"));
    const list = $("operations");
    list.replaceChildren();
    for (const s of objects(io, "operation")
      .sort((a, b) => b.id.localeCompare(a.id))) {
      const d = s.data,
        row = node("article"),
        buttons = node("div", undefined, "actions");
      const hosted = current(io, d.account_id)?.data.provider === "hosted";
      row.dataset.attention = String(["unknown", "conflict", "failed"].includes(d.state));
      row.append(
        node("strong", labels[d.action.type] + " · " + accountLabel(d.account_id)),
        node("p", states[d.state]),
        node("small", "操作 " + s.id + " · 版本 " + s.version),
      );
      const delivery = {
        smtp_queued: "邮件服务器已接管，等待 SMTP 投递。",
        smtp_deferred: "临时投递失败，邮件服务器将继续重试。",
        smtp_partial_failure: "部分收件人永久失败；其余仍在投递或等待重试。请查看退信，勿整封重复发送。",
        smtp_delivered: "所有收件人的下一跳 SMTP 已接受；不代表已读或保证进入收件箱。",
        smtp_failed: "投递永久失败或超时；部分收件人可能已成功，请查看退信后只对失败地址另写邮件。",
        smtp_unobserved: "暂时无法取得完整投递证据，请核对邮件服务器队列与退信。",
      }[d.phase];
      if (delivery) row.append(node("p", delivery));
      if (d.frozen_draft)
        row.append(
          node(
            "p",
            recipientSummary(d.frozen_draft) +
              " · " +
              d.frozen_draft.subject,
          ),
        );
      if (d.error) row.append(node("p", "提示：" + d.error, "error"));
      if (d.remote_draft_id) row.append(node("p", "原邮箱草稿身份：" + d.remote_draft_id, "meta"));
      const add = (label, fn, localDraft = false) => {
        const b = node("button", label);
        if (localDraft) b.dataset.localDraft = "true";
        b.onclick = () => Promise.resolve(fn()).catch(show);
        buttons.append(b);
      };
      if (d.state === "queued") {
        add("明确执行此任务", () => run(s));
        add("取消任务", () => resolve(s, "cancel"));
      }
      if (["unknown", "accepted"].includes(d.state) && d.action.type === "send") {
        add("我已核对：已发送", () => resolve(s, "mark_sent"));
      }
      if (d.state === "unknown") {
        add("我已核对：未成功", () => resolve(s, "mark_not_sent"));
      }
      if (["unknown", "failed"].includes(d.state) && d.action.type === "send" && !hosted)
        add("再次发送（可能重复）", () => retry(s));
      if (hosted && ["unknown", "failed"].includes(d.state) && d.action.type === "send" && d.frozen_draft)
        add("核对地址并另建草稿", () => openIndependentDraft(s), true);
      if (
        d.state === "conflict" &&
        ["send", "save_draft"].includes(d.action.type) &&
        d.frozen_draft
      ) {
        row.append(node("p", "原远端草稿和原冲突保留；另建的是独立新邮件，不会自动保存或发送。"));
        add("用此内容另建独立草稿", () => openIndependentDraft(s), true);
      }
      if (["unknown", "accepted", "conflict"].includes(d.state))
        add("只同步原邮箱以便核对", () => queue(d.account_id, { type: "sync" }));
      row.append(buttons);
      list.append(row);
    }
    if (!list.children.length) list.append(node("p", "暂无操作记录。保存草稿不会建立发送任务。"));
    controls();
    schedule();
  }
  function schedule() {
    clearTimeout(timer);
    timer = null;
    if (
      !io.session ||
      io.session.offline ||
      document.hidden ||
      !objects(io, "operation").some((s) => s.data.state === "in_flight")
    )
      return;
    const serial = epoch;
    timer = setTimeout(async () => {
      if (serial !== epoch) return;
      if (io.busy || io.accessing || io.preparing || io.pending) {
        schedule();
        return;
      }
      try {
        await io.refresh();
        changed?.();
      } catch (e) {
        show(e);
      }
      if (serial === epoch) schedule();
    }, 2500);
  }
  on("refresh-operations", "click", () => io.refresh());
  document.addEventListener("visibilitychange", schedule);
  return { queue, run, reset, controls, render, schedule };
}
