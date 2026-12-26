import {
  AlertTriangle,
  Bookmark,
  File as FileIcon,
  FilePlus2,
  FileText,
  FolderOpen,
  RotateCw,
  Search,
  Upload,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { useRouter } from "@/app/router";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusBanner } from "@/components/ui/toast";
import { useHub } from "@/core/hub-context";
import { useModuleRuntime } from "@/core/module-runtime";
import { cn } from "@/lib/utils";
import { MaterialDetail } from "@/modules/material/MaterialDetail";
import {
  MaterialEditorDialog,
  type EditingMaterial,
} from "@/modules/material/MaterialEditorDialog";
import type {
  MaterialEntryData,
  MaterialEntryResponse,
  MaterialFilter,
  MaterialKind,
  MaterialListResponse,
  MaterialOperation,
  MaterialSnapshot,
} from "@/modules/material/types";
import {
  activeMaterialsFromState,
  currentMaterialFromState,
  EMPTY_MATERIAL_FILTER,
  filterOfflineMaterials,
  formatFileSize,
  MATERIAL_KIND_OPTIONS,
  MATERIAL_KINDS,
  materialFailure,
  materialSync,
  validateMaterial,
  validMaterialId,
  validMaterialReceipt,
} from "@/modules/material/validation";

const UNFILED_VALUE = "__unfiled__";
const COLLECTION_PREFIX = "collection:";

const KIND_ICONS: Record<MaterialKind, typeof FileText> = {
  note: FileText,
  file: FileIcon,
  bookmark: Bookmark,
};

interface PendingLaunchIntent {
  type: "open" | "create" | "invalid";
  kind?: MaterialKind;
  id?: string;
  message?: string;
}

