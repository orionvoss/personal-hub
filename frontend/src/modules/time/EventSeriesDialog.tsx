import {
  ChevronLeft,
  ChevronRight,
  Edit3,
  RotateCcw,
  RotateCw,
  Search,
  X,
} from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { StatusBanner } from "@/components/ui/toast";
import type { WorkspaceIO } from "@/core/types";
import type { TimeDisplay } from "./dates";
import { ruleSummary } from "./recurrence";
import type {
  CalendarEventItem,
  EventSeriesExceptionsResponse,
  EventSeriesListResponse,
  EventSeriesSummary,
} from "./types";
import {
  safeInteger,
  timeErrorMessage,
  trimUnicodeWhitespace,
} from "./validation";

export interface EventSeriesDialogProps {
  open: boolean;
  io: WorkspaceIO;
  time: TimeDisplay;
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  reloadNonce: number;
  externalError: string | null;
  onClose: () => void;
  onEditSeries: (series: CalendarEventItem) => void;
  onCommitRestore: (
    path: string,
    body: Record<string, unknown>,
    seriesId: string,
    hasDefaultTime: boolean,
  ) => void;
  onRetryPending: () => void;
}

export function EventSeriesDialog({
  open,
  io,
  time,
  busy,
  isPendingWrite,
  offline,
  reloadNonce,
  externalError,
  onClose,
  onEditSeries,
  onCommitRestore,
  onRetryPending,
}: EventSeriesDialogProps) {
  const titleId = useId();
  const [keywordInput, setKeywordInput] = useState("");
  const [appliedQuery, setAppliedQuery] = useState("");
  const [seriesRows, setSeriesRows] = useState<EventSeriesSummary[]>([]);
  const [pageIndex, setPageIndex] = useState(0);
  const [cursors, setCursors] = useState<string[]>([""]);
  const [nextAfter, setNextAfter] = useState("");
  const [hasMore, setHasMore] = useState(false);
  const [detail, setDetail] = useState<EventSeriesExceptionsResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [localError, setLocalError] = useState("");
  const [restoreTarget, setRestoreTarget] = useState<{
    seriesId: string;
    version: number;
    position: number;
    nominalDate: string;
    hasDefaultTime: boolean;
  } | null>(null);
  const serialRef = useRef(0);

  const listSerial = useRef(0);
  const [listLoading, setListLoading] = useState(false);
  const appliedReload = useRef(reloadNonce);

  const loadPage = useCallback(
    async (cursor: string, queryText: string, targetPageIndex: number) => {
      const own = io.session;
      if (!own) return;
      const ticket = ++listSerial.current;
      setListLoading(true);
      setLocalError("");
      try {
        const params = new URLSearchParams({ limit: "25", q: queryText });
        if (cursor) params.set("after", cursor);
        const result = await io.api<EventSeriesListResponse>(
          `/event-series?${params}`,
        );
        if (own !== io.session || ticket !== listSerial.current) return;
        result.series.forEach((s) => safeInteger(s.version));
        setSeriesRows(result.series);
        setNextAfter(result.next_after);
        setHasMore(result.has_more);
        setPageIndex(targetPageIndex);
      } catch (error) {
        if (own === io.session && ticket === listSerial.current) {
          setLocalError(timeErrorMessage(error));
        }
      } finally {
        if (ticket === listSerial.current) setListLoading(false);
      }
    },
    [io],
  );

  const loadDetail = useCallback(
    async (id: string) => {
      const own = io.session;
      if (!own) return;
      const ticket = ++serialRef.current;
      setLoading(true);
      setLocalError("");
      try {
        const result = await io.api<EventSeriesExceptionsResponse>(
          `/event-series/${id}/exceptions`,
        );
        if (own !== io.session || ticket !== serialRef.current) return;
        safeInteger(result.series.version);
        setDetail(result);
        setSeriesRows((prev) =>
          prev.map((row) =>
            row.id === id
              ? {
                  ...row,
                  version: result.series.version,
                  title: result.series.data.event.title,
                  rule: result.series.data.rule,
                  exception_count: result.series.data.exceptions.length,
                }
              : row,
          ),
        );
      } catch (error) {
        if (own === io.session && ticket === serialRef.current) {
          setLocalError(timeErrorMessage(error));
        }
      } finally {
        if (ticket === serialRef.current) setLoading(false);
      }
    },
    [io],
  );

  useEffect(() => {
    if (!open || !io.session) return;
    queueMicrotask(() => {
      void loadPage("", "", 0);
    });
  }, [open, io.session, loadPage]);

  useEffect(() => {
    if (!open || appliedReload.current === reloadNonce || !detail?.series.id) return;
    appliedReload.current = reloadNonce;
    queueMicrotask(() => {
      void loadDetail(detail.series.id);
    });
  }, [open, reloadNonce, detail?.series.id, loadDetail]);

  const blocked = busy || listLoading || loading || isPendingWrite || !io.session;
  const trimmedQuery = trimUnicodeWhitespace(appliedQuery);
  const errorText = localError || externalError || "";

  const handleSearch = (event: FormEvent) => {
    event.preventDefault();
    if (blocked) return;
    setAppliedQuery(keywordInput);
    setCursors([""]);
    setDetail(null);
    void loadPage("", keywordInput, 0);
  };

  const handleClear = () => {
    if (blocked) return;
    setKeywordInput("");
    setAppliedQuery("");
    setCursors([""]);
    setDetail(null);
    void loadPage("", "", 0);
  };

  const handleNext = () => {
    if (blocked || !hasMore) return;
    const nextIndex = pageIndex + 1;
    setCursors((prev) => {
      const copy = [...prev];
      copy[nextIndex] = nextAfter;
      return copy;
    });
    void loadPage(nextAfter, appliedQuery, nextIndex);
  };

  const handlePrev = () => {
    if (blocked || pageIndex === 0) return;
    const prevIndex = pageIndex - 1;
    void loadPage(cursors[prevIndex] ?? "", appliedQuery, prevIndex);
  };

  const handleConfirmRestore = () => {
    if (!restoreTarget || blocked || offline) return;
    const target = restoreTarget;
    setRestoreTarget(null);
    onCommitRestore(
      `/event-series/${target.seriesId}/instances/${target.position}/restore`,
      { request_id: crypto.randomUUID(), base_version: target.version },
      target.seriesId,
      target.hasDefaultTime,
    );
  };

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) {
            serialRef.current++;
            listSerial.current++;
            onClose();
          }
        }}
        title="重复系列管理"
        description="独立于日历范围、类别和查找；包含窗口内没有可见实例或已全部取消的活系列。列表每页 25 项。"
        titleId={titleId}
        className="w-[min(720px,calc(100vw-24px))]"
        footer={
          <Button variant="secondary" size="sm" onClick={onClose}>
            返回日历
          </Button>
        }
      >
        <div className="space-y-4">
          <form
            onSubmit={handleSearch}
            className="flex flex-col gap-2 sm:flex-row sm:items-center"
          >
            <Input
              type="search"
              maxLength={256}
              disabled={blocked}
              value={keywordInput}
              placeholder="查找活系列（匹配 ID、默认标题、描述、地点）"
              aria-label="查找活系列"
              leadingIcon={<Search />}
              onChange={(e) => setKeywordInput(e.target.value)}
            />
            <div className="flex shrink-0 items-center gap-2">
              <Button type="submit" variant="primary" size="sm" disabled={blocked}>
                查找系列
              </Button>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                disabled={blocked}
                onClick={handleClear}
              >
                <X />
                <span>清除系列查找</span>
              </Button>
            </div>
          </form>

          <p className="text-xs text-ink-muted tabular-nums">
            第 {pageIndex + 1} 页 · {seriesRows.length} 个活系列 ·{" "}
            {hasMore ? "还有下一页" : "已到末页"} ·{" "}
            {trimmedQuery ? `查找「${trimmedQuery}」` : "全部活系列"}
          </p>

          <div className="max-h-56 space-y-1.5 overflow-y-auto rounded-xl border border-line-subtle bg-input/50 p-2">
            {seriesRows.length === 0 ? (
              <p className="py-6 text-center text-xs text-ink-muted">
                {listLoading ? "正在加载…" : "没有符合查找条件的活系列。"}
              </p>
            ) : (
              seriesRows.map((row) => {
                const active = detail?.series.id === row.id;
                return (
                  <button
                    key={row.id}
                    type="button"
                    disabled={blocked}
                    onClick={() => void loadDetail(row.id)}
                    className={`flex w-full cursor-pointer flex-col gap-0.5 rounded-lg border px-3 py-2 text-left transition-colors disabled:opacity-45 ${
                      active
                        ? "border-accent/55 bg-accent-soft/45"
                        : "border-line-subtle bg-surface hover:border-line-strong hover:bg-surface-hover"
                    }`}
                  >
                    <span className="text-[13px] font-medium text-ink">
                      {row.title}
                    </span>
                    <span className="text-[11px] text-ink-muted tabular-nums">
                      系列 {row.id} · {ruleSummary(row.rule)} ·{" "}
                      {row.exception_count} 条例外
                    </span>
                  </button>
                );
              })
            )}
          </div>

          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={blocked || pageIndex === 0}
              onClick={handlePrev}
            >
              <ChevronLeft />
              <span>上一页系列</span>
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={blocked || !hasMore}
              onClick={handleNext}
            >
              <span>下一页系列</span>
              <ChevronRight />
            </Button>
          </div>

          {detail ? (
            <section className="space-y-3 rounded-xl border border-line-subtle bg-surface p-4">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0 space-y-1">
                  <h3 className="text-sm font-semibold text-ink break-words">
                    {detail.series.data.event.title} · 系列 {detail.series.id} ·
                    版本 {detail.series.version}
                  </h3>
                  <p className="text-xs text-ink-secondary">
                    {ruleSummary(detail.series.data.rule)} ·{" "}
                    {detail.series.data.exceptions.length} 条例外 ·{" "}
                    {detail.series.data.exceptions.length > 0
                      ? "整组时间与规则锁定"
                      : "无例外，可编辑整组时间与规则"}
                  </p>
                  <p className="text-xs text-ink-muted break-words">
                    默认安排：
                    {time.managedTimeLabel(detail.series.data.event.time)}
                    {detail.series.data.event.location
                      ? ` · 地点：${detail.series.data.event.location}`
                      : ""}
                    {detail.series.data.event.description
                      ? ` · 描述：${detail.series.data.event.description}`
                      : ""}
                  </p>
                </div>
                <div className="flex shrink-0 flex-wrap gap-2">
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => {
                      const s = detail.series;
                      onEditSeries({
                        id: s.id,
                        series_id: s.id,
                        version: s.version,
                        scope: "series",
                        data: s.data.event,
                        rule: s.data.rule,
                        exceptions: s.data.exceptions,
                      });
                    }}
                  >
                    <Edit3 />
                    <span>编辑整个系列</span>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={blocked}
                    onClick={() => void loadDetail(detail.series.id)}
                  >
                    <RotateCw />
                    <span>载入最新系列与例外</span>
                  </Button>
                </div>
              </div>

              <div className="space-y-2 border-t border-line-subtle pt-3">
                <h4 className="text-xs font-semibold text-ink-secondary">
                  单次修改、改期与取消
                </h4>
                <p className="text-[11px] leading-relaxed text-ink-muted">
                  原发生位置按系列时区标识，改期仍保持同一身份。恢复会撤销该位置的例外，采用当前系列默认内容。若默认规则遇
                  DST 缺口，则合法地没有实例；其他例外仍保留并继续锁定整组时间与规则。
                </p>

                {detail.series.data.exceptions.length === 0 ? (
                  <p className="rounded-lg border border-dashed border-line-subtle py-4 text-center text-xs text-ink-muted">
                    当前没有单次例外。
                  </p>
                ) : (
                  <div className="space-y-2">
                    {detail.series.data.exceptions.map((exception) => {
                      const pos = detail.positions.find(
                        (p) => p.position === exception.position,
                      );
                      return (
                        <div
                          key={exception.position}
                          className="flex flex-col gap-2 rounded-lg border border-line-subtle bg-input/65 p-3 sm:flex-row sm:items-start sm:justify-between"
                        >
                          <div className="min-w-0 space-y-1 text-xs">
                            <div className="flex flex-wrap items-center gap-2">
                              <strong className="font-medium text-ink tabular-nums">
                                原发生位置 {exception.position} ·{" "}
                                {pos?.nominal_date ?? ""}
                              </strong>
                              <Badge
                                variant={
                                  exception.cancelled ? "destructive" : "warning"
                                }
                              >
                                {exception.cancelled ? "已取消" : "已改期／修改"}
                              </Badge>
                            </div>
                            <p className="text-ink-muted">
                              {pos?.default_time
                                ? `原安排：${time.managedTimeLabel(pos.default_time)}`
                                : "默认规则在该位置没有实例（DST 缺口）。"}
                            </p>
                            <p className="text-ink-secondary break-words">
                              {exception.cancelled
                                ? "当前：已取消"
                                : exception.data
                                  ? `当前：${exception.data.title} · ${time.managedTimeLabel(exception.data.time)}`
                                  : "当前：已修改"}
                            </p>
                            {!exception.cancelled && exception.data?.location ? (
                              <p className="text-ink-muted break-words">
                                地点：{exception.data.location}
                              </p>
                            ) : null}
                            {!exception.cancelled && exception.data?.description ? (
                              <p className="text-ink-muted break-words">
                                描述：{exception.data.description}
                              </p>
                            ) : null}
                          </div>
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={blocked || offline}
                            onClick={() =>
                              setRestoreTarget({
                                seriesId: detail.series.id,
                                version: detail.series.version,
                                position: exception.position,
                                nominalDate: pos?.nominal_date ?? "",
                                hasDefaultTime: Boolean(pos?.default_time),
                              })
                            }
                            className="shrink-0"
                          >
                            <RotateCcw />
                            <span>恢复该次原安排</span>
                          </Button>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </section>
          ) : null}

          {errorText ? (
            <StatusBanner tone="error" className="px-3 py-2 text-xs">
              {errorText}
            </StatusBanner>
          ) : null}

          {isPendingWrite ? (
            <Button
              variant="primary"
              size="sm"
              disabled={busy || offline}
              onClick={onRetryPending}
            >
              <RotateCw />
              <span>重试此原请求</span>
            </Button>
          ) : null}
        </div>
      </Dialog>

      <AlertDialog
        open={Boolean(restoreTarget)}
        onOpenChange={(next) => {
          if (!next) setRestoreTarget(null);
        }}
        title="恢复该次原安排？"
        description={
          restoreTarget
            ? `将撤销原发生位置 ${restoreTarget.position}（${restoreTarget.nominalDate}）的单次例外，恢复采用系列当前默认安排。`
            : ""
        }
        confirmLabel="确认恢复"
        busy={busy}
        onConfirm={handleConfirmRestore}
      />
    </>
  );
}
