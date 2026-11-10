// Compare the saved candidates and send explicit decisions through the page's write coordinator.
import { node } from "/assets/shared/dom.js";

const labels = {
  relations:"父任务与项目关系",parent_id:"父级",primary_project_id:"主要归属",project_ids:"关联项目／时期",
  title: "标题", description: "描述", location: "地点", time: "时间区间",
  start_at: "开始", end_at: "结束", time_zone: "时区", start_date: "开始日期", end_date: "结束日期",
  content: "内容", completed: "已完成", completed_at: "完成时间", extra_plans: "其他执行时段", deadline: "截止", plan: "第一个执行时段",
  name: "名称", currencies: "币种设置", initial: "开账金额", currency: "币种",
  kind: "类型", date: "日期", minute: "时间", from: "付款端", to: "收款端", endpoint: "账户端点",
  amount: "金额", category: "分类", note: "备注", included_in_budget: "计入预算",
  month: "月份", limit: "预算", terms: "计划内容", operation: "操作", type: "方式",
  position: "重复位置", cancelled: "已取消", rule: "重复规则", exceptions: "单次例外",
  event: "默认事件", data: "内容", deleted: "已永久删除",
  source: "重复待办来源", nominal_date: "原定日期", series_version: "来源系列版本", skipped: "已跳过", ended_on: "系列结束日期",
};
const entityKeys = { record: "record_id", todo: "todo_id", event: "event_id", series: "series_id", todo_series: "todo_series_id", finance: "id", project: "project_id" };
const fieldGroups = {
  todo: [["标题", ["title"]], ["完成状态与时间", ["completed", "completed_at"]], ["跳过状态", ["skipped"]], ["截止信息", ["deadline"]], ["全部执行时段", ["plan", "extra_plans"]], ["父任务与项目关系", ["relations"]]],
  event: [["标题", ["title"]], ["描述", ["description"]], ["地点", ["location"]], ["完整时间区间与时区", ["time"]]],
  account: [["账户名称", ["name"]], ["币种、开账与起始日期", ["currencies"]]],
  transaction: [
    ["备注", ["note"]], ["分类", ["category"]], ["计入预算", ["included_in_budget"]],
    ["交易类型、日期、双端与金额", ["kind", "date", "minute", "from", "to"]],
  ],
};

function describe(value, level = 0) {
  if (value === null || value === undefined) return "无";
  if (typeof value === "boolean") return value ? "是" : "否";
  if (typeof value !== "object") return String(value);
  return Object.entries(value)
    .filter(([key]) => !["id", "version", "created_at", "updated_at", "candidate_kind"].includes(key))
    .map(([key, val]) => {
      const text = val && typeof val === "object" ? "\n" + describe(val, level + 1) : describe(val);
      return "  ".repeat(level) + (labels[key] || key) + "：" + text;
    })
    .join("\n");
}

function todoDetails(todo) {
  return {
    type: todo.source ? "set_recurring_details" : "set_scheduled_details", title: todo.title, completed: todo.completed,
    ...(todo.source ? {skipped:Boolean(todo.skipped)} : {}),
    completed_at: todo.completed_at ?? null, extra_plans: todo.extra_plans ?? [],
    deadline: todo.deadline ?? null, plan: todo.plan ?? null, relations:todo.relations ?? null,
  };
}

function canRecreate({ entity_type: kind, local }) {
  return !local.deleted && !local.candidate_kind
    && !(kind === "todo" && local.source)
    && !(kind === "todo_series" && local.data?.ended_on)
    && !(kind === "series" && local.data?.exceptions?.length)
    && !(kind === "finance" && local.kind === "account");
}

// Whole-candidate choices follow the same rules as the MCP adapter.
function candidateCommand(conflict, action) {
  const { entity_type: kind, local } = conflict;
  const command = structuredClone(conflict.command);
  if (action === "recreate") {
    command[entityKeys[kind]] = crypto.randomUUID();
    if (kind === "todo") {
      command.operation = { ...todoDetails(local), type: "create_scheduled" };
    } else if (["event", "series", "project", "todo_series"].includes(kind)) {
      command.operation.type = "create";
    }
  } else if (!local.deleted && !local.candidate_kind) {
    if (kind === "todo" && command.operation.type !== "set_skipped") command.operation = todoDetails(local);
    if (["event", "series", "project", "todo_series"].includes(kind) && command.operation.type === "create")
      command.operation.type = "replace";
  }
  return command;
}

