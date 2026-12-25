import {
  ArrowLeft,
  ArrowUpRight,
  Bookmark,
  Download,
  ExternalLink,
  File as FileIcon,
  FileText,
  FolderOpen,
  Link2,
  Pencil,
  Trash2,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AppLink } from "@/app/router";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  REFERENCE_KINDS,
  resolveReference,
} from "@/core/references";
import type { SearchItem, WorkspaceIO } from "@/core/types";
import type { MaterialKind, MaterialSnapshot } from "./types";
import {
  formatFileSize,
  MATERIAL_KINDS,
  sanitizeDownloadFilename,
} from "./validation";

const KIND_ICONS: Record<MaterialKind, typeof FileText> = {
  note: FileText,
  file: FileIcon,
  bookmark: Bookmark,
};

export function MaterialDetail({
  entry,
  io,
  binary,
  available,
  online,
  offline,
  onBack,
  onEdit,
  onDelete,
  onDownloadStatus,
}: {
  entry: MaterialSnapshot;
  io: WorkspaceIO;
  binary: ((path: string) => Promise<Response>) | null;
  available: boolean;
  online: boolean;
  offline: boolean;
  onBack: () => void;
  onEdit: () => void;
  onDelete: () => void;
  onDownloadStatus: (tone: "success" | "error", message: string) => void;
}) {
  const headingRef = useRef<HTMLHeadingElement>(null);
  const [downloadBusy, setDownloadBusy] = useState(false);
  const [resolvedLinks, setResolvedLinks] = useState<
    Record<string, SearchItem | null | "error">
  >({});
  const resolveSerialRef = useRef(0);

  const data = entry.data;
  const linksKey =
    data?.links.map((link) => `${link.kind}:${link.id}`).join("\n") ?? "";

  useEffect(() => {
    headingRef.current?.focus({ preventScroll: true });
  }, [entry.id]);

  useEffect(() => {
    const own = io.session;
    const ticket = ++resolveSerialRef.current;
    const links = entry.data?.links ?? [];
    if (!own || !links.length) return;
    let cancelled = false;
    void Promise.all(
      links.map(async (link) => {
        const key = `${link.kind}:${link.id}`;
        try {
          const item = await resolveReference(io, link);
          return [key, item] as const;
        } catch {
          return [key, "error" as const] as const;
        }
      }),
    ).then((pairs) => {
      if (cancelled || ticket !== resolveSerialRef.current || own !== io.session) {
        return;
      }
      setResolvedLinks(Object.fromEntries(pairs));
    });
    return () => {
      cancelled = true;
    };
  }, [io, entry.id, entry.version, linksKey, entry.data]);

  if (!data) return null;

  const Icon = KIND_ICONS[entry.kind];

  const handleDownload = async () => {
    if (!data.file || !binary || !online || downloadBusy) return;
    const own = io.session;
    setDownloadBusy(true);
    try {
      const response = await binary(
        `/materials/blobs/${encodeURIComponent(data.file.hash)}`,
      );
      const blob = await response.blob();
      if (own !== io.session) return;
      if (blob.size !== data.file.bytes) {
        throw new Error("下载文件字节长度与保存记录不符。");
      }
      const url = URL.createObjectURL(
        new Blob([blob], { type: "application/octet-stream" }),
      );
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = sanitizeDownloadFilename(data.file.filename);
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      onDownloadStatus("success", "文件已交给浏览器下载。");
    } catch (error) {
      onDownloadStatus(
        "error",
        error instanceof Error ? error.message : "文件下载失败，请重试。",
      );
    } finally {
      if (own === io.session) setDownloadBusy(false);
    }
  };

  return (
    <article
      aria-label="资料详情"
      className="flex min-h-[420px] flex-col rounded-xl border border-line-subtle bg-surface shadow-[0_1px_2px_rgba(0,0,0,0.2)]"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line-subtle px-4 py-3 sm:px-5">
        <Button
          variant="ghost"
          size="sm"
          onClick={onBack}
          className="lg:hidden"
        >
          <ArrowLeft />
          <span>返回列表</span>
        </Button>

        <div className="hidden items-center gap-2 text-xs text-ink-muted lg:flex">
          <Icon className="size-3.5 text-accent" />
          <span>{MATERIAL_KINDS[entry.kind]}详情</span>
        </div>

        <div className="flex items-center gap-2">
          <Button
            variant="primary"
            size="sm"
            disabled={!available}
            onClick={onEdit}
          >
            <Pencil />
            <span>编辑资料</span>
          </Button>
          <Button
            variant="destructive"
            size="sm"
            disabled={!online}
            onClick={onDelete}
          >
            <Trash2 />
            <span>删除</span>
          </Button>
        </div>
      </div>

      <div className="flex-1 space-y-5 px-4 py-5 sm:px-6">
        <header className="space-y-3">
          <h2
            ref={headingRef}
            tabIndex={-1}
            className="text-xl leading-snug font-semibold tracking-tight break-words text-ink outline-none"
          >
            {data.title}
          </h2>

          <div className="flex flex-wrap items-center gap-2">
            <Badge variant="accent">
              <Icon className="size-3" />
              <span>{MATERIAL_KINDS[entry.kind]}</span>
            </Badge>
            <Badge variant="default">
              <FolderOpen className="size-3" />
              <span>{data.collection || "未分类"}</span>
            </Badge>
            <Badge variant="secondary">版本 {entry.version}</Badge>
            <Badge variant="outline" className="font-mono text-[10px] text-ink-muted">
              {entry.id}
            </Badge>
          </div>

          {data.tags.length > 0 ? (
            <div className="flex flex-wrap gap-1.5" aria-label="标签">
              {data.tags.map((tag) => (
                <Badge key={tag} variant="secondary">
                  #{tag}
                </Badge>
              ))}
            </div>
          ) : null}
        </header>

        {entry.kind === "bookmark" && data.url ? (
          <section className="space-y-2 rounded-xl border border-line-subtle bg-input/70 p-4">
            <div className="flex items-center gap-1.5 text-xs font-medium text-ink-secondary">
              <Bookmark className="size-3.5 text-accent" />
              <span>书签网址</span>
            </div>
            <a
              href={data.url}
              target="_blank"
              rel="noopener noreferrer"
              className="group inline-flex max-w-full items-start gap-1.5 text-sm font-medium break-all text-accent transition-colors hover:text-accent-hover"
            >
              <span>{data.url}</span>
              <ExternalLink className="mt-0.5 size-3.5 shrink-0 opacity-80 transition-transform group-hover:-translate-y-0.5 group-hover:translate-x-0.5" />
            </a>
            <p className="text-xs leading-relaxed text-ink-muted">
              仅保存书签网址和备注；未抓取或归档网页内容。
            </p>
          </section>
        ) : null}

        {entry.kind === "file" && data.file ? (
          <section className="space-y-3 rounded-xl border border-line-subtle bg-input/70 p-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0 flex-1 space-y-1">
                <p className="text-sm font-medium break-all text-ink">
                  {data.file.filename}
                </p>
                <p className="text-xs text-ink-muted tabular-nums">
                  {formatFileSize(data.file.bytes)} · {data.file.content_type}
                </p>
              </div>
              <Button
                variant="outline"
                size="sm"
                disabled={!online || downloadBusy}
                onClick={() => void handleDownload()}
              >
                <Download />
                <span>{downloadBusy ? "下载中…" : "下载文件"}</span>
              </Button>
            </div>
            <p className="text-xs leading-relaxed text-ink-muted">
              {offline
                ? "当前离线：文件字节需联网后下载，不在页面内执行或预览文件。"
                : "下载为附件，不在页面内执行或预览文件。"}
            </p>
          </section>
        ) : null}

        <section className="space-y-2">
          <h3 className="text-xs font-medium tracking-wider text-ink-muted">
            {entry.kind === "note" ? "正文" : "备注"}
          </h3>
          {data.content ? (
            <pre className="rounded-xl border border-line-subtle/80 bg-canvas/50 p-4 font-sans text-[14px] leading-7 whitespace-pre-wrap break-words text-ink">
              {data.content}
            </pre>
          ) : (
            <p className="rounded-xl border border-dashed border-line px-4 py-5 text-xs text-ink-muted">
              （暂无{entry.kind === "note" ? "正文" : "备注"}）
            </p>
          )}
        </section>

        <section className="space-y-2.5 border-t border-line-subtle pt-4">
          <div className="flex items-center gap-2 text-xs font-medium text-ink-secondary">
            <Link2 className="size-3.5 text-accent" />
            <span>关联对象</span>
            <Badge variant="secondary">{data.links.length}</Badge>
          </div>

          {data.links.length === 0 ? (
            <p className="text-xs text-ink-muted">暂无关联。</p>
          ) : (
            <ul className="space-y-2">
              {data.links.map((link) => {
                const key = `${link.kind}:${link.id}`;
                const resolved = resolvedLinks[key];
                if (resolved && resolved !== "error") {
                  return (
                    <li key={key}>
                      <AppLink
                        href={resolved.href}
                        className="group flex items-center justify-between gap-3 rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5 transition-colors hover:border-line-strong hover:bg-surface-hover"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <Badge variant="accent">
                              {REFERENCE_KINDS[link.kind]}
                            </Badge>
                            <span className="truncate text-[13px] font-medium text-ink group-hover:text-white">
                              {resolved.title || "未命名对象"}
                            </span>
                          </div>
                          <p className="mt-1 truncate text-xs text-ink-muted">
                            {resolved.detail}
                            <span className="mx-1.5 text-line-strong">·</span>
                            <span className="font-mono text-[11px]">{link.id}</span>
                          </p>
                        </div>
                        <ArrowUpRight className="size-4 shrink-0 text-ink-muted transition-transform group-hover:-translate-y-0.5 group-hover:translate-x-0.5 group-hover:text-accent" />
                      </AppLink>
                    </li>
                  );
                }

                const note =
                  resolved === undefined
                    ? "正在核对…"
                    : resolved === "error"
                      ? "暂无法核对，原引用仍保留"
                      : offline
                        ? "本机未缓存或已删除，联网后核对"
                        : "目标已删除或不可用，原引用仍保留";

                return (
                  <li
                    key={key}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-dashed border-line bg-input/30 px-3.5 py-2.5"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <Badge variant="outline">
                        {REFERENCE_KINDS[link.kind]}
                      </Badge>
                      <span className="truncate font-mono text-xs text-ink-secondary">
                        {key}
                      </span>
                    </div>
                    <span className="text-xs text-ink-muted">{note}</span>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      </div>
    </article>
  );
}
