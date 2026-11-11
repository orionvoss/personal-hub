// Finance-specific conflict candidates; amounts and both endpoints stay one choice.
export const labels = {
  name: "名称",
  currencies: "币种设置",
  initial: "开账金额",
  currency: "币种",
  date: "日期",
  minute: "时间",
  from: "付款端",
  to: "收款端",
  endpoint: "账户端点",
  amount: "金额",
  category: "分类",
  note: "备注",
  included_in_budget: "计入预算",
  month: "月份",
  limit: "预算",
  terms: "计划内容",
};

const fieldGroups = {
  account: [["账户名称", ["name"]], ["币种、开账与起始日期", ["currencies"]]],
  transaction: [
    ["备注", ["note"]], ["分类", ["category"]], ["计入预算", ["included_in_budget"]],
    ["交易类型、日期、双端与金额", ["kind", "date", "minute", "from", "to"]],
  ],
};

export function canRecreate({ local }) {
  return local.kind !== "account";
}

export function candidateCommand(command, _conflict, action, newId) {
  if (action === "recreate") command.id = newId;
  return command;
}

export function manualFields({ local, current, command }) {
  if (command?.operation?.type === "set_skipped") return null;
  const groups = fieldGroups[current.kind];
  if (!groups) return null;
  return { groups, left: local.data, right: current.data };
}

export function mergedOperation(data) {
  return { type: "put", data };
}