function manualChoice(conflict) {
  const { entity_type: kind, local, current } = conflict;
  if (!current || !local || current.deleted || local.deleted || local.candidate_kind) return null;
  if (conflict.command?.operation?.type === "set_skipped") return null;
  const groups = fieldGroups[kind === "finance" ? current.kind : kind];
  if (!groups) return null;
  const left = kind === "todo" ? local : local.data;
  const right = kind === "todo" ? current : current.data;
  const section = node("div");
  section.append(node("h4", "逐项手动决定"), node("p", "每个不同部分都需要你明确选择。本页不会替你组合并发修改。"));
  const choices = [];
  for (const [title, keys] of groups) {
    const values = (snapshot) => Object.fromEntries(keys.map((key) => [key, snapshot[key]]));
    if (JSON.stringify(values(left)) === JSON.stringify(values(right))) continue;
    const label = node("label", title + " ");
    const select = node("select");
    select.setAttribute("aria-label", title + "采用哪一端");
    select.append(new Option("请选择", ""), new Option("本地候选", "local"), new Option("现在服务端值", "remote"));
    label.append(select);
    section.append(label);
    choices.push({ keys, select });
  }
  if (!choices.length) return null;
  return {
    section,
    command() {
      if (choices.some(({ select }) => !select.value)) throw new Error("请为每个不同部分作出选择。");
      const data = structuredClone(right);
      for (const { keys, select } of choices) {
        const source = select.value === "local" ? left : right;
        for (const key of keys) {
          if (source[key] === undefined) delete data[key];
          else data[key] = structuredClone(source[key]);
        }
      }
      const command = structuredClone(conflict.command);
      command.operation = kind === "todo" ? todoDetails(data) : { type: kind === "event" ? "replace" : "put", data };
      return command;
    },
  };
}

function comparison(conflict) {
  const table = node("table", undefined, "conflict-table");
  const thead = node("thead"), tbody = node("tbody"), head = node("tr"), row = node("tr");
  const columns = [
    ["共同旧值", conflict.base], ["本地候选", conflict.local],
    ["冲突时服务端值", conflict.remote], ["现在服务端值", conflict.current],
  ];
  for (const [title, value] of columns) {
    head.append(node("th", title));
    const cell = node("td");
    cell.dataset.label = title;
    cell.append(node("pre", describe(value)));
    row.append(cell);
  }
  thead.append(head);
  tbody.append(row);
  table.append(thead, tbody);
  return table;
}

