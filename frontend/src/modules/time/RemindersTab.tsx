import { Bell, BellOff, Trash2 } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { StatusBanner } from "@/components/ui/toast";
import type { TodoOccurrence } from "@/core/types";
import type { TimeDisplay } from "./dates";
import type {
  CalendarEventItem,
  ReminderItem,
  ReminderSettings,
} from "./types";

export interface RemindersTabProps {
  settings: ReminderSettings;
  hasSession: boolean;
  permission: NotificationPermission | "unsupported";
  displayed: ReminderItem[];
  sourceInfo: { start: string; end: string; zone: string } | null;
  announcement: string;
  dataWarning: string;
  persistenceWarning: string;
  time: TimeDisplay;
  onToggleEnabled: () => void;
  onSaveOffsets: (rawValue: string) => number[];
  onRequestPermission: () => void;
  onClearDisplayed: () => void;
  onOpenEvent: (event: CalendarEventItem) => void;
  onOpenTodo: (id: string) => void;
  onOpenOccurrence: (item: TodoOccurrence) => void;
}

export function RemindersTab({
  settings,
  hasSession,
  permission,
  displayed,
  sourceInfo,
  announcement,
  dataWarning,
  persistenceWarning,
  time,
  onToggleEnabled,
  onSaveOffsets,
  onRequestPermission,
  onClearDisplayed,
  onOpenEvent,
  onOpenTodo,
  onOpenOccurrence,
}: RemindersTabProps) {
  const [offsetsInput, setOffsetsInput] = useState(
    settings.offsets.join(", "),
  );
  const [prevOffsetsKey, setPrevOffsetsKey] = useState(
    settings.offsets.join(", "),
  );
  const [error, setError] = useState("");
  const [savedHint, setSavedHint] = useState("");

  const propKey = settings.offsets.join(", ");
  if (prevOffsetsKey !== propKey) {
    setPrevOffsetsKey(propKey);
    setOffsetsInput(propKey);
  }

  const delivery =
    permission === "granted"
      ? "页内提醒与系统通知"
      : `页内提醒；系统通知${
          permission === "denied"
            ? "被拒绝，可在浏览器站点设置中更改"
            : permission === "unsupported"
              ? "不受此浏览器支持"
              : "尚未授权"
        }`;

  const running = !settings.enabled
    ? "已关闭"
    : !hasSession
      ? "已启用，等待登录"
      : !sourceInfo
        ? "已启用，等待日历加载"
        : "已启用";

  const statusText =
    `${running} · ${delivery}` +
    (sourceInfo
      ? ` · 范围 ${sourceInfo.start} 至 ${sourceInfo.end}（不含结束日），${sourceInfo.zone}`
      : "") +
    (dataWarning ? `。${dataWarning}` : "") +
    (persistenceWarning ? `。${persistenceWarning}` : "");

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    setError("");
    setSavedHint("");
    try {
      const next = onSaveOffsets(offsetsInput);
      setOffsetsInput(next.join(", "));
      setSavedHint(`已保存提前分钟：${next.join(", ")}`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "提前分钟格式无效。");
    }
  };

  return (
    <div className="space-y-4">
      <Card className="space-y-4 p-4 sm:p-5">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <div>
            <h2 className="text-base font-semibold tracking-tight text-ink">
              本浏览器提醒
            </h2>
            <p role="status" className="mt-1 text-xs text-ink-muted">
              {statusText}
            </p>
          </div>
          <Button
            variant={settings.enabled ? "secondary" : "primary"}
            size="sm"
            aria-pressed={settings.enabled}
            onClick={onToggleEnabled}
            className="shrink-0"
          >
            {settings.enabled ? (
              <>
                <BellOff />
                <span>停用本浏览器提醒</span>
              </>
            ) : (
              <>
                <Bell />
                <span>启用本浏览器提醒</span>
              </>
            )}
          </Button>
        </div>

        <form
          onSubmit={handleSubmit}
          className="flex flex-col gap-2.5 border-t border-line-subtle pt-4 sm:flex-row sm:items-end"
        >
          <div className="min-w-0 flex-1 space-y-1 sm:max-w-xs">
            <label
              htmlFor="hub-reminder-offsets"
              className="text-xs font-medium text-ink-secondary"
            >
              提前分钟（最多 3 项）
            </label>
            <Input
              id="hub-reminder-offsets"
              type="text"
              inputMode="numeric"
              maxLength={24}
              value={offsetsInput}
              placeholder="5, 0"
              onChange={(e) => {
                setOffsetsInput(e.target.value);
                if (error) setError("");
                if (savedHint) setSavedHint("");
              }}
            />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button type="submit" variant="primary" size="sm">
              保存提前时间
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={permission === "granted" || permission === "unsupported"}
              onClick={onRequestPermission}
            >
              {permission === "granted" ? "系统通知已获准" : "允许系统通知"}
            </Button>
          </div>
        </form>

        <p className="text-[11px] leading-relaxed text-ink-muted">
          例如 15, 5, 0；0 表示到点提醒，每项为 0–10080
          分钟。提醒事件开始、未完成任务每个计划开始及截止。日期节点、日期截止、全天活动和全天任务在工作台时区当天
          09:00 提醒。
        </p>

        <details className="text-[11px] text-ink-muted">
          <summary className="cursor-pointer hover:text-ink-secondary">
            提醒范围与浏览器限制
          </summary>
          <div className="mt-1.5 space-y-1 leading-relaxed">
            <p>
              仅检查当前日历范围、类别和关键词筛选中的内容；未显示的日期与类别不保证提醒。页面关闭后不提醒，后台定时可能受浏览器限制；回到页面最多补查最近
              5 分钟。启用或更改提前时间不补历史提醒。设置仅对本浏览器生效，暂不提供逐项覆盖。
            </p>
            <p>
              系统通知需要单独允许；不支持或拒绝权限时仍显示页内提醒。浏览器存储被清理后设置与去重记录会重置。
            </p>
          </div>
        </details>

        {error ? (
          <StatusBanner tone="error" className="px-3 py-2 text-xs">
            {error}
          </StatusBanner>
        ) : null}

        {savedHint ? (
          <StatusBanner tone="success" className="px-3 py-2 text-xs">
            {savedHint}
          </StatusBanner>
        ) : null}
      </Card>

      <Card className="p-4 sm:p-5">
        <div className="mb-3 flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-ink-secondary">
            {displayed.length > 0
              ? `本页最近 ${displayed.length} 条提醒`
              : "提醒记录"}
          </span>
          <Button
            variant="ghost"
            size="sm"
            disabled={displayed.length === 0}
            onClick={onClearDisplayed}
          >
            <Trash2 />
            <span>清除已显示提醒</span>
          </Button>
        </div>

        <p role="status" aria-live="polite" className="sr-only">
          {announcement}
        </p>

        {displayed.length === 0 ? (
          <EmptyState
            icon={<Bell />}
            title="暂无本页提醒"
            description="启用本浏览器提醒并保持当前已登录页面运行。"
          />
        ) : (
          <ul
            aria-label="日程提醒列表"
            className="divide-y divide-line-subtle/80 overflow-hidden rounded-xl border border-line-subtle bg-input/45"
          >
            {displayed.map((item) => {
              const when = time.parts(new Date(item.at).toISOString(), item.zone);
              return (
                <li key={`${item.key}:${item.due}`}>
                  <button
                    type="button"
                    disabled={!hasSession}
                    onClick={() => {
                      if (!hasSession) return;
                      if (item.occurrence) onOpenOccurrence(item.occurrence);
                      else if (item.todoId) onOpenTodo(item.todoId);
                      else if (item.event) onOpenEvent(item.event);
                    }}
                    className="flex w-full cursor-pointer flex-col gap-0.5 px-4 py-3 text-left transition-colors hover:bg-surface-hover disabled:opacity-45"
                  >
                    <strong className="text-[13px] font-medium text-ink">
                      {item.kind} · {item.title}
                    </strong>
                    <span className="text-xs text-ink-muted tabular-nums">
                      {when.date} {when.time.slice(0, 5)} · {item.zone} ·{" "}
                      {item.lead ? `提前 ${item.lead} 分钟` : "到点提醒"}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </Card>
    </div>
  );
}
