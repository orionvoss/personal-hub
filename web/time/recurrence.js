const weekdays = ["一", "二", "三", "四", "五", "六", "日"];
const units = { daily: "天", weekly: "周", monthly: "个月", yearly: "年" };
const single = { daily: "每天", weekly: "每周", monthly: "每月", yearly: "每年" };
const maxNewInterval = 11;

function intervalLabel(frequency, interval) {
  return interval === 1 ? single[frequency] : "每 " + interval + " " + units[frequency];
}

export function setIntervalOptions(select, frequency, savedInterval, value = select.value) {
  const options = Array.from({ length: maxNewInterval }, (_, index) => {
    const interval = index + 1;
    return new Option(intervalLabel(frequency, interval), interval, interval === 1);
  });
  if (savedInterval > maxNewInterval)
    options.push(new Option(intervalLabel(frequency, savedInterval) + "（历史间隔）", savedInterval));
  const selected = String(value);
  if (selected && !options.some((option) => option.value === selected))
    options.push(new Option(intervalLabel(frequency, selected) + "（原草稿值）", selected));
  select.replaceChildren(...options);
  select.value = selected;
}

export function canSaveInterval(value, savedInterval) {
  const interval = Number(value);
  return Number.isInteger(interval) && interval >= 1 &&
    (interval <= maxNewInterval || interval === savedInterval);
}

export function ruleSummary(rule) {
  if (!rule) return "单次事件";
  if (!rule.interval) return "请选择重复间隔";
  let text = intervalLabel(rule.frequency, rule.interval);
  if (rule.frequency === "weekly")
    text += " · " + rule.weekdays.map((d) => "周" + weekdays[d - 1]).join("、");
  if (rule.ending.type === "count") text += " · 共 " + rule.ending.count + " 次（含起始）";
  else if (rule.ending.type === "until") text += " · 至 " + rule.ending.date + "（包含）";
  else text += " · 不结束";
  return text;
}
