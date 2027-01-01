import { Archive, ArchiveRestore, FolderOpen, Mail, Search, SlidersHorizontal, Trash2 } from "lucide-react";
import { useRef, type FormEvent } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import { formatMailTimestamp, messageTime } from "./order";
import { HUB_ARCHIVE, HUB_INBOX, HUB_TRASH, HUB_UNREAD } from "./types";
import type {
  MailAccountData,
  MailFilter,
  MailMessageSnapshot,
  MailSelectionAction,
} from "./types";

const READ_OPTIONS: SelectOption[] = [
  { value: "", label: "全部状态" },
  { value: "false", label: "未读" },
  { value: "true", label: "已读" },
];

const ARCHIVE_OPTIONS: SelectOption[] = [
  { value: "", label: "全部归档" },
  { value: "false", label: "未归档" },
  { value: "true", label: "已归档" },
];

export function MailListPane({
  messages,
  view,
  heading,
  scope,
  trashCount,
  selection,
  onSelection,
  onAction,
  onEmpty,
  selectedMessageId,
  hasMore,
  loading,
  disabled,
  offline,
  statusText,
  appliedChips,
  queryDraft,
  tagDraft,
  readDraft,
  archiveDraft,
  displayZone,
  accountFor,
  accountLabel,
  onQueryChange,
  onTagChange,
  onReadChange,
  onArchiveChange,
  onSearchSubmit,
  onClearFilters,
  onLoadMore,
  onSelectMessage,
  onShowFolders,
}: {
  messages: MailMessageSnapshot[];
  view: string;
  heading: string;
  scope?: string;
  trashCount: number;
  selection: Set<string> | null;
  onSelection: (value: Set<string> | null) => void;
  onAction: (action: MailSelectionAction, rows: MailMessageSnapshot[]) => void;
  onEmpty: () => void;
  selectedMessageId: string | null;
  hasMore: boolean;
  loading: boolean;
  disabled: boolean;
  offline: boolean;
  statusText: string;
  appliedChips: string[];
  queryDraft: string;
  tagDraft: string;
  readDraft: MailFilter["is_read"];
  archiveDraft: MailFilter["archived"];
  displayZone: string;
  accountFor: (id: string) => MailAccountData | null | undefined;
  accountLabel: (id: string) => string;
  onQueryChange: (value: string) => void;
  onTagChange: (value: string) => void;
  onReadChange: (value: MailFilter["is_read"]) => void;
  onArchiveChange: (value: MailFilter["archived"]) => void;
  onSearchSubmit: () => void;
  onClearFilters: () => void;
  onLoadMore: () => void;
  onSelectMessage: (snapshot: MailMessageSnapshot) => void;
  onShowFolders: () => void;
}) {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const queryInputRef = useRef<HTMLInputElement>(null);
  const locked = disabled || loading || offline;
  const trash = view === HUB_TRASH;
  const fixedArchive = view === HUB_INBOX || view === HUB_ARCHIVE;
  const chosen = messages.filter((m) => selection?.has(m.id));
  const toggle = (id: string) => {
    const next = new Set(selection);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    onSelection(next);
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    onSearchSubmit();
  };

  return (
    <section
      aria-label="邮件列表"
      className="hub-mail-pane-list flex min-w-0 flex-col border-b border-line-subtle lg:border-r lg:border-b-0"
    >
      <div className="flex items-center justify-between gap-2 px-3.5 pt-3 pb-2">
        <h2
          ref={headingRef}
          tabIndex={-1}
          title={scope ? `${heading} · ${scope}` : heading}
          className="min-w-0 truncate text-[13px] font-semibold text-ink outline-none"
        >
          {trash ? "Hub 回收站" : heading}
          {!trash && scope && <span className="ml-2 text-xs font-normal text-ink-secondary">{scope}</span>}
        </h2>
        <Button
          variant="outline"
          size="sm"
          className="hub-mail-mobile-only h-7 px-2 text-xs"
          onClick={onShowFolders}
        >
          <FolderOpen />
          <span>邮箱与文件夹</span>
        </Button>
      </div>

      <form
        onSubmit={handleSubmit}
        autoComplete="off"
        className="space-y-2.5 border-b border-line-subtle px-3.5 pb-3"
      >
        <div className="flex items-center gap-2">
          <Input
            ref={queryInputRef}
            type="search"
            maxLength={256}
            value={queryDraft}
            disabled={disabled || loading}
            placeholder="搜索主题、地址或正文…"
            aria-label="搜索已同步内容"
            leadingIcon={<Search />}
            onChange={(e) => onQueryChange(e.target.value)}
          />
          <Button
            type="submit"
            variant="secondary"
            size="md"
            disabled={disabled || loading}
          >
            查找
          </Button>
        </div>

        <details className="rounded-lg border border-line-subtle/80 bg-input/40 px-2.5 py-1.5 text-xs">
          <summary className="flex cursor-pointer list-none items-center gap-1.5 py-0.5 font-medium text-ink-secondary hover:text-ink">
            <SlidersHorizontal className="size-3.5 text-ink-muted" />
            <span>筛选邮件</span>
          </summary>
          <div className="mt-2.5 grid grid-cols-2 gap-2">
            <div className="space-y-1">
              <label
                htmlFor="mail-filter-read"
                className="block text-[11px] text-ink-muted"
              >
                已读状态
              </label>
              <Select
                id="mail-filter-read"
                aria-label="已读状态"
                value={view === HUB_UNREAD ? "false" : readDraft}
                options={READ_OPTIONS}
                disabled={disabled || loading || view === HUB_UNREAD}
                onValueChange={(next) =>
                  onReadChange(next as MailFilter["is_read"])
                }
              />
            </div>
            <div className="space-y-1">
              <label
                htmlFor="mail-filter-archive"
                className="block text-[11px] text-ink-muted"
              >
                Hub 归档
              </label>
              <Select
                id="mail-filter-archive"
                aria-label="Hub 归档"
                value={fixedArchive ? (view === HUB_ARCHIVE ? "true" : "false") : archiveDraft}
                options={ARCHIVE_OPTIONS}
                disabled={disabled || loading || fixedArchive}
                onValueChange={(next) =>
                  onArchiveChange(next as MailFilter["archived"])
                }
              />
            </div>
            <div className="col-span-2 space-y-1">
              <label
                htmlFor="mail-filter-tag"
                className="block text-[11px] text-ink-muted"
              >
                精确标签（回车或点击查找生效）
              </label>
              <Input
                id="mail-filter-tag"
                maxLength={64}
                value={tagDraft}
                disabled={disabled || loading}
                placeholder="输入完整标签名…"
                onChange={(e) => onTagChange(e.target.value)}
              />
            </div>
          </div>
          <p className="mt-2 text-[11px] leading-relaxed text-ink-muted">
            最新优先。已发邮件按发送时间，其余按收件时间；主时间缺失时使用另一时间。
          </p>
        </details>

        {appliedChips.length > 0 ? (
          <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
            <div className="flex min-w-0 flex-wrap items-center gap-1.5">
              {appliedChips.map((chip) => (
                <Badge key={chip} variant="accent" className="max-w-full">
                  <span className="truncate" title={chip}>{chip}</span>
                </Badge>
              ))}
            </div>
            <Button
              variant="ghost"
              size="sm"
              className="h-6 px-2 text-[11px] text-ink-secondary"
              disabled={disabled || loading}
              onClick={() => {
                onClearFilters();
                queryInputRef.current?.focus();
              }}
            >
              清除筛选
            </Button>
          </div>
        ) : null}
      </form>

      {trash && (
        <div className="flex flex-wrap items-center justify-between gap-1 bg-input/40 px-3.5 py-2 text-xs text-ink-secondary">
          <div className="min-w-0 leading-relaxed">
            <div className="truncate font-medium text-ink" title={scope}>{scope ?? "全部邮箱"}</div>
            <span>移入 30 天后自动彻底删除</span>
          </div>
          {!selection && trashCount > 0 && (
            <Button size="sm" variant="ghost" className="h-7 px-1.5 text-danger" disabled={locked} onClick={onEmpty}>
              清空回收站
            </Button>
          )}
        </div>
      )}
      <div className="flex flex-wrap items-center justify-between gap-1 border-b border-line-subtle/60 px-3.5 py-1.5 text-[11px] text-ink-secondary">
        {selection ? (
          <label className="flex cursor-pointer items-center gap-2 py-1">
            <input type="checkbox" className="size-4 accent-accent" disabled={locked}
              checked={chosen.length === messages.length}
              onChange={(e) => onSelection(new Set(e.target.checked ? messages.map((m) => m.id) : []))} />
            全选已加载的 {messages.length} 封
          </label>
        ) : (
          <span role="status" aria-live="polite">
            {statusText || (offline ? "离线副本 · 最新优先" : "准备就绪")}
          </span>
        )}
        {messages.length > 0 && (
          <Button variant={selection ? "ghost" : "outline"} size="sm" className="h-7 px-2"
            disabled={locked && !selection} onClick={() => onSelection(selection ? null : new Set())}>
            {selection ? "取消多选" : "多选"}
          </Button>
        )}
        {selection && (
          <div className="flex w-full flex-wrap items-center gap-1 py-1 [&_button]:gap-1 [&_button]:px-1.5">
            <span className="mr-auto tabular-nums text-ink" role="status">已选 {chosen.length} 封</span>
            {!trash && chosen.some((row) => !row.data?.local.archived) && (
              <Button size="sm" variant="secondary" disabled={locked} onClick={() => onAction("archive", chosen)}>
                <Archive />归档
              </Button>
            )}
            {!trash && chosen.some((row) => row.data?.local.archived) && (
              <Button size="sm" variant="secondary" disabled={locked} onClick={() => onAction("unarchive", chosen)}>
                <ArchiveRestore />取消归档
              </Button>
            )}
            {trash && (
              <Button size="sm" variant="secondary" disabled={locked || !chosen.length} onClick={() => onAction("restore", chosen)}>
                恢复
              </Button>
            )}
            <Button size="sm" variant="destructive" disabled={locked || !chosen.length}
              onClick={() => onAction(trash ? "purge" : "trash", chosen)}>
              <Trash2 />{trash ? "彻底删除" : "删除"}
            </Button>
          </div>
        )}
      </div>

      <div className="min-h-[220px] flex-1 overflow-y-auto lg:max-h-[calc(74dvh-165px)]">
        {loading && messages.length === 0 ? (
          <div className="space-y-2 p-3">
            <Skeleton className="h-16 w-full rounded-lg" />
            <Skeleton className="h-16 w-full rounded-lg" />
            <Skeleton className="h-16 w-full rounded-lg" />
          </div>
        ) : messages.length === 0 ? (
          <div className="p-4">
            <EmptyState
              icon={<Mail />}
              title="没有匹配的邮件"
              description={
                appliedChips.length > 0
                  ? "可清除筛选条件后重新查看已同步邮件。"
                  : trash ? "回收站为空。" : "当前范围内没有邮件。"
              }
              action={
                appliedChips.length > 0 ? (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={disabled || loading}
                    onClick={onClearFilters}
                  >
                    清除筛选
                  </Button>
                ) : null
              }
            />
          </div>
        ) : (
          <ul className="divide-y divide-line-subtle/80">
            {messages.map((snapshot) => {
              const data = snapshot.data;
              if (!data) return null;
              const isSelected = selectedMessageId === snapshot.id;
              const isUnread = !data.local.read;
              const { timestamp, label, fallback } = messageTime(
                data,
                accountFor(data.account_id),
              );
              const metaItems = [
                accountLabel(data.account_id),
                data.remote_missing ? "原邮箱已不存在" : "",
                data.content_complete ? "" : "内容不完整",
                data.local.archived ? "Hub 已归档" : "",
                ...data.local.tags,
              ].filter(Boolean);

              return (
                <li
                  key={snapshot.id}
                  data-message-id={snapshot.id}
                  data-unread={String(isUnread)}
                  data-selected={String(isSelected)}
                  className={cn(
                    "relative flex transition-colors",
                    (selection ? selection.has(snapshot.id) : isSelected)
                      ? "bg-accent-soft/55"
                      : "hover:bg-surface-hover/80",
                  )}
                >
                  {selection ? (
                    <label className="flex shrink-0 cursor-pointer items-start pt-3 pl-3.5">
                      <input type="checkbox" className="size-4 accent-accent"
                        aria-label={`选择：${data.subject || "无主题"}`}
                        disabled={locked} checked={selection.has(snapshot.id)} onChange={() => toggle(snapshot.id)} />
                    </label>
                  ) : isSelected ? (
                    <span
                      aria-hidden="true"
                      className="absolute inset-y-0 left-0 w-[3px] bg-accent"
                    />
                  ) : null}
                  <button
                    type="button"
                    aria-current={isSelected ? "true" : undefined}
                    disabled={Boolean(selection && locked)}
                    onClick={() => selection ? toggle(snapshot.id) : onSelectMessage(snapshot)}
                    className="block min-w-0 flex-1 cursor-pointer px-3.5 py-2.5 text-left focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                  >
                    <div className="flex items-start gap-1.5">
                      {isUnread ? (
                        <Badge
                          variant="accent"
                          className="mt-0.5 shrink-0 px-1.5 py-0 text-[10px]"
                        >
                          未读
                        </Badge>
                      ) : null}
                      <span
                        className={cn(
                          "min-w-0 flex-1 break-words text-[13px] leading-snug text-ink",
                          isUnread ? "font-semibold" : "font-normal",
                        )}
                      >
                        {data.subject || "（无主题）"}
                      </span>
                    </div>

                    <div className="mt-1.5 flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5 text-[11px] text-ink-muted">
                      <span
                        className="min-w-0 truncate"
                        title={data.from?.address || "未知发件人"}
                      >
                        {data.from?.name || data.from?.address || "未知发件人"}
                      </span>
                      <time
                        dateTime={timestamp ?? undefined}
                        title={
                          timestamp
                            ? `${label} ${timestamp} · ${displayZone}${fallback ? " · 主时间缺失，使用备用时间" : ""}`
                            : "收件与已发时间都缺失，排在列表末尾"
                        }
                        className="shrink-0 whitespace-nowrap tabular-nums"
                      >
                        {timestamp
                          ? `${label} · ${formatMailTimestamp(timestamp, displayZone)}`
                          : "无时间"}
                      </time>
                    </div>

                    {metaItems.length > 0 ? (
                      <p className="mt-1 truncate text-[11px] text-ink-muted/90" title={metaItems.join(" · ")}>
                        {metaItems.join(" · ")}
                      </p>
                    ) : null}
                  </button>
                </li>
              );
            })}
          </ul>
        )}

        {hasMore ? (
          <div className="border-t border-line-subtle p-3">
            <Button
              variant="outline"
              size="sm"
              className="w-full"
              disabled={disabled || loading}
              onClick={onLoadMore}
            >
              {loading ? "加载中…" : "下一页邮件"}
            </Button>
          </div>
        ) : null}
      </div>
    </section>
  );
}