export function MaterialsPage() {
  const { search, locationKey, navigate } = useRouter();
  const { notify } = useHub();

  const [entries, setEntries] = useState<MaterialSnapshot[]>([]);
  const [listLoading, setListLoading] = useState(false);
  const [listError, setListError] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [nextAfter, setNextAfter] = useState<string | null>(null);
  const [applied, setApplied] = useState<MaterialFilter>(EMPTY_MATERIAL_FILTER);

  // Filter form drafts
  const [queryDraft, setQueryDraft] = useState("");
  const [kindDraft, setKindDraft] = useState<"" | MaterialKind>("");
  const [collectionDraft, setCollectionDraft] = useState("");
  const [tagDraft, setTagDraft] = useState("");

  // Library snapshot statistics (from local synced snapshots)
  const [allSnapshots, setAllSnapshots] = useState<MaterialSnapshot[]>([]);

  // Detail & editor state
  const [selected, setSelected] = useState<MaterialSnapshot | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [editing, setEditing] = useState<EditingMaterial | null>(null);
  const [editorSessionKey, setEditorSessionKey] = useState(0);
  const [conflictSnapshot, setConflictSnapshot] =
    useState<MaterialSnapshot | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<MaterialSnapshot | null>(
    null,
  );
  const [deleteBusy, setDeleteBusy] = useState(false);

  const listSerialRef = useRef(0);
  const detailSerialRef = useRef(0);
  const appliedRef = useRef(applied);
  const selectedRef = useRef(selected);
  const editingRef = useRef(editing);
  const launchIntentRef = useRef<PendingLaunchIntent | null>(null);
  const loadEntriesRef = useRef<
    (options?: { append?: boolean; conditions?: MaterialFilter }) => Promise<void>
  >(async () => {});
  const openEntryRef = useRef<
    (id: string, fallback?: MaterialSnapshot | null) => Promise<void>
  >(async () => {});

  useEffect(() => {
    appliedRef.current = applied;
    selectedRef.current = selected;
    editingRef.current = editing;
  });

  const { runtime, state: moduleState } = useModuleRuntime({
    area: "material",
    scope: "material",
    schema: materialSync,
    failure: materialFailure,
    binaryFallbackCode: "material_file_unavailable",
    onlineStatusMessage: "已接入。笔记、文件与书签可在这里整理。",
    offlineStatusMessage:
      "离线本机副本，登录尚未验证。仅可查看已缓存的文字和文件元数据，文件字节需联网。",
    pendingStatusMessage: "上次资料请求结果未知，请原样重试。",
    signedOutMessage: "已退出。资料内容已从页面隐藏。",
    pendingWrites: {
      validReceipt: validMaterialReceipt,
      async confirmed(result, item, reload) {
        const material = result.material as MaterialSnapshot | undefined;
        if (material && editingRef.current?.id === material.id) {
          setEditing(null);
          setConflictSnapshot(null);
        }
        if (material?.deleted) {
          setDeleteTarget(null);
          if (selectedRef.current?.id === material.id) {
            setSelected(null);
          }
          notify("success", "资料已删除", "已保留删除标记，文件进入回收宽限期。");
        } else if (material) {
          if (selectedRef.current?.id === material.id) {
            setSelected(structuredClone(material));
          }
          notify("success", "资料已保存", `当前版本 ${material.version}。`);
        }
        await reload();
        setAllSnapshots(activeMaterialsFromState(item.own));
      },
      rejected(error, _item, setStatus) {
        setDeleteBusy(false);
        const current = error.data?.current as MaterialSnapshot | undefined;
        if (
          error.code === "version_conflict" &&
          current &&
          editingRef.current?.id === current.id
        ) {
          setConflictSnapshot(current);
        }
        if (error.code === "material_deleted" && editingRef.current) {
          setConflictSnapshot(current ?? null);
        }
        setStatus(error.message, true);
        notify("error", "操作未完成", error.message);
        void loadEntriesRef.current({ conditions: appliedRef.current });
      },
      show(error, _item, setStatus) {
        setDeleteBusy(false);
        setStatus(error.message || "操作未完成。", true);
        notify("error", "资料请求状态", error.message || "操作未完成。");
      },
    },
    onSnapshotsChanged(own) {
      setAllSnapshots(activeMaterialsFromState(own));
      const curSelected = selectedRef.current;
      if (curSelected) {
        const latest = currentMaterialFromState(own, curSelected.id);
        if (latest?.deleted && latest.version > curSelected.version) {
          setSelected(null);
        } else if (latest && latest.version > curSelected.version) {
          setSelected(structuredClone(latest));
        }
      }
    },
    async onActivated(own) {
      setAllSnapshots(activeMaterialsFromState(own));
      await loadEntriesRef.current({ conditions: appliedRef.current });
    },
    async onRefreshed(own) {
      setAllSnapshots(activeMaterialsFromState(own));
      await loadEntriesRef.current({ conditions: appliedRef.current });
    },
    onDisconnected() {
      listSerialRef.current++;
      detailSerialRef.current++;
      setEntries([]);
      setAllSnapshots([]);
      setSelected(null);
      setEditing(null);
      setConflictSnapshot(null);
      setDeleteTarget(null);
      setDeleteBusy(false);
      setHasMore(false);
      setNextAfter(null);
      setListError(null);
    },
  });

  const loadEntries = useCallback(
    async ({
      append = false,
      conditions = appliedRef.current,
    }: { append?: boolean; conditions?: MaterialFilter } = {}) => {
      const own = runtime.io.session;
      if (!own) return;
      const ticket = ++listSerialRef.current;
      setListLoading(true);
      setListError(null);
      try {
        const after = append ? nextAfter : null;
        let items: MaterialSnapshot[];
        let more: boolean;
        let cursor: string | null;

        if (own.offline) {
          const allLocal = activeMaterialsFromState(own);
          setAllSnapshots(allLocal);
          const matches = filterOfflineMaterials(allLocal, conditions, after);
          items = matches.slice(0, 25);
          more = matches.length > 25;
          cursor = more ? (items.at(-1)?.id ?? null) : null;
        } else {
          const params = new URLSearchParams({ limit: "25" });
          if (conditions.kind) params.set("kind", conditions.kind);
          if (conditions.tag) params.set("tag", conditions.tag);
          if (conditions.q) params.set("q", conditions.q);
          if (conditions.collection !== null) {
            params.set("collection", conditions.collection);
          }
          if (after) params.set("after", after);

          const response = await runtime.io.api<MaterialListResponse>(
            `/materials/entries?${params}`,
          );
          if (
            !Array.isArray(response.items) ||
            response.items.length > 25 ||
            typeof response.has_more !== "boolean" ||
            (response.has_more && !validMaterialId(response.next_after))
          ) {
            throw new Error("资料列表格式无效。");
          }
          items = response.items
            .map((item) => validateMaterial(item))
            .filter((item) => !item.deleted);
          more = response.has_more;
          cursor = more ? response.next_after : null;
        }

        if (own !== runtime.io.session || ticket !== listSerialRef.current) {
          return;
        }

        setEntries((prev) => (append ? [...prev, ...items] : items));
        setHasMore(more);
        setNextAfter(cursor);
        setApplied(conditions);
        setAllSnapshots(activeMaterialsFromState(own));

        const curSelected = selectedRef.current;
        if (curSelected) {
          const latest = currentMaterialFromState(own, curSelected.id);
          if (latest?.deleted && latest.version > curSelected.version) {
            setSelected(null);
          } else if (latest && latest.version > curSelected.version) {
            setSelected(structuredClone(latest));
          }
        }
      } catch (error) {
        if (own === runtime.io.session && ticket === listSerialRef.current) {
          const message =
            error instanceof Error ? error.message : "查找未完成，请重试。";
          setListError(message);
        }
      } finally {
        if (own === runtime.io.session && ticket === listSerialRef.current) {
          setListLoading(false);
        }
      }
    },
    [runtime, nextAfter],
  );

  const openEntry = useCallback(
    async (id: string, fallback: MaterialSnapshot | null = null) => {
      const own = runtime.io.session;
      if (!own) return;
      const ticket = ++detailSerialRef.current;
      setDetailLoading(true);
      try {
        let entry: MaterialSnapshot | null;
        if (own.offline) {
          entry = currentMaterialFromState(own, id) ?? fallback;
        } else {
          const response = await runtime.io.api<MaterialEntryResponse>(
            `/materials/entries/${encodeURIComponent(id)}`,
          );
          entry = response.material;
        }
        if (own !== runtime.io.session || ticket !== detailSerialRef.current) {
          return;
        }
        if (!entry || entry.deleted) {
          const msg = "这项资料已删除或尚未同步到本机。";
          runtime.setStatus(msg, true);
          notify("warning", "无法打开资料", msg);
          return;
        }
        validateMaterial(entry);
        setSelected(structuredClone(entry));
      } catch (error) {
        if (own === runtime.io.session && ticket === detailSerialRef.current) {
          const msg =
            error instanceof Error ? error.message : "打开资料失败，请重试。";
          runtime.setStatus(msg, true);
          notify("error", "无法打开资料", msg);
        }
      } finally {
        if (own === runtime.io.session && ticket === detailSerialRef.current) {
          setDetailLoading(false);
        }
      }
    },
    [runtime, notify],
  );

  useEffect(() => {
    loadEntriesRef.current = loadEntries;
    openEntryRef.current = openEntry;
  }, [loadEntries, openEntry]);

  const openEditor = useCallback(
    (kind: MaterialKind, snapshot: MaterialSnapshot | null = null) => {
      setConflictSnapshot(null);
      setEditing({
        id: snapshot?.id ?? crypto.randomUUID(),
        kind,
        snapshot: snapshot ? structuredClone(snapshot) : null,
      });
      setEditorSessionKey((k) => k + 1);
    },
    [],
  );

  // Parse deep links (?open=entry&id=... or ?create=note|file|bookmark) and clean URL once.
  useEffect(() => {
    if (!search) return;
    const params = new URLSearchParams(search);
    const hasOpen = params.has("open");
    const hasCreate = params.has("create");
    if (!hasOpen && !hasCreate) return;

    if (hasOpen) {
      const openType = params.get("open");
      const openId = params.get("id");
      const valid =
        openType === "entry" &&
        params.getAll("open").length === 1 &&
        params.getAll("id").length === 1 &&
        validMaterialId(openId);
      params.delete("open");
      params.delete("id");
      if (hasCreate) params.delete("create");
      const qs = params.toString();
      navigate(`/materials${qs ? `?${qs}` : ""}`, { replace: true });
      launchIntentRef.current = valid
        ? { type: "open", id: openId }
        : { type: "invalid", message: "关联入口的对象身份无效。" };
      return;
    }

    if (hasCreate) {
      const createKind = params.get("create");
      const valid =
        params.getAll("create").length === 1 &&
        (createKind === "note" ||
          createKind === "file" ||
          createKind === "bookmark");
      params.delete("create");
      const qs = params.toString();
      navigate(`/materials${qs ? `?${qs}` : ""}`, { replace: true });
      launchIntentRef.current = valid
        ? { type: "create", kind: createKind }
        : {
            type: "invalid",
            message: "新建入口类型无效，请从资料页选择新建操作。",
          };
    }
  }, [search, locationKey, navigate]);

  // Execute queued deep link intent once the module session is ready and unlocked.
  useEffect(() => {
    if (!moduleState.available) return;
    const intent = launchIntentRef.current;
    if (!intent) return;
    launchIntentRef.current = null;
    queueMicrotask(() => {
      if (intent.type === "open" && intent.id) {
        void openEntryRef.current(intent.id);
      } else if (intent.type === "create" && intent.kind) {
        openEditor(intent.kind, null);
      } else if (intent.type === "invalid" && intent.message) {
        runtime.setStatus(intent.message, true);
        notify("warning", "入口参数无效", intent.message);
      }
    });
  }, [moduleState.available, moduleState.version, locationKey, openEditor, runtime, notify]);

  const collections = useMemo(() => {
    const names = new Set<string>();
    for (const item of allSnapshots) {
      if (item.data?.collection) names.add(item.data.collection);
    }
    for (const item of entries) {
      if (item.data?.collection) names.add(item.data.collection);
    }
    if (applied.collection) names.add(applied.collection);
    return [...names].sort();
  }, [allSnapshots, entries, applied.collection]);

  const tags = useMemo(() => {
    const set = new Set<string>();
    for (const item of allSnapshots) {
      for (const tag of item.data?.tags ?? []) set.add(tag);
    }
    for (const item of entries) {
      for (const tag of item.data?.tags ?? []) set.add(tag);
    }
    return [...set].sort();
  }, [allSnapshots, entries]);

  const collectionOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [
      { value: "", label: "全部分类" },
      { value: UNFILED_VALUE, label: "未分类" },
    ];
    for (const name of collections) {
      opts.push({ value: `${COLLECTION_PREFIX}${name}`, label: name });
    }
    return opts;
  }, [collections]);

  const appliedChips = useMemo(() => {
    const chips: string[] = [];
    if (applied.q) chips.push(`关键词：${applied.q}`);
    if (applied.kind) chips.push(`类型：${MATERIAL_KINDS[applied.kind]}`);
    if (applied.collection !== null) {
      chips.push(`分类：${applied.collection || "未分类"}`);
    }
    if (applied.tag) chips.push(`标签：#${applied.tag}`);
    return chips;
  }, [applied]);

  const readDraftFilter = (): MaterialFilter => ({
    kind: kindDraft,
    collection:
      collectionDraft === UNFILED_VALUE
        ? ""
        : collectionDraft.startsWith(COLLECTION_PREFIX)
          ? collectionDraft.slice(COLLECTION_PREFIX.length)
          : null,
    tag: tagDraft.trim(),
    q: queryDraft.trim(),
  });

  const handleSearchSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!moduleState.available || listLoading) return;
    void loadEntries({ conditions: readDraftFilter() });
  };

  const handleClearFilters = () => {
    if (!moduleState.available || listLoading) return;
    setQueryDraft("");
    setKindDraft("");
    setCollectionDraft("");
    setTagDraft("");
    void loadEntries({ conditions: EMPTY_MATERIAL_FILTER });
  };

  const handleSave = (target: EditingMaterial, data: MaterialEntryData) => {
    const operation: MaterialOperation = target.snapshot
      ? { type: "replace", data }
      : { type: "create", kind: target.kind, data };
    void runtime.commit("/materials/commands", "POST", {
      request_id: crypto.randomUUID(),
      material_id: target.id,
      base_version: target.snapshot?.version ?? 0,
      operation,
    });
  };

  const handleConfirmDelete = async () => {
    const target = deleteTarget;
    if (!target || !moduleState.online || deleteBusy) return;
    setDeleteBusy(true);
    try {
      await runtime.commit("/materials/commands", "POST", {
        request_id: crypto.randomUUID(),
        material_id: target.id,
        base_version: target.version,
        operation: { type: "delete" },
      });
    } finally {
      setDeleteBusy(false);
      setDeleteTarget(null);
    }
  };

  const syncedLatestForEditor = editing && moduleState.session
    ? currentMaterialFromState(moduleState.session, editing.id)
    : null;

  const totalCount = moduleState.session?.offline
    ? allSnapshots.length
    : Math.max(allSnapshots.length, entries.length);

  return (
    <div className="space-y-5">
      {moduleState.isPendingWrite ? (
        <StatusBanner
          tone="warning"
          action={
            <Button
              variant="primary"
              size="sm"
              disabled={!moduleState.session || moduleState.busy || moduleState.session.offline}
              onClick={() => void runtime.sendPending()}
            >
              <RotateCw />
              <span>原样重试资料请求</span>
            </Button>
          }
        >
          <div className="flex items-center gap-2">
            <AlertTriangle className="size-4 shrink-0" />
            <span>上次资料请求结果未知，请原样重试以核对服务器结果。</span>
          </div>
        </StatusBanner>
      ) : null}

      <div className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <div className="flex flex-wrap items-center gap-2.5">
            <h1 className="text-2xl font-semibold tracking-tight text-ink">
              资料
            </h1>
            {moduleState.session?.offline ? (
              <Badge variant="warning">离线副本</Badge>
            ) : null}
          </div>
          <p className="mt-1 text-xs text-ink-secondary tabular-nums">
            {moduleState.session
              ? `${totalCount} 项资料 · ${collections.length} 个分类`
              : "笔记、文件附件与书签归档"}
          </p>
        </div>

        <div className="grid grid-cols-3 gap-2 sm:flex sm:flex-wrap">
          <Button
            variant="primary"
            size="sm"
            disabled={!moduleState.available}
            onClick={() => openEditor("note")}
          >
            <FilePlus2 />
            <span>新建笔记</span>
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={!moduleState.available}
            onClick={() => openEditor("file")}
          >
            <Upload />
            <span>上传文件</span>
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={!moduleState.available}
            onClick={() => openEditor("bookmark")}
          >
            <Bookmark />
            <span>添加书签</span>
          </Button>
        </div>
      </div>

      <div className="grid grid-cols-1 items-start gap-5 lg:grid-cols-[minmax(320px,390px)_minmax(0,1fr)]">
        <section
          aria-label="资料列表"
          className={cn(
            "min-w-0 rounded-xl border border-line-subtle bg-surface shadow-[0_1px_2px_rgba(0,0,0,0.2)]",
            selected && "hidden lg:block",
          )}
        >
          <form
            onSubmit={handleSearchSubmit}
            autoComplete="off"
            className="space-y-3 border-b border-line-subtle p-4"
          >
            <div className="flex gap-2">
              <Input
                type="search"
                maxLength={256}
                value={queryDraft}
                disabled={!moduleState.session}
                placeholder="搜索标题、正文、网址或文件名…"
                aria-label="资料关键词"
                leadingIcon={<Search />}
                onChange={(e) => setQueryDraft(e.target.value)}
              />
              <Button
                type="submit"
                variant="secondary"
                disabled={!moduleState.available || listLoading}
              >
                查找
              </Button>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <Select
                aria-label="资料类型筛选"
                value={kindDraft}
                options={MATERIAL_KIND_OPTIONS}
                disabled={!moduleState.session}
                onValueChange={(next) => setKindDraft(next as "" | MaterialKind)}
              />
              <Select
                aria-label="资料分类筛选"
                value={collectionDraft}
                options={collectionOptions}
                searchable={collections.length > 6}
                searchPlaceholder="筛选分类…"
                disabled={!moduleState.session}
                onValueChange={setCollectionDraft}
              />
            </div>

            <div className="space-y-1.5">
              <div className="flex items-center gap-2">
                <Input
                  maxLength={64}
                  value={tagDraft}
                  disabled={!moduleState.session}
                  placeholder="精确标签筛选…"
                  aria-label="精确标签"
                  onChange={(e) => setTagDraft(e.target.value)}
                />
                {tagDraft ? (
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label="清空标签输入"
                    onClick={() => setTagDraft("")}
                  >
                    <X />
                  </Button>
                ) : null}
              </div>

              {tags.length > 0 ? (
                <div className="flex flex-wrap gap-1">
                  {tags.slice(0, 8).map((tag) => (
                    <button
                      key={tag}
                      type="button"
                      disabled={!moduleState.session}
                      onClick={() => setTagDraft(tag)}
                      className={cn(
                        "cursor-pointer rounded border px-1.5 py-0.5 text-[11px] transition-colors disabled:opacity-45",
                        tagDraft === tag
                          ? "border-accent/40 bg-accent-soft text-[#d4daff]"
                          : "border-line-subtle bg-input text-ink-muted hover:border-line hover:text-ink-secondary",
                      )}
                    >
                      #{tag}
                    </button>
                  ))}
                </div>
              ) : null}
            </div>

            {appliedChips.length > 0 ? (
              <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line-subtle/70 pt-2.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[11px] text-ink-muted">已应用</span>
                  {appliedChips.map((chip) => (
                    <Badge key={chip} variant="accent">
                      {chip}
                    </Badge>
                  ))}
                </div>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={!moduleState.available || listLoading}
                  onClick={handleClearFilters}
                  className="h-7 px-2 text-xs text-ink-secondary"
                >
                  清除筛选
                </Button>
              </div>
            ) : null}
          </form>

          <div className="flex items-center justify-between px-4 py-2 text-[11px] text-ink-muted">
            <span role="status" aria-live="polite">
              {listError
                ? `查找失败：${listError}`
                : moduleState.session
                  ? [
                      moduleState.session.offline ? "离线副本" : "",
                      `${entries.length} 项结果`,
                      hasMore ? "还有更多" : "",
                    ]
                      .filter(Boolean)
                      .join(" · ")
                  : "等待登录…"}
            </span>
          </div>

          <div className="max-h-[calc(100dvh-340px)] min-h-[200px] overflow-y-auto px-2 pb-2">
            {listLoading && entries.length === 0 ? (
              <div className="space-y-2 p-2">
                <Skeleton className="h-16 w-full rounded-lg" />
                <Skeleton className="h-16 w-full rounded-lg" />
                <Skeleton className="h-16 w-full rounded-lg" />
              </div>
            ) : !moduleState.session ? (
              <div className="p-2">
                <EmptyState
                  icon={<FolderOpen />}
                  title="登录后浏览资料库"
                  description="同步笔记、书签与文件元数据后可在线或离线检索。"
                />
              </div>
            ) : entries.length === 0 ? (
              <div className="p-2">
                <EmptyState
                  icon={<FileText />}
                  title="没有符合条件的资料"
                  description="调整筛选条件，或创建新的笔记、文件或书签。"
                  action={
                    appliedChips.length > 0 ? (
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={handleClearFilters}
                      >
                        清除筛选
                      </Button>
                    ) : null
                  }
                />
              </div>
            ) : (
              <ul className="space-y-1">
                {entries.map((item) => {
                  const data = item.data;
                  if (!data) return null;
                  const Icon = KIND_ICONS[item.kind];
                  const active = selected?.id === item.id;
                  return (
                    <li key={item.id}>
                      <button
                        type="button"
                        aria-current={active ? "true" : undefined}
                        disabled={!moduleState.available && !active}
                        onClick={() => void openEntry(item.id, item)}
                        className={cn(
                          "group relative flex w-full cursor-pointer flex-col gap-1.5 rounded-lg border px-3 py-2.5 text-left transition-colors",
                          "focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
                          active
                            ? "border-accent/35 bg-accent-soft/75"
                            : "border-transparent hover:border-line-subtle hover:bg-surface-hover",
                        )}
                      >
                        {active ? (
                          <span
                            aria-hidden="true"
                            className="absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-r-full bg-accent"
                          />
                        ) : null}
                        <div className="flex items-start gap-2">
                          <Icon
                            className={cn(
                              "mt-0.5 size-4 shrink-0",
                              active ? "text-accent" : "text-ink-muted",
                            )}
                          />
                          <span
                            className={cn(
                              "min-w-0 flex-1 text-[13px] font-medium break-words",
                              active ? "text-white" : "text-ink",
                            )}
                          >
                            {data.title}
                          </span>
                        </div>
                        <p className="pl-6 text-[11px] text-ink-muted tabular-nums">
                          {MATERIAL_KINDS[item.kind]} ·{" "}
                          {data.collection || "未分类"}
                          {data.file ? ` · ${formatFileSize(data.file.bytes)}` : ""}
                        </p>
                        {data.tags.length > 0 ? (
                          <div className="flex flex-wrap gap-1 pl-6">
                            {data.tags.slice(0, 4).map((tag) => (
                              <span
                                key={tag}
                                className="rounded bg-canvas/70 px-1.5 py-0.5 text-[10px] text-ink-secondary"
                              >
                                #{tag}
                              </span>
                            ))}
                            {data.tags.length > 4 ? (
                              <span className="text-[10px] text-ink-muted">
                                +{data.tags.length - 4}
                              </span>
                            ) : null}
                          </div>
                        ) : null}
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}

            {hasMore ? (
              <div className="px-2 pt-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!moduleState.available || listLoading}
                  onClick={() => void loadEntries({ append: true })}
                  className="w-full"
                >
                  {listLoading ? "加载中…" : "加载更多资料"}
                </Button>
              </div>
            ) : null}
          </div>
        </section>

        <section
          aria-label="资料阅读区"
          className={cn("min-w-0", !selected && "hidden lg:block")}
        >
          {detailLoading && !selected ? (
            <div className="rounded-xl border border-line-subtle bg-surface p-6">
              <Skeleton className="h-7 w-2/3" />
              <Skeleton className="mt-4 h-4 w-1/3" />
              <Skeleton className="mt-6 h-40 w-full rounded-xl" />
            </div>
          ) : selected ? (
            <MaterialDetail
              entry={selected}
              io={runtime.io}
              binary={runtime.binary}
              available={moduleState.available}
              online={moduleState.online}
              offline={Boolean(moduleState.session?.offline)}
              onBack={() => setSelected(null)}
              onEdit={() => openEditor(selected.kind, selected)}
              onDelete={() => setDeleteTarget(selected)}
              onDownloadStatus={(tone, message) => {
                runtime.setStatus(message, tone === "error");
                notify(tone, tone === "success" ? "下载开始" : "下载失败", message);
              }}
            />
          ) : (
            <div className="flex min-h-[420px] items-center justify-center rounded-xl border border-line-subtle bg-surface p-6">
              <EmptyState
                icon={<FolderOpen />}
                title="选择一项资料"
                description="从左侧列表打开笔记、书签或文件，查看完整内容与跨模块关联。"
                className="border-0"
              />
            </div>
          )}
        </section>
      </div>

      <footer className="text-center text-xs text-ink-muted">
        书签仅保存网址与备注 · 文件上传和下载需联网 · 单文件最多 32 MiB
      </footer>

      <MaterialEditorDialog
        key={`${editorSessionKey}-${editing?.id ?? "none"}`}
        open={editing !== null}
        editing={editing}
        io={runtime.io}
        binary={runtime.binary}
        available={moduleState.available}
        online={moduleState.online}
        offline={Boolean(moduleState.session?.offline)}
        busy={moduleState.busy}
        existingCollections={collections}
        existingTags={tags}
        syncedLatest={syncedLatestForEditor}
        conflictSnapshot={conflictSnapshot}
        onPreparingChange={(preparing) => runtime.setPreparing(preparing)}
        onReloadLatest={(latest) => {
          setConflictSnapshot(null);
          openEditor(latest.kind, latest);
        }}
        onSave={handleSave}
        onClose={() => {
          setEditing(null);
          setConflictSnapshot(null);
        }}
        onStatus={(tone, message) => {
          runtime.setStatus(message, tone === "error");
          notify(tone, tone === "success" ? "文件已上传" : "上传提示", message);
        }}
      />

      <AlertDialog
        open={deleteTarget !== null}
        onOpenChange={(next) => {
          if (!next && !deleteBusy) setDeleteTarget(null);
        }}
        title="删除此资料？"
        description={
          deleteTarget?.data ? (
            <span>
              确认删除「<strong className="text-ink">{deleteTarget.data.title}</strong>」？删除后将保留删除标记，且不可用原 ID 复活；若为文件，其字节将在宽限期后回收。
            </span>
          ) : (
            ""
          )
        }
        confirmLabel="确认删除"
        destructive
        busy={deleteBusy}
        onConfirm={handleConfirmDelete}
      />
    </div>
  );
}
