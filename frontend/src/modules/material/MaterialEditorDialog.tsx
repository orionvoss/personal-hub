import { AlertTriangle, ChevronDown, Plus, Upload, X } from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import { ReferencePicker } from "@/components/references/ReferencePicker";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import type { WorkspaceIO } from "@/core/types";
import type {
  MaterialEntryData,
  MaterialFileRef,
  MaterialKind,
  MaterialLink,
  MaterialSnapshot,
} from "./types";
import {
  diagnoseMaterialData,
  formatFileSize,
  MATERIAL_KINDS,
  MAX_COLLECTION_BYTES,
  MAX_CONTENT_BYTES,
  MAX_CONTENT_TYPE_BYTES,
  MAX_FILE_BYTES,
  MAX_FILENAME_BYTES,
  MAX_TAGS,
  MAX_TITLE_BYTES,
  MAX_URL_BYTES,
  parseTagsInput,
  utf8Bytes,
  validHash,
  validMaterialFile,
} from "./validation";

export interface EditingMaterial {
  id: string;
  kind: MaterialKind;
  snapshot: MaterialSnapshot | null;
}

export function MaterialEditorDialog({
  open,
  editing,
  io,
  binary,
  available,
  online,
  offline,
  busy,
  existingCollections,
  existingTags,
  syncedLatest,
  conflictSnapshot,
  onPreparingChange,
  onReloadLatest,
  onSave,
  onClose,
  onStatus,
}: {
  open: boolean;
  editing: EditingMaterial | null;
  io: WorkspaceIO;
  binary:
    | ((
        path: string,
        options?: {
          method?: string;
          body?: BodyInit;
          progress?: (loaded: number, total: number) => void;
        },
      ) => Promise<Response>)
    | null;
  available: boolean;
  online: boolean;
  offline: boolean;
  busy: boolean;
  existingCollections: string[];
  existingTags: string[];
  syncedLatest: MaterialSnapshot | null;
  conflictSnapshot: MaterialSnapshot | null;
  onPreparingChange: (preparing: boolean) => void;
  onReloadLatest: (latest: MaterialSnapshot) => void;
  onSave: (
    editing: EditingMaterial,
    data: MaterialEntryData,
  ) => Promise<void> | void;
  onClose: () => void;
  onStatus: (tone: "success" | "error", message: string) => void;
}) {
  const titleId = useId();
  const titleInputRef = useRef<HTMLInputElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const uploadTicketRef = useRef(0);

  const initialData = editing?.snapshot?.data;

  const [title, setTitle] = useState(initialData?.title ?? "");
  const [collection, setCollection] = useState(initialData?.collection ?? "");
  const [tags, setTags] = useState<string[]>(initialData?.tags ?? []);
  const [tagDraft, setTagDraft] = useState("");
  const [content, setContent] = useState(initialData?.content ?? "");
  const [url, setUrl] = useState(initialData?.url ?? "");
  const [links, setLinks] = useState<MaterialLink[]>(initialData?.links ?? []);
  const [fileRef, setFileRef] = useState<MaterialFileRef | null>(
    initialData?.file ? structuredClone(initialData.file) : null,
  );
  const [filename, setFilename] = useState(initialData?.file?.filename ?? "");
  const [contentType, setContentType] = useState(
    initialData?.file?.content_type ?? "application/octet-stream",
  );

  const [uploading, setUploading] = useState(false);
  const [uploadPercent, setUploadPercent] = useState(0);
  const [fileStatus, setFileStatus] = useState(() =>
    initialData?.file
      ? `已上传 ${initialData.file.filename}（${formatFileSize(initialData.file.bytes)}）`
      : "尚未上传文件。",
  );
  const [fileStatusError, setFileStatusError] = useState(false);
  const [fileMetaOpen, setFileMetaOpen] = useState(false);
  const [versionOpen, setVersionOpen] = useState(false);
  const [metaOpen, setMetaOpen] = useState(
    Boolean(
      initialData?.collection ||
        initialData?.tags.length ||
        initialData?.links.length,
    ),
  );
  const [formError, setFormError] = useState("");

  const cancelPendingUpload = useCallback(() => {
    uploadTicketRef.current++;
  }, []);

  useEffect(() => {
    if (!open) return;
    queueMicrotask(() => titleInputRef.current?.focus());
    return cancelPendingUpload;
  }, [open, cancelPendingUpload]);

  if (!editing) return null;

  const baseVersion = editing.snapshot?.version ?? 0;
  const newerSynced =
    syncedLatest && syncedLatest.version > baseVersion ? syncedLatest : null;
  const versionWarningTarget = conflictSnapshot ?? newerSynced;
  const locked = uploading || busy;
  const fieldsDisabled = !available || uploading;

  const titleBytes = utf8Bytes(title);
  const contentBytes = utf8Bytes(content);

  const addTagsFromText = (raw: string) => {
    const parsed = parseTagsInput(raw);
    if (!parsed.length) return;
    const next = [...new Set([...tags, ...parsed])];
    if (next.length > MAX_TAGS) {
      setFormError(`标签最多 ${MAX_TAGS} 个。`);
      return;
    }
    setFormError("");
    setTags(next);
    setTagDraft("");
  };

  const toggleTagChip = (tag: string) => {
    if (fieldsDisabled) return;
    if (tags.includes(tag)) {
      setTags(tags.filter((item) => item !== tag));
    } else if (tags.length >= MAX_TAGS) {
      setFormError(`标签最多 ${MAX_TAGS} 个。`);
    } else {
      setFormError("");
      setTags([...tags, tag]);
    }
  };

  const handleFileChange = async () => {
    const input = fileInputRef.current;
    const selected = input?.files?.[0];
    if (input) input.value = "";
    if (!selected || !binary || !online || uploading) return;

    const failUpload = (message: string) => {
      setFileStatusError(true);
      setFileStatus(
        `${message}${fileRef ? ` 当前仍引用 ${fileRef.filename}。` : ""}`,
      );
    };

    if (selected.size > MAX_FILE_BYTES) {
      failUpload("单文件最多 32 MiB，请重新选择。");
      return;
    }

    const metadata: MaterialFileRef = {
      hash: "0".repeat(64),
      bytes: selected.size,
      filename: selected.name,
      content_type: selected.type || "application/octet-stream",
    };
    if (!validMaterialFile(metadata)) {
      failUpload(
        "文件名最多 255 字节，且不能包含路径或控制字符。请改名后重新选择。",
      );
      return;
    }

    const own = io.session;
    const ticket = ++uploadTicketRef.current;
    setUploading(true);
    setUploadPercent(0);
    setFileStatusError(false);
    setFileStatus("正在上传文件…");
    onPreparingChange(true);

    try {
      const response = await binary("/materials/blobs", {
        method: "POST",
        body: selected,
        progress(loaded, total) {
          if (own !== io.session || ticket !== uploadTicketRef.current) return;
          const pct = total
            ? Math.min(100, Math.floor((100 * loaded) / total))
            : 100;
          setUploadPercent(pct);
          setFileStatus(
            pct === 100 ? "已发送，正在校验保存…" : `已上传 ${pct}%`,
          );
        },
      });
      const payload = (await response.json()) as {
        hash?: unknown;
        bytes?: unknown;
      };
      if (own !== io.session || ticket !== uploadTicketRef.current) return;
      if (!validHash(payload.hash) || payload.bytes !== selected.size) {
        throw new Error("文件保存回执无效。");
      }
      const nextFile: MaterialFileRef = {
        ...metadata,
        hash: payload.hash,
      };
      setFileRef(nextFile);
      setFilename(nextFile.filename);
      setContentType(nextFile.content_type);
      setTitle((prev) => (prev.trim() ? prev : nextFile.filename));
      setFileStatusError(false);
      setFileStatus(
        `已上传 ${nextFile.filename}（${formatFileSize(nextFile.bytes)}）`,
      );
      onStatus("success", "文件内容已上传，核对元数据后保存资料。");
    } catch (error) {
      if (own === io.session && ticket === uploadTicketRef.current) {
        failUpload(
          `上传未完成。${error instanceof Error ? error.message : "请重试。"}`,
        );
      }
    } finally {
      onPreparingChange(false);
      if (ticket === uploadTicketRef.current) {
        setUploading(false);
        setUploadPercent(0);
      }
    }
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!online || locked) return;
    setFormError("");

    const pendingTags = tagDraft.trim()
      ? [...new Set([...tags, ...parseTagsInput(tagDraft)])]
      : tags;

    const payload: MaterialEntryData = {
      title: title.trim(),
      collection: collection.trim(),
      tags: pendingTags,
      links,
      content,
      url: editing.kind === "bookmark" ? url.trim() : null,
      file:
        editing.kind === "file" && fileRef
          ? {
              ...fileRef,
              filename: filename.trim(),
              content_type: contentType.trim(),
            }
          : null,
    };

    const problem = diagnoseMaterialData(editing.kind, payload);
    if (problem) {
      setFormError(problem);
      return;
    }

    if (pendingTags !== tags) {
      setTags(pendingTags);
      setTagDraft("");
    }
    void onSave(editing, payload);
  };

  const heading = editing.snapshot
    ? `编辑${MATERIAL_KINDS[editing.kind]}`
    : { note: "新建笔记", file: "上传文件", bookmark: "添加书签" }[editing.kind];

  const availableCollections = existingCollections.slice(0, 12);
  const availableTags = existingTags
    .filter((tag) => !tags.includes(tag))
    .slice(0, 16);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !locked) onClose();
      }}
      title={heading}
      description="正文与备注最多 64 KiB，以纯文本保存。保存后立即写入服务器。"
      titleId={titleId}
      closeOnBackdrop={false}
      className="w-[min(740px,calc(100vw-24px))]"
      footer={
        <>
          <Button variant="secondary" disabled={locked} onClick={onClose}>
            取消
          </Button>
          <Button
            type="submit"
            form="material-editor-form"
            variant="primary"
            disabled={!online || locked}
          >
            {uploading ? "上传中…" : busy ? "保存中…" : "保存到服务器"}
          </Button>
        </>
      }
    >
      <form
        id="material-editor-form"
        onSubmit={handleSubmit}
        className="space-y-4"
        autoComplete="off"
      >
        {versionWarningTarget ? (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-warning/35 bg-warning-soft px-3.5 py-2.5 text-xs text-[#f7dfb4]"
          >
            <div className="flex min-w-0 items-start gap-2">
              <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
              <p className="leading-relaxed">
                {versionWarningTarget.deleted
                  ? "该资料在服务器上已被删除，无法继续覆盖保存。"
                  : `检测到更新版本（当前编辑基于版本 ${baseVersion}，服务器/本机已同步至版本 ${versionWarningTarget.version}）。请先核对最新内容再提交。`}
              </p>
            </div>
            {!versionWarningTarget.deleted ? (
              <Button
                variant="outline"
                size="sm"
                disabled={locked}
                onClick={() => onReloadLatest(versionWarningTarget)}
              >
                载入最新版本核对
              </Button>
            ) : null}
          </div>
        ) : null}

        <div className="rounded-lg border border-line-subtle bg-input/40 px-3 py-2">
          <button
            type="button"
            onClick={() => setVersionOpen((prev) => !prev)}
            aria-expanded={versionOpen}
            className="flex w-full cursor-pointer items-center justify-between text-xs text-ink-secondary hover:text-ink"
          >
            <span>
              版本信息 · {MATERIAL_KINDS[editing.kind]} · 基线版本 {baseVersion}
            </span>
            <ChevronDown
              className={cn(
                "size-3.5 transition-transform",
                versionOpen && "rotate-180",
              )}
            />
          </button>
          {versionOpen ? (
            <p className="mt-2 border-t border-line-subtle pt-2 font-mono text-[11px] break-all text-ink-muted">
              对象 ID：{editing.id}
            </p>
          ) : null}
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="material-editor-title"
              className="text-xs font-medium text-ink-secondary"
            >
              标题
            </label>
            <span
              className={cn(
                "text-[11px] tabular-nums",
                titleBytes > MAX_TITLE_BYTES ? "text-danger" : "text-ink-muted",
              )}
            >
              {titleBytes}/{MAX_TITLE_BYTES} 字节
            </span>
          </div>
          <Input
            ref={titleInputRef}
            id="material-editor-title"
            value={title}
            maxLength={MAX_TITLE_BYTES}
            disabled={fieldsDisabled}
            required
            placeholder="输入标题…"
            onChange={(e) => setTitle(e.target.value)}
          />
        </div>

        {editing.kind === "bookmark" ? (
          <div className="space-y-1.5">
            <label
              htmlFor="material-editor-url"
              className="text-xs font-medium text-ink-secondary"
            >
              书签网址
            </label>
            <Input
              id="material-editor-url"
              type="url"
              value={url}
              maxLength={MAX_URL_BYTES}
              disabled={fieldsDisabled}
              required
              placeholder="输入完整网址（仅支持 HTTP/HTTPS）"
              onChange={(e) => setUrl(e.target.value)}
            />
            <p className="text-[11px] text-ink-muted">
              仅保存网址与备注，不会抓取或归档远程网页内容。
            </p>
          </div>
        ) : null}

        {editing.kind === "file" ? (
          <div className="space-y-3 rounded-xl border border-line-subtle bg-input/60 p-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <label
                  className={cn(
                    "inline-flex h-9 cursor-pointer items-center gap-2 rounded-lg border border-line bg-surface px-3 text-xs font-medium text-ink transition-colors hover:border-line-strong hover:bg-surface-hover",
                    (!online || uploading) && "pointer-events-none opacity-45",
                  )}
                >
                  <Upload className="size-3.5 text-accent" />
                  <span>{fileRef ? "替换文件内容" : "选择文件上传"}</span>
                  <input
                    ref={fileInputRef}
                    type="file"
                    disabled={!online || uploading}
                    onChange={() => void handleFileChange()}
                    className="sr-only"
                  />
                </label>
                <span className="text-[11px] text-ink-muted">
                  单文件最多 32 MiB
                </span>
              </div>
              {fileRef ? (
                <Badge variant="success">
                  {formatFileSize(fileRef.bytes)}
                </Badge>
              ) : null}
            </div>

            {uploading ? (
              <progress
                aria-label="上传进度"
                max={100}
                value={uploadPercent}
                className="hub-progress"
              />
            ) : null}

            <p
              role="status"
              className={cn(
                "text-xs break-all",
                fileStatusError ? "text-danger" : "text-ink-secondary",
              )}
            >
              {fileStatus}
            </p>

            <div className="border-t border-line-subtle/70 pt-2">
              <button
                type="button"
                onClick={() => setFileMetaOpen((prev) => !prev)}
                aria-expanded={fileMetaOpen}
                className="inline-flex cursor-pointer items-center gap-1 text-[11px] font-medium text-ink-secondary hover:text-ink"
              >
                <ChevronDown
                  className={cn(
                    "size-3.5 transition-transform",
                    fileMetaOpen && "rotate-180",
                  )}
                />
                <span>文件信息（下载文件名与类型说明）</span>
              </button>

              {fileMetaOpen ? (
                <div className="mt-2.5 grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="space-y-1">
                    <label
                      htmlFor="material-editor-filename"
                      className="text-[11px] text-ink-secondary"
                    >
                      下载文件名
                    </label>
                    <Input
                      id="material-editor-filename"
                      value={filename}
                      maxLength={MAX_FILENAME_BYTES}
                      disabled={fieldsDisabled}
                      onChange={(e) => setFilename(e.target.value)}
                    />
                  </div>
                  <div className="space-y-1">
                    <label
                      htmlFor="material-editor-content-type"
                      className="text-[11px] text-ink-secondary"
                    >
                      文件类型说明
                    </label>
                    <Input
                      id="material-editor-content-type"
                      value={contentType}
                      maxLength={MAX_CONTENT_TYPE_BYTES}
                      disabled={fieldsDisabled}
                      placeholder="application/octet-stream"
                      onChange={(e) => setContentType(e.target.value)}
                    />
                  </div>
                </div>
              ) : null}
            </div>
          </div>
        ) : null}

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="material-editor-content"
              className="text-xs font-medium text-ink-secondary"
            >
              {editing.kind === "note" ? "正文" : "备注"}
            </label>
            <span
              className={cn(
                "text-[11px] tabular-nums",
                contentBytes > MAX_CONTENT_BYTES
                  ? "text-danger"
                  : "text-ink-muted",
              )}
            >
              {formatFileSize(contentBytes)} / 64 KiB
            </span>
          </div>
          <textarea
            id="material-editor-content"
            rows={editing.kind === "note" ? 9 : 4}
            value={content}
            disabled={fieldsDisabled}
            placeholder="记录纯文本内容…"
            onChange={(e) => setContent(e.target.value)}
            className={cn(
              "w-full rounded-lg border border-line bg-input px-3 py-2.5 text-[13px] leading-relaxed text-ink placeholder:text-ink-muted",
              "transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45",
              "disabled:cursor-not-allowed disabled:opacity-45",
            )}
          />
        </div>

        <div className="rounded-xl border border-line-subtle bg-surface/50 px-3.5 py-2.5">
          <button
            type="button"
            onClick={() => setMetaOpen((prev) => !prev)}
            aria-expanded={metaOpen}
            className="flex w-full cursor-pointer items-center justify-between text-xs font-medium text-ink-secondary hover:text-ink"
          >
            <span>
              分类、标签与关联
              {(collection.trim() || tags.length || links.length) ? (
                <span className="ml-2 text-[11px] font-normal text-ink-muted">
                  {collection.trim() ? `分类：${collection.trim()}` : ""}
                  {tags.length ? ` · ${tags.length} 标签` : ""}
                  {links.length ? ` · ${links.length} 关联` : ""}
                </span>
              ) : null}
            </span>
            <ChevronDown
              className={cn(
                "size-4 transition-transform",
                metaOpen && "rotate-180",
              )}
            />
          </button>

          {metaOpen ? (
            <div className="mt-3.5 space-y-4 border-t border-line-subtle pt-3.5">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <label
                    htmlFor="material-editor-collection"
                    className="text-xs font-medium text-ink-secondary"
                  >
                    分类
                  </label>
                  <span className="text-[11px] text-ink-muted tabular-nums">
                    {utf8Bytes(collection)}/{MAX_COLLECTION_BYTES} 字节
                  </span>
                </div>
                <Input
                  id="material-editor-collection"
                  value={collection}
                  maxLength={MAX_COLLECTION_BYTES}
                  disabled={fieldsDisabled}
                  placeholder="工作、学习、生活…（留空为未分类）"
                  onChange={(e) => setCollection(e.target.value)}
                />
                {availableCollections.length > 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {availableCollections.map((name) => (
                      <button
                        key={name}
                        type="button"
                        disabled={fieldsDisabled}
                        onClick={() => setCollection(name)}
                        className={cn(
                          "cursor-pointer rounded-md border px-2 py-0.5 text-[11px] transition-colors disabled:opacity-45",
                          collection.trim() === name
                            ? "border-accent/40 bg-accent-soft text-[#d4daff]"
                            : "border-line-subtle bg-input text-ink-secondary hover:border-line hover:text-ink",
                        )}
                      >
                        {name}
                      </button>
                    ))}
                  </div>
                ) : null}
              </div>

              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <label
                    htmlFor="material-editor-tag-draft"
                    className="text-xs font-medium text-ink-secondary"
                  >
                    标签
                  </label>
                  <span className="text-[11px] text-ink-muted tabular-nums">
                    {tags.length}/{MAX_TAGS}
                  </span>
                </div>

                {tags.length > 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {tags.map((tag) => (
                      <span
                        key={tag}
                        className="inline-flex items-center gap-1 rounded-md border border-accent/25 bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-[#d4daff]"
                      >
                        <span>#{tag}</span>
                        <button
                          type="button"
                          aria-label={`移除标签 ${tag}`}
                          disabled={fieldsDisabled}
                          onClick={() =>
                            setTags(tags.filter((item) => item !== tag))
                          }
                          className="cursor-pointer rounded hover:text-white disabled:opacity-45"
                        >
                          <X className="size-3" />
                        </button>
                      </span>
                    ))}
                  </div>
                ) : null}

                <div className="flex gap-2">
                  <Input
                    id="material-editor-tag-draft"
                    value={tagDraft}
                    disabled={fieldsDisabled}
                    placeholder="输入标签，回车或逗号分隔添加…"
                    onChange={(e) => setTagDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === "," || e.key === "，") {
                        e.preventDefault();
                        addTagsFromText(tagDraft);
                      }
                    }}
                  />
                  <Button
                    variant="outline"
                    disabled={fieldsDisabled || !tagDraft.trim()}
                    onClick={() => addTagsFromText(tagDraft)}
                  >
                    <Plus />
                    <span>添加</span>
                  </Button>
                </div>

                {availableTags.length > 0 ? (
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[11px] text-ink-muted">常用：</span>
                    {availableTags.map((tag) => (
                      <button
                        key={tag}
                        type="button"
                        disabled={fieldsDisabled}
                        onClick={() => toggleTagChip(tag)}
                        className="cursor-pointer rounded-md border border-line-subtle bg-input px-2 py-0.5 text-[11px] text-ink-secondary transition-colors hover:border-line hover:text-ink disabled:opacity-45"
                      >
                        +{tag}
                      </button>
                    ))}
                  </div>
                ) : null}
              </div>

              <ReferencePicker
                io={io}
                links={links}
                disabled={fieldsDisabled}
                offline={offline}
                onChange={setLinks}
                saveHint="已加入关联列表，保存资料后生效。"
              />
            </div>
          ) : null}
        </div>

        {formError ? (
          <p role="alert" className="text-xs leading-relaxed text-danger">
            {formError}
          </p>
        ) : null}

        {offline ? (
          <p className="text-xs text-warning">
            当前为离线状态，保存与文件上传需要联网后操作。
          </p>
        ) : null}
      </form>
    </Dialog>
  );
}
