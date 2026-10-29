const weekdays = ["一", "二", "三", "四", "五", "六", "日"];
export function ruleSummary(rule) {
  if (!rule) return "单次事件";
  const unit = { daily: "天", weekly: "周", monthly: "月", yearly: "年" }[rule.frequency];
  let text = "每 " + rule.interval + " " + unit;
  if (rule.frequency === "weekly")
    text += " · " + rule.weekdays.map((d) => "周" + weekdays[d - 1]).join("、");
  if (rule.ending.type === "count") text += " · 共 " + rule.ending.count + " 次（含起始）";
  else if (rule.ending.type === "until") text += " · 至 " + rule.ending.date + "（包含）";
  else text += " · 不结束";
  return text;
}