export function mountConflicts(io, { openTodo } = {}) {
  const panel = node("section", undefined, "conflict-panel");
  panel.setAttribute("aria-label", "并发修改待确认");
  const message = node("p"), list = node("div"), detail = node("div");
  const load = node("button", "查看待处理冲突");
  panel.append(
    node("h2", "并发修改待确认"),
    node("p", "同一对象的并发修改均保留候选。请比较后明确决定；永久删除的原 ID 不会恢复。"),
    load, message, list, detail,
  );
  document.querySelector("main").append(panel);
  let active = null;

  async function run(action) {
    const own = io.session;
    if (!own || io.accessing || io.pending || io.busy || io.loading || io.preparing || active) {
      message.textContent = "请先登录并处理当前操作。";
      return;
    }
    const ticket = {};
    active = ticket;
    load.disabled = true;
    try {
      await action(own);
    } catch (error) {
      if (own === io.session) message.textContent = error.message || String(error);
    } finally {
      if (active === ticket) {
        active = null;
        load.disabled = false;
      }
    }
  }

  async function open(own, id) {
    const path = "/sync/conflicts/" + id;
    const { conflict } = await io.api(path);
    if (own !== io.session) return;
    const { current, entity_type: kind } = conflict;
    const version = current?.version ?? 0;
    const sameGeneration = conflict.generation === own.generation;
    const canDecide = sameGeneration && !conflict.resolved && Number.isSafeInteger(version);
    detail.replaceChildren(node("h3", kind + " · " + conflict.entity_id));
    if (kind === "material") {
      const link = node("a", "前往资料比较完整候选");
      link.href = "/materials#conflicts";
      detail.append(node("p", "资料的正文、分类、标签和文件引用在专用页面逐字段核对。"), link);
      return;
    }
    if (kind === "mail") {
      const link = node("a", "前往邮件核对草稿与本地整理");
      link.href = "/mail#conflicts";
      detail.append(node("p", "邮件来源状态和本地编辑分别处理；外部发送结果请在邮件任务中核对。"), link);
      return;
    }
    if (kind === "vault" || conflict.browser_required) {
      const link = node("a", "前往密码库解锁并处理");
      link.href = "/vault#conflicts";
      detail.append(node("p", "密码库候选须在专用网页本地解密；此处仅显示对象身份和版本。"), link);
      return;
    }
    if (!conflict.base_available) detail.append(node("p", "共同基准不可用。请恢复完整基线后重新编辑；本地候选仍保留。"));
    if (!sameGeneration) detail.append(node("p", "这是另一数据世代的候选，仅供核对。"));
    if (!Number.isSafeInteger(version)) detail.append(node("p", "版本超出网页的精确整数范围，请使用 MCP 核对。"));
    const original = node("details");
    original.append(node("summary", "查看原操作"), node("pre", JSON.stringify(conflict.command, null, 2)));
    detail.append(
      comparison(conflict),
      original,
      node("p", "此次查看的服务端版本：" + version + "。提交前会再次校验，其他端的新修改会阻止本次提交。"),
      node("p", "待办按完整候选提交。系列、计划、调整与账期仍按原操作处理关联。需要组合内容时，请逐项明确选择或通过正式编辑另作决定。"),
    );
    if (Object.hasOwn(conflict, "occurrence_local")) {
      detail.append(node("h4", "这一次待办的候选与实际记录"),
        node("p", "下表对比拟建立的任务、冲突时已有的任务和现在的任务。系列操作不会覆盖实际任务；请先核对，再打开实际任务按其版本处理。"),
        comparison({base:null,local:conflict.occurrence_local,remote:conflict.occurrence_remote,current:conflict.occurrence_current}));
      if (conflict.occurrence_current && !conflict.occurrence_current.deleted && openTodo) {
        const open = node("button", "打开这次实际任务");
        open.onclick = () => run(() => openTodo(conflict.occurrence_current.id));
        detail.append(open);
      }
    }

    async function apply(decisionId) {
      const applied = await io.commit(path + "/apply", "POST", { decision_id: decisionId }, async () => {
        await io.refresh();
        return "处理结果已确认。";
      });
      if (own !== io.session) return;
      if (io.pending) {
        message.textContent = "处理结果尚未确认，请按原请求重试。";
        return;
      }
      await open(own, id);
      if (own === io.session) {
        message.textContent = applied ? "处理结果已确认。" : "处理未成功，请核对决定及最新候选。";
      }
    }

    async function decide(action, command) {
      const decisionId = crypto.randomUUID();
      const decision = { decision_id: decisionId, expected_version: version, action, confirm: true };
      if (action !== "keep_remote") {
        decision.command = command ?? candidateCommand(conflict, action);
        decision.command.request_id = decisionId;
        decision.command.base_version = action === "recreate" ? 0 : version;
      }
      const saved = await io.commit(path + "/decision", "POST", decision, () => "处理决定已保存。");
      if (own !== io.session) return;
      if (!saved?.saved) {
        message.textContent = io.pending
          ? "处理决定的结果尚未确认。请按原请求重试，或重新查看已保存的决定。"
          : "处理决定未保存，请核对页面提示。";
        return;
      }
      message.textContent = "处理决定已保存。正在提交；刷新后也可继续核对这个决定。";
      await apply(decisionId);
    }

    const keep = node("button", "保留服务端内容");
    keep.disabled = !canDecide;
    keep.onclick = () => run(() => decide("keep_remote"));
    const recreate = current?.deleted === true;
    const local = node("button", recreate ? "将本地候选另建为新记录" : "提交本地候选");
    const unsupported = recreate && !canRecreate(conflict);
    local.disabled = !canDecide || !conflict.base_available || unsupported;
    local.onclick = () => run(() => decide(recreate ? "recreate" : "submit"));
    detail.append(keep, local);
    if (unsupported) {
      detail.append(node("p", "重复待办来源、已结束系列、系列例外、账户身份或复杂操作须按正常业务入口另建并逐项核对。原候选仍可查看。"));
    }
    const manual = manualChoice(conflict);
    if (manual) {
      const button = node("button", "提交逐项选择的结果");
      button.disabled = !canDecide || !conflict.base_available;
      button.onclick = () => run(() => decide("submit", manual.command()));
      manual.section.append(button);
      detail.append(manual.section);
    }
    for (const decision of conflict.decisions) {
      const text = decision.status === null ? "尚未确认，可按原决定继续"
        : decision.status === 200 ? "已确认" : "提交未成功，请重新查看并另作决定";
      detail.append(node("p", "已保存的决定：" + text));
      if (canDecide && decision.status === null && decision.client_id === own.clientId) {
        const button = node("button", "继续提交此前决定");
        button.onclick = () => run(() => apply(decision.id));
        detail.append(button);
      }
    }
  }

  async function page(own, after = "") {
    const query = after ? "?after=" + encodeURIComponent(after) : "";
    const result = await io.api("/sync/conflicts" + query);
    if (own !== io.session) return;
    for (const conflict of result.conflicts) {
      const button = node("button", conflict.entity_type + " · " + conflict.entity_id + "：查看双方候选");
      button.onclick = () => run((session) => open(session, conflict.id));
      list.append(button);
    }
    message.textContent = result.conflicts.length ? "所有并发修改均需手动处理。" : "没有待处理冲突。";
    if (result.has_more) {
      const more = node("button", "下一页冲突");
      more.onclick = () => run(async (session) => {
        await page(session, result.next_after);
        more.remove();
      });
      list.append(more);
    }
  }

  function reset() {
    active = null;
    load.disabled = false;
    message.textContent = "";
    list.replaceChildren();
    detail.replaceChildren();
  }
  load.onclick = () => run((own) => {
    list.replaceChildren();
    detail.replaceChildren();
    return page(own);
  });
  return { reset };
}
