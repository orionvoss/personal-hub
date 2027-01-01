import {
  Archive,
  ArchiveRestore,
  ArrowLeft,
  ChevronDown,
  Download,
  ExternalLink,
  Mail,
  MailCheck,
  MailOpen,
  MessageSquare,
  Paperclip,
  RefreshCw,
  Tag,
  Trash2,
  Undo2,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { ReferenceList } from "@/components/references/ReferenceList";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import type { WorkspaceIO } from "@/core/types";
import { cn } from "@/lib/utils";
import { readSafeHtml, saveDownloadedFile } from "./content";
import { formatMailTimestamp, orderMessages } from "./order";
import type {
  MailAccountData,
  MailAttachmentAvailability,
  MailContentPayload,
  MailMessageSnapshot,
  MailSelectionAction,
} from "./types";
import { formatBytesCompact, mailFailure } from "./validation";

const AVAILABILITY_LABELS: Record<MailAttachmentAvailability, string> = {
  stored: "已保存",
  reference: "外部引用",
  missing: "来源内容缺失",
  too_large: "附件超限",
};

const HEX_TICKET_RE = /^[a-f0-9]{64}$/;

interface PreviewState {
  key: string;
  view: "text" | "loading" | "html";
  ticket: string | null;
  externalImages: boolean;
  notice: string;
  noticeError: boolean;
}

const DEFAULT_PREVIEW: PreviewState = {
  key: "",
  view: "text",
  ticket: null,
  externalImages: false,
  notice: "",
  noticeError: false,
};

export interface MailReadingDetail {
  mail: MailMessageSnapshot;
  content: MailContentPayload;
}

export function MailReadingPane({
  io,
  binary,
  detail,
  loadingSnapshot,
  loadingError,
  loadingNotCached,
  allMessages,
  displayZone,
  available,
  online,
  offline,
  accountFor,
  accountLabel,
  folderLabel,
  onBackToList,
  onRetryBody,
  onToggleRead,
  onAction,
  onOpenLocalEditor,
  onOpenMessage,
  onNotify,
}: {
  io: WorkspaceIO;
  binary: ((path: string) => Promise<Response>) | null;
  detail: MailReadingDetail | null;
  loadingSnapshot: MailMessageSnapshot | null;
  loadingError: string | null;
  loadingNotCached: boolean;
  allMessages: MailMessageSnapshot[];
  displayZone: string;
  available: boolean;
  online: boolean;
  offline: boolean;
  accountFor: (id: string) => MailAccountData | null | undefined;
  accountLabel: (id: string) => string;
  folderLabel: (id: string) => string | undefined;
  onBackToList: () => void;
  onRetryBody: () => void;
  onToggleRead: (read: boolean) => void;
  onAction: (action: MailSelectionAction, rows: MailMessageSnapshot[]) => void;
  onOpenLocalEditor: () => void;
  onOpenMessage: (snapshot: MailMessageSnapshot) => void;
  onNotify: (tone: "success" | "error", message: string) => void;
}) {
  const [previewState, setPreviewState] = useState<PreviewState>(DEFAULT_PREVIEW);
  const [downloadBusy, setDownloadBusy] = useState<string | null>(null);
  const previewSerialRef = useRef(0);
  useEffect(() => {
    const serial = previewSerialRef;
    return () => { serial.current++; };
  }, []);
  const subjectRef = useRef<HTMLHeadingElement>(null);
  const requestHeadingRef = useRef<HTMLHeadingElement>(null);
  const activeKey = detail ? `${detail.mail.id}:${detail.mail.version}` : "";

  const parsedHtml = useMemo(() => {
    const html = detail?.content.html || "";
    return html ? readSafeHtml(html) : null;
  }, [detail]);

  const threadMessages = useMemo(() => {
    const data = detail?.mail.data;
    if (!data?.thread_id) return [];
    const matching = allMessages.filter(
      (item) =>
        item.data?.account_id === data.account_id &&
        Boolean(item.data?.trashed_at) === Boolean(data.trashed_at) &&
        item.data?.thread_id === data.thread_id,
    );
    return orderMessages(matching, accountFor);
  }, [detail, allMessages, accountFor]);

  useEffect(() => {
    if (loadingSnapshot) {
      requestHeadingRef.current?.focus({ preventScroll: true });
    } else if (detail) {
      subjectRef.current?.focus({ preventScroll: true });
    }
  }, [loadingSnapshot, detail]);

  // Synchronously force plain-text mode whenever message changes, goes offline, or HTML exceeds 4 MiB.
  const canPreviewHtml = Boolean(parsedHtml && !parsedHtml.oversize);
  const effectivePreview: PreviewState =
    !offline &&
    canPreviewHtml &&
    previewState.key === activeKey
      ? previewState
      : {
          ...DEFAULT_PREVIEW,
          key: activeKey,
          notice: parsedHtml?.oversize
            ? "HTML 超过预览大小上限，可以阅读纯文本。"
            : previewState.key === activeKey
              ? previewState.notice
              : "",
          noticeError:
            !parsedHtml?.oversize && previewState.key === activeKey
              ? previewState.noticeError
              : false,
        };

  const showPlainText = () => {
    previewSerialRef.current++;
    setPreviewState({
      ...DEFAULT_PREVIEW,
      key: activeKey,
      notice: parsedHtml?.oversize
        ? "HTML 超过预览大小上限，可以阅读纯文本。"
        : "",
    });
  };

  const requestHtmlPreview = async (externalImages: boolean) => {
    if (!detail || !online || !canPreviewHtml) return;
    const own = io.session;
    const selected = detail;
    const key = `${selected.mail.id}:${selected.mail.version}`;
    const ticketSerial = ++previewSerialRef.current;
    setPreviewState({
      key,
      view: "loading",
      ticket: null,
      externalImages,
      notice: "正在加载 HTML 预览…",
      noticeError: false,
    });
    try {
      const value = await io.api<{ ticket: unknown }>(
        `/mail/messages/${encodeURIComponent(selected.mail.id)}/preview-ticket`,
        "POST",
        {
          version: selected.mail.version,
          external_images: externalImages,
        },
      );
      if (ticketSerial !== previewSerialRef.current || own !== io.session) {
        return;
      }
      if (
        typeof value.ticket !== "string" ||
        !HEX_TICKET_RE.test(value.ticket)
      ) {
        throw mailFailure("invalid_response");
      }
      setPreviewState({
        key,
        view: "html",
        ticket: value.ticket,
        externalImages,
        notice: "",
        noticeError: false,
      });
    } catch (error) {
      if (ticketSerial !== previewSerialRef.current || own !== io.session) {
        return;
      }
      setPreviewState({
        key,
        view: "text",
        ticket: null,
        externalImages: false,
        notice: "HTML 预览暂不可用。可继续阅读纯文本，或再次选择 HTML 预览。",
        noticeError: true,
      });
      onNotify(
        "error",
        error instanceof Error ? error.message : "HTML 预览暂不可用。",
      );
    }
  };

  const handleDownloadBlob = async (hash: string, name: string) => {
    if (!binary || !online || downloadBusy) return;
    const own = io.session;
    setDownloadBusy(hash);
    try {
      const response = await binary(`/mail/blobs/${encodeURIComponent(hash)}`);
      const blob = await response.blob();
      if (own !== io.session) return;
      saveDownloadedFile(blob, name);
      onNotify("success", `已开始下载 ${name}`);
    } catch (error) {
      if (own !== io.session || (error as { code?: string }).code === "cancelled") return;
      onNotify(
        "error",
        error instanceof Error ? error.message : "下载失败，请重试。",
      );
    } finally {
      setDownloadBusy(null);
    }
  };

  const handleDownloadHtml = () => {
    if (!detail?.content.html) return;
    saveDownloadedFile(
      new Blob([detail.content.html], { type: "text/plain" }),
      "original-message.html",
    );
  };

  const data = detail?.mail.data ?? null;
  const folderNames = data
    ? data.folder_ids.map((id) => folderLabel(id)).filter((v): v is string => Boolean(v))
    : [];
  const accountProvider = data ? accountFor(data.account_id)?.provider : undefined;
  const hasHtml = Boolean(detail?.content.html);

  return (
    <section
      aria-label="邮件阅读"
      className="hub-mail-pane-reading flex min-w-0 flex-col"
    >
      <div className="hub-mail-mobile-only border-b border-line-subtle px-3.5 py-2.5">
        <Button
          variant="ghost"
          size="sm"
          className="h-7 px-2 text-xs"
          onClick={onBackToList}
        >
          <ArrowLeft />
          <span>返回邮件列表</span>
        </Button>
      </div>

      {loadingSnapshot ? (
        <div className="space-y-4 p-5">
          <h2
            ref={requestHeadingRef}
            tabIndex={-1}
            className="break-words text-lg font-semibold text-ink outline-none"
          >
            {loadingSnapshot.data?.subject || "（无主题）"}
          </h2>
          {loadingError ? (
            <div className="space-y-3 rounded-xl border border-danger/35 bg-danger-soft/50 p-4">
              <p role="status" className="text-xs leading-relaxed text-danger">
                {loadingNotCached
                  ? "本机没有缓存这封邮件的正文。联网后可重新读取。"
                  : `正文读取失败。${loadingError}`}
              </p>
              <Button variant="outline" size="sm" onClick={onRetryBody}>
                <RefreshCw />
                <span>{offline ? "联网并重试正文" : "重试读取正文"}</span>
              </Button>
            </div>
          ) : (
            <div className="space-y-3">
              <p role="status" className="text-xs text-ink-muted">
                正在读取正文…
              </p>
              <Skeleton className="h-12 w-full rounded-lg" />
              <Skeleton className="h-40 w-full rounded-lg" />
            </div>
          )}
        </div>
      ) : !detail || !data ? (
        <div className="flex min-h-[380px] flex-1 items-center justify-center p-6">
          <EmptyState
            icon={<Mail />}
            title="选择一封邮件"
            description="默认以纯文本安全展示，含 HTML 的邮件可按需开启沙箱预览。"
          />
        </div>
      ) : (
        <article
          aria-label="邮件详情"
          className="min-w-0 flex-1 space-y-5 overflow-y-auto p-4 sm:p-5"
        >
          <header className="space-y-3">
            <h2
              ref={subjectRef}
              tabIndex={-1}
              className="break-words text-lg leading-snug font-semibold tracking-tight text-ink outline-none sm:text-xl"
            >
              {data.subject || "（无主题）"}
            </h2>

            <div className="rounded-xl border border-line-subtle bg-input/50 p-3 text-xs leading-relaxed text-ink-secondary">
              <dl className="grid grid-cols-[60px_minmax(0,1fr)] gap-x-2 gap-y-1">
                <dt className="text-ink-muted">发件人</dt>
                <dd className="min-w-0 break-words text-ink">
                  {data.from
                    ? data.from.name
                      ? `${data.from.name} <${data.from.address}>`
                      : data.from.address
                    : "未知"}
                </dd>
                <dt className="text-ink-muted">收件人</dt>
                <dd className="min-w-0 break-words">
                  {data.to.length
                    ? data.to.map((a) => a.address).join(", ")
                    : "—"}
                </dd>
                {data.cc.length > 0 ? (
                  <>
                    <dt className="text-ink-muted">抄送</dt>
                    <dd className="min-w-0 break-words">
                      {data.cc.map((a) => a.address).join(", ")}
                    </dd>
                  </>
                ) : null}
                {data.bcc && data.bcc.length > 0 ? (
                  <>
                    <dt className="text-ink-muted">密送</dt>
                    <dd className="min-w-0 break-words">
                      {data.bcc.map((a) => a.address).join(", ")}
                    </dd>
                  </>
                ) : null}
                <dt className="text-ink-muted">收件</dt>
                <dd className="tabular-nums">
                  {formatMailTimestamp(data.received_at, displayZone)}
                </dd>
                <dt className="text-ink-muted">已发</dt>
                <dd className="tabular-nums">
                  {formatMailTimestamp(data.sent_at, displayZone)}{" "}
                  <span className="text-ink-muted">（{displayZone}）</span>
                </dd>
              </dl>
            </div>

            <div className="flex flex-wrap items-center gap-1.5 max-sm:[&_button]:gap-1 max-sm:[&_button]:px-1.5">
              {data.trashed_at ? (
                <Button variant="secondary" size="sm" disabled={!online}
                  onClick={() => onAction("restore", [detail.mail])}>
                  <Undo2 />恢复
                </Button>
              ) : <>
              <Button
                variant="outline"
                size="sm"
                disabled={!online}
                onClick={() => onToggleRead(!data.local.read)}
              >
                {data.local.read ? <MailOpen /> : <MailCheck />}
                <span>{data.local.read ? "标为未读" : "标为已读"}</span>
              </Button>
              <Button
                variant="outline"
                size="sm"
                title="仅更改 Hub 归档状态"
                disabled={!online}
                onClick={() => onAction(data.local.archived ? "unarchive" : "archive", [detail.mail])}
              >
                {data.local.archived ? <><ArchiveRestore />取消归档</> : <><Archive />归档</>}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                disabled={!available}
                onClick={onOpenLocalEditor}
              >
                <Tag />
                <span>整理</span>
              </Button>
              </>}
              <Button variant={data.trashed_at ? "destructive" : "ghost"} size="sm" disabled={!online}
                onClick={() => onAction(data.trashed_at ? "purge" : "trash", [detail.mail])}>
                <Trash2 />{data.trashed_at ? "彻底删除" : "删除"}
              </Button>
              {data.trashed_at && (
                <span className="text-xs text-ink-secondary">
                  将于 {formatMailTimestamp(new Date((data.trashed_at + 30 * 86400) * 1000).toISOString(), displayZone)} 到期
                </span>
              )}
            </div>
            {(data.local.archived || data.remote_missing || data.local.tags.length > 0) && (
              <div className="flex flex-wrap items-center gap-1.5">
                {data.local.archived && <Badge variant="warning">Hub 已归档</Badge>}
                {data.remote_missing && <Badge variant="destructive">原邮箱已不存在</Badge>}
                {data.local.tags.map((tag) => (
                  <Badge key={tag} variant="secondary" className="max-w-full wrap-anywhere whitespace-normal">
                    #{tag}
                  </Badge>
                ))}
              </div>
            )}
          </header>

          <details className="rounded-xl border border-line-subtle bg-input/30 px-3.5 py-2.5 text-xs">
            <summary className="flex cursor-pointer list-none items-center gap-1.5 font-medium text-ink-secondary hover:text-ink">
              <ChevronDown className="size-3.5 text-ink-muted" />
              <span>来源与保存详情</span>
            </summary>
            <div className="mt-2.5 space-y-1.5 break-words text-ink-muted">
              <p>
                {accountLabel(data.account_id)} · Hub ID{" "}
                <span className="font-mono text-ink-secondary">
                  {detail.mail.id}
                </span>{" "}
                · 原邮箱 ID{" "}
                <span className="font-mono text-ink-secondary">
                  {data.remote_id}
                </span>{" "}
                · 版本 {detail.mail.version}
                {folderNames.length ? ` · ${folderNames.join(" / ")}` : ""}
              </p>
              <p>
                {data.content_complete
                  ? "源 API 可取得内容已保存。"
                  : `内容尚不完整：${data.content_error || "仍有内容或附件待取得"}`}
                {!data.mime
                  ? " 此来源没有已保存的 MIME。"
                  : accountProvider === "graph"
                    ? " 已保存 Outlook 提供的 MIME 表示。"
                    : " 已保存来源 MIME。"}
                {detail.content.html && !detail.content.text
                  ? " 正文由原 HTML 转为纯文本，外部资源未加载。"
                  : ""}
              </p>
            </div>
          </details>

          {hasHtml ? (
            <div className="flex flex-wrap items-center gap-2 border-y border-line-subtle py-2.5">
              <Button
                variant={effectivePreview.view === "text" ? "subtle" : "outline"}
                size="sm"
                aria-pressed={effectivePreview.view === "text"}
                aria-disabled={effectivePreview.view === "text"}
                onClick={() => {
                  if (effectivePreview.view !== "text") showPlainText();
                }}
              >
                纯文本
              </Button>
              <Button
                variant={effectivePreview.view !== "text" ? "subtle" : "outline"}
                size="sm"
                aria-pressed={effectivePreview.view !== "text"}
                disabled={!online || !canPreviewHtml || effectivePreview.view === "loading"}
                onClick={() => {
                  if (effectivePreview.view === "text") {
                    void requestHtmlPreview(false);
                  }
                }}
              >
                HTML 预览
              </Button>
              {effectivePreview.view === "html" ? (
                <label className="ml-1 inline-flex cursor-pointer items-center gap-2 text-xs text-ink-secondary select-none">
                  <input
                    type="checkbox"
                    checked={effectivePreview.externalImages}
                    disabled={!online}
                    onChange={(e) => {
                      void requestHtmlPreview(e.target.checked);
                    }}
                    className="size-3.5 accent-accent"
                  />
                  <span>加载本邮件的 HTTPS 外图</span>
                </label>
              ) : null}
            </div>
          ) : null}

          {effectivePreview.notice ? (
            <p
              role="status"
              className={cn(
                "rounded-lg border px-3 py-2 text-xs",
                effectivePreview.noticeError
                  ? "border-danger/35 bg-danger-soft/50 text-danger"
                  : "border-line-subtle bg-input/50 text-ink-secondary",
              )}
            >
              {effectivePreview.notice}
            </p>
          ) : null}

          {effectivePreview.view === "html" && effectivePreview.ticket ? (
            <div className="overflow-hidden rounded-xl border border-line-subtle bg-canvas p-2">
              <iframe
                key={effectivePreview.ticket}
                title="邮件 HTML 预览"
                sandbox="allow-popups allow-popups-to-escape-sandbox"
                referrerPolicy="no-referrer"
                src={`/mail/preview?ticket=${effectivePreview.ticket}`}
                className="hub-mail-preview-frame"
              />
            </div>
          ) : (
            <div className="space-y-3">
              <pre className="rounded-xl border border-line-subtle/80 bg-canvas/55 p-4 font-sans text-[14px] leading-7 whitespace-pre-wrap break-words text-ink">
                {detail.content.text || parsedHtml?.text || "（空正文）"}
              </pre>

              {parsedHtml && parsedHtml.links.length > 0 ? (
                <details className="rounded-xl border border-line-subtle bg-input/30 px-3.5 py-2.5 text-xs">
                  <summary className="flex cursor-pointer list-none items-center gap-1.5 font-medium text-ink-secondary hover:text-ink">
                    <ExternalLink className="size-3.5 text-ink-muted" />
                    <span>正文链接（{parsedHtml.links.length}）</span>
                  </summary>
                  <ul className="mt-2.5 space-y-1.5">
                    {parsedHtml.links.map(({ href, label }) => (
                      <li key={href} className="break-all">
                        <a
                          href={href}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="text-accent transition-colors hover:text-accent-hover hover:underline"
                        >
                          {label && label !== href ? `${label} · ${href}` : href}
                        </a>
                      </li>
                    ))}
                  </ul>
                </details>
              ) : null}
            </div>
          )}

          {data.thread_id && threadMessages.length > 0 ? (
            <details className="rounded-xl border border-line-subtle bg-input/30 px-3.5 py-2.5 text-xs">
              <summary className="flex cursor-pointer list-none items-center gap-1.5 font-medium text-ink-secondary hover:text-ink">
                <MessageSquare className="size-3.5 text-ink-muted" />
                <span>同一会话 · 已同步邮件（{threadMessages.length}）</span>
              </summary>
              <div className="mt-2.5 flex flex-col gap-1">
                {threadMessages.map((item) => {
                  const isCurrent = item.id === detail.mail.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      disabled={isCurrent}
                      onClick={() => onOpenMessage(item)}
                      className={cn(
                        "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-left transition-colors",
                        isCurrent
                          ? "border-accent/35 bg-accent-soft/60 font-medium text-[#d4daff]"
                          : "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
                      )}
                    >
                      <span className="min-w-0 truncate">
                        {item.data?.subject || "（无主题）"}
                      </span>
                      <span className="shrink-0 text-[11px] text-ink-muted tabular-nums">
                        {formatMailTimestamp(
                          item.data?.received_at || item.data?.sent_at,
                          displayZone,
                        )}
                      </span>
                    </button>
                  );
                })}
              </div>
            </details>
          ) : null}

          <details
            open={data.attachments.length > 0}
            className="rounded-xl border border-line-subtle bg-input/30 px-3.5 py-2.5 text-xs"
          >
            <summary className="flex cursor-pointer list-none items-center gap-1.5 font-medium text-ink-secondary hover:text-ink">
              <Paperclip className="size-3.5 text-ink-muted" />
              <span>附件与原件（{data.attachments.length}）</span>
            </summary>

            <div className="mt-3 space-y-3">
              {data.attachments.length > 0 ? (
                <ul className="space-y-2">
                  {data.attachments.map((att) => (
                    <li
                      key={att.remote_id}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line-subtle bg-surface px-3 py-2"
                    >
                      <div className="min-w-0 flex-1 break-words">
                        <p className="font-medium text-ink">{att.name}</p>
                        <p className="mt-0.5 text-[11px] text-ink-muted tabular-nums">
                          {formatBytesCompact(att.byte_length)}（{att.byte_length} 字节） ·{" "}
                          {AVAILABILITY_LABELS[att.availability]}
                        </p>
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        {att.blob ? (
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={!online || downloadBusy !== null}
                            onClick={() =>
                              void handleDownloadBlob(att.blob!, att.name)
                            }
                          >
                            <Download />
                            <span>
                              {downloadBusy === att.blob ? "下载中…" : "下载附件"}
                            </span>
                          </Button>
                        ) : null}
                        {att.reference_url ? (
                          <Button variant="outline" size="sm" asChild>
                            <a
                              href={att.reference_url}
                              target="_blank"
                              rel="noopener noreferrer"
                            >
                              <ExternalLink />
                              <span>打开外部引用</span>
                            </a>
                          </Button>
                        ) : null}
                      </div>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="text-ink-muted">此邮件无附件。</p>
              )}

              <div className="flex flex-wrap items-center gap-2 border-t border-line-subtle/70 pt-2.5">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!online || !data.mime || downloadBusy !== null}
                  onClick={() => {
                    if (data.mime) {
                      void handleDownloadBlob(
                        data.mime.hash,
                        "original-message.eml",
                      );
                    }
                  }}
                >
                  <Download />
                  <span>下载 MIME</span>
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!detail.content.html}
                  onClick={handleDownloadHtml}
                >
                  <Download />
                  <span>下载原 HTML 文件</span>
                </Button>
              </div>
            </div>
          </details>

          <ReferenceList
            io={io}
            links={data.local.links}
            offline={offline}
            cacheKey={`${detail.mail.id}:${detail.mail.version}`}
          />
        </article>
      )}
    </section>
  );
}
