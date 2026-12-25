import { addDays, isoWeekday } from "./dates";
import type { RecurrenceFrequency, RecurrenceRule } from "./types";

export const WEEKDAY_LABELS = ["一", "二", "三", "四", "五", "六", "日"] as const;
const UNITS: Record<RecurrenceFrequency, string> = {
  daily: "天",
  weekly: "周",
  monthly: "个月",
  yearly: "年",
};
const SINGLE: Record<RecurrenceFrequency, string> = {
  daily: "每天",
  weekly: "每周",
  monthly: "每月",
  yearly: "每年",
};

export const MAX_NEW_INTERVAL = 11;

export function intervalLabel(
  frequency: RecurrenceFrequency,
  interval: number,
): string {
  return interval === 1 ? SINGLE[frequency] : `每 ${interval} ${UNITS[frequency]}`;
}

export function buildIntervalOptions(
  frequency: RecurrenceFrequency,
  savedInterval: number | undefined | null,
  currentValue: string,
): { value: string; label: string }[] {
  const options = Array.from({ length: MAX_NEW_INTERVAL }, (_, index) => {
    const interval = index + 1;
    return {
      value: String(interval),
      label: intervalLabel(frequency, interval),
    };
  });
  if (savedInterval && savedInterval > MAX_NEW_INTERVAL) {
    options.push({
      value: String(savedInterval),
      label: `${intervalLabel(frequency, savedInterval)}（历史间隔）`,
    });
  }
  if (
    currentValue &&
    !options.some((option) => option.value === currentValue)
  ) {
    const numeric = Number(currentValue);
    options.push({
      value: currentValue,
      label: Number.isFinite(numeric)
        ? `${intervalLabel(frequency, numeric)}（原值）`
        : `${currentValue}（原值）`,
    });
  }
  return options;
}

export function canSaveInterval(
  value: string | number,
  savedInterval?: number | null,
): boolean {
  const interval = Number(value);
  return (
    Number.isInteger(interval) &&
    interval >= 1 &&
    (interval <= MAX_NEW_INTERVAL ||
      (savedInterval !== undefined &&
        savedInterval !== null &&
        interval === savedInterval))
  );
}

export function ruleSummary(rule: RecurrenceRule | undefined | null): string {
  if (!rule) return "单次事件";
  if (!rule.interval) return "请选择重复间隔";
  let text = intervalLabel(rule.frequency, rule.interval);
  if (rule.frequency === "weekly") {
    const sorted = [...rule.weekdays].sort((a, b) => a - b);
    if (sorted.length === 1 && rule.interval === 1 && sorted[0] !== undefined) {
      text += WEEKDAY_LABELS[sorted[0] - 1] ?? "";
    } else if (sorted.length > 0) {
      text += ` · ${sorted.map((d) => `周${WEEKDAY_LABELS[d - 1]}`).join("、")}`;
    }
  }
  if (rule.ending.type === "count") {
    text += ` · 共 ${rule.ending.count} 次（含起始）`;
  } else if (rule.ending.type === "until") {
    text += ` · 至 ${rule.ending.date}（包含）`;
  } else {
    text += " · 不结束";
  }
  return text;
}

export function alignDateToWeekdays(
  anchorDate: string,
  weekdays: number[],
): string {
  if (!anchorDate || weekdays.length === 0) return anchorDate;
  const anchorWeekday = isoWeekday(anchorDate);
  const offset = Math.min(...weekdays.map((n) => (n - anchorWeekday + 7) % 7));
  return addDays(anchorDate, offset);
}

export function toggleWeeklyDay({
  currentDays,
  suggested,
  toggledDay,
  anchorDate,
}: {
  currentDays: number[];
  suggested: boolean;
  toggledDay: number;
  anchorDate: string;
}): { weekdays: number[]; suggested: boolean; alignedDate: string } {
  let next: number[];
  if (suggested) {
    next = [toggledDay];
  } else if (currentDays.includes(toggledDay)) {
    const remaining = currentDays.filter((d) => d !== toggledDay);
    next = remaining.length > 0 ? remaining : [toggledDay];
  } else {
    next = [...currentDays, toggledDay].sort((a, b) => a - b);
  }
  const alignedDate = anchorDate
    ? alignDateToWeekdays(anchorDate, next)
    : anchorDate;
  return { weekdays: next, suggested: false, alignedDate };
}

export function syncWeeklyAnchorDate({
  newDate,
  isWeekly,
  suggested,
  currentDays,
}: {
  newDate: string;
  isWeekly: boolean;
  suggested: boolean;
  currentDays: number[];
}): {
  anchor: string;
  weekdays: number[];
  suggested: boolean;
  alignedDate: string;
} {
  if (!newDate) {
    return {
      anchor: newDate,
      weekdays: currentDays,
      suggested,
      alignedDate: newDate,
    };
  }
  if (!isWeekly || suggested || currentDays.length === 0) {
    return {
      anchor: newDate,
      weekdays: [isoWeekday(newDate)],
      suggested: true,
      alignedDate: newDate,
    };
  }
  return {
    anchor: newDate,
    weekdays: currentDays,
    suggested: false,
    alignedDate: alignDateToWeekdays(newDate, currentDays),
  };
}
