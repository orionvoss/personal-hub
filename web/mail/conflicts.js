import { $, node } from "/assets/shared/dom.js";
import { on, show, status } from "./session.js";
const groups = {
  draft: [
    ["来源与回复方式", ["account_id", "mode", "source_message_id"]],
    ["收件人", ["to", "cc", "bcc"]],
    ["主题", ["subject"]],
    ["正文", ["body_text"]],
    ["附件", ["attachments"]],
    ["标签", ["tags"]],
    ["关联", ["links"]],
  ],
  message: [
    ["标签", ["tags"]],
    ["Hub 归档", ["archived"]],
    ["关联", ["links"]],
  ],
  account: [
    ["显示名称", ["label"]],
    ["启用状态", ["enabled"]],
  ],
};
export function createMailConflicts({ io }) {
  let active = null,
    serial = 0,
    busy = false;
  function reset() {
    serial++;
    active = null;
    busy = false;
    $("conflict-list").replaceChildren();
    $("conflict-detail").replaceChildren();
  }
  function controls() {
    $("load-conflicts").disabled = !io.online?.() || busy;
    for (const n of $("conflict-list").querySelectorAll("button"))
      n.disabled = !io.online?.() || busy;
    for (const n of $("conflict-detail").querySelectorAll("button,select"))
      n.disabled = !io.online?.() || busy || n.dataset.blocked === "true";
  }
  async function run(action) {
    if (!io.online() || busy) return;
    busy = true;
    controls();
    try {
      await action();
    } finally {
      busy = false;
      controls();
    }
  }
  async function list(after = "") {
    const own = io.session,
      r = await io.api("/sync/conflicts" + (after ? "?after=" + encodeURIComponent(after) : ""));
    if (own !== io.session) return;
    for (const c of r.conflicts.filter((v) => v.entity_type === "mail")) {
      const b = node("button", "邮件对象 " + c.entity_id + " · 查看共同基准和候选");
      b.onclick = () => run(() => open(c.id)).catch(show);
      $("conflict-list").append(b);
    }
    if (r.has_more) {
      const b = node("button", "继续查找下一页邮件冲突");
      b.onclick = () =>
        run(async () => {
          await list(r.next_after);
          b.remove();
        }).catch(show);
      $("conflict-list").append(b);
    } else if (!$("conflict-list").children.length)
      $("conflict-list").append(node("p", "没有待处理的 Hub 邮件草稿或整理冲突。"));
  }
  function value(s) {
    return s?.kind === "message" ? s.data?.local : s?.data;
  }
  async function open(id) {
    const own = io.session,
      ticket = ++serial,
      { conflict: c } = await io.api("/sync/conflicts/" + id);
    if (own !== io.session || ticket !== serial) return;
    if (c.entity_type !== "mail") throw new Error("不是邮件冲突。");
    active = c;
    const detail = $("conflict-detail");
    detail.replaceChildren(
      node("h3", "Hub 邮件对象 " + c.entity_id),
      node("p", "保存原共同版本及双方候选。此处只处理 Hub 草稿／整理，不执行原邮箱操作或发送。"),
    );
    const table = node("table"),
      head = node("tr"),
      row = node("tr");
    for (const [key, title] of [
      ["base", "共同旧值"],
      ["local", "本地候选"],
      ["remote", "冲突时 Hub 值"],
      ["current", "现在 Hub 值"],
    ]) {
      head.append(node("th", title));
      const cell = node("td");
      cell.dataset.label = title;
      cell.append(
        node(
          "pre",
          c[key]?.deleted
            ? "已删除"
            : c[key]
              ? JSON.stringify(value(c[key]), null, 2)
              : "不存在／无基准",
        ),
      );
      row.append(cell);
    }
    const th = node("thead"),
      body = node("tbody");
    th.append(head);
    body.append(row);
    table.append(th, body);
    detail.append(table);
    if (c.resolved) {
      detail.append(node("p", "此冲突已处理。"));
      return;
    }
    if (c.generation !== own.generation) {
      detail.append(node("p", "这是其他数据世代的候选，当前不能提交。"));
      return;
    }
    const keep = node("button", "保留现在 Hub 值");
    keep.onclick = () => run(() => decide("keep_remote")).catch(show);
    detail.append(keep);
    if (!c.base_available) {
      detail.append(node("p", "共同基准不可用。保留候选并恢复完整基线后再编辑。"));
      return;
    }
    const kind = c.local?.kind;
    if (!groups[kind]) {
      detail.append(node("p", "外部操作须通过操作记录核对，不使用普通冲突重发。"));
      return;
    }
    if (!c.current?.deleted || (kind === "draft" && !c.local?.deleted)) {
      const local = node(
        "button",
        c.current?.deleted ? "把本地草稿另建为新 Hub 草稿" : "提交完整本地候选",
      );
      local.onclick = () =>
        run(() =>
          decide(
            c.current?.deleted ? "recreate" : "submit",
            command(c, c.local?.deleted ? null : value(c.local), !!c.current?.deleted),
          ),
        ).catch(show);
      detail.append(local);
    }
    const left = value(c.local),
      right = value(c.current);
    if (left && right && !c.local.deleted && !c.current.deleted) {
      const section = node("section"),
        choices = [];
      section.append(node("h4", "逐项明确选择"));
      for (const [title, keys] of groups[kind]) {
        if (JSON.stringify(keys.map((k) => left[k])) === JSON.stringify(keys.map((k) => right[k])))
          continue;
        const label = node("label", title),
          select = node("select");
        select.append(
          new Option("请选择", ""),
          new Option("本地候选", "local"),
          new Option("现在 Hub 值", "current"),
        );
        label.append(select);
        section.append(label);
        choices.push({ keys, select });
      }
      if (choices.length) {
        const button = node("button", "提交逐项选择结果");
        button.onclick = () =>
          run(() => {
            if (choices.some((v) => !v.select.value)) throw new Error("请明确选择每个不同部分。");
            const data = structuredClone(right);
            for (const { keys, select } of choices) {
              const source = select.value === "local" ? left : right;
              for (const key of keys) data[key] = structuredClone(source[key]);
            }
            return decide("submit", command(c, data, false));
          }).catch(show);
        section.append(button);
        detail.append(section);
      }
    }
    for (const d of c.decisions || [])
      if (d.status === null && d.client_id === own.clientId) {
        const b = node("button", "继续提交此前保存的决定");
        b.onclick = () => run(() => apply(c.id, d.id)).catch(show);
        detail.append(b);
      }
  }
  function command(c, data, recreate) {
    const kind = c.local.kind;
    let operation;
    if (kind === "draft")
      operation = data
        ? { type: recreate || !c.current ? "create_draft" : "replace_draft", data }
        : { type: "delete_draft" };
    else if (kind === "message") operation = { type: "annotate", local: data };
    else
      operation = c.current
        ? { type: "update_account", label: data.label, enabled: data.enabled }
        : {
            type: "create_account",
            provider: data.provider,
            config_id: data.config_id,
            label: data.label,
          };
    return { mail_object_id: recreate ? crypto.randomUUID() : c.entity_id, operation };
  }
  async function apply(id, decisionId) {
    const own = io.session,
      r = await io.commit("/sync/conflicts/" + id + "/apply", "POST", { decision_id: decisionId });
    if (own === io.session && !io.pending) {
      await open(id);
      if (r) status("Hub 冲突决定已确认；没有执行外部发送。");
    }
  }
  async function decide(action, command) {
    const c = active,
      own = io.session;
    if (!c) return;
    const id = crypto.randomUUID(),
      body = { decision_id: id, expected_version: c.current?.version || 0, action, confirm: true };
    if (command)
      body.command = {
        ...command,
        request_id: id,
        base_version: action === "recreate" ? 0 : body.expected_version,
      };
    const r = await io.commit("/sync/conflicts/" + c.id + "/decision", "POST", body);
    if (own === io.session && r?.saved) await apply(c.id, id);
  }
  on("load-conflicts", "click", () =>
    run(async () => {
      $("conflict-list").replaceChildren();
      $("conflict-detail").replaceChildren();
      await list();
    }),
  );
  return { reset, controls };
}
