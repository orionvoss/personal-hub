import { ArrowUpRight, Search } from "lucide-react";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { AppLink, isSpaPath } from "@/app/router";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { useHub } from "@/core/hub-context";
import {
  REFERENCE_KIND_LIST,
  REFERENCE_KINDS,
  searchGlobal,
} from "@/core/references";
import type { SearchItem, SearchKind } from "@/core/types";

const SCOPE_OPTIONS: SelectOption[] = [
  { value: "", label: "所有模块" },
  ...REFERENCE_KIND_LIST.map(([value, label]) => ({ value, label })),
];

const OFFLINE_NOTE =
  "离线搜索覆盖当前页面已同步的标题、描述、标签、地址和笔记，以及该页面已缓存的邮件纯文本。";

export function GlobalSearchDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { sharedAuth, getActiveModule, session, mode } = useHub();
  const titleId = useId();
  const inputRef = useRef<HTMLInputElement>(null);
  const serialRef = useRef(0);

  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<string>("");
  const [loading, setLoading] = useState(false);
  const [items, setItems] = useState<SearchItem[]>([]);
  const [notice, setNotice] = useState("");
  const [searched, setSearched] = useState(false);
  const [resultOffline, setResultOffline] = useState(false);

  const handleOpenChange = (next: boolean) => {
    if (!next) {
      serialRef.current++;
      setQuery("");
      setScope("");
      setItems([]);
      setLoading(false);
      setSearched(false);
      setResultOffline(false);
      setNotice("");
    }
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open) return;
    queueMicrotask(() => inputRef.current?.focus());
  }, [open]);

  const defaultNotice = !session
    ? "登录后可以搜索。"
    : session.offline
      ? OFFLINE_NOTE
      : "输入关键词，或选择一种类型浏览前 20 项。";

  const invalidate = () => {
    serialRef.current++;
    setItems([]);
    setSearched(false);
    setResultOffline(false);
    setNotice(defaultNotice);
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const active = getActiveModule();
    const own = active?.io.session ?? null;
    const ticket = ++serialRef.current;
    if (!own && mode === "signed-out") {
      setNotice("请登录后搜索。");
      return;
    }
    const trimmed = query.trim();
    if (!scope && !trimmed) {
      setNotice("请输入关键词或选择一种对象。");
      return;
    }
    if (new TextEncoder().encode(trimmed).length > 256) {
      setNotice("搜索关键词最多 256 字节。");
      return;
    }

    setLoading(true);
    setItems([]);
    setSearched(false);
    setNotice("正在搜索…");
    try {
      const value = await searchGlobal(
        active?.io ?? null,
        active?.access ?? null,
        sharedAuth.sharedApi,
        {
          kind: scope as SearchKind | "",
          q: trimmed,
        },
      );
      if (ticket !== serialRef.current) return;
      if (active && own && own !== active.io.session) return;
      setItems(value.items);
      setSearched(true);
      setResultOffline(!!value.offline);
      const summary = value.has_more
        ? "显示前 20 项，请缩小范围。"
        : value.items.length
          ? `找到 ${value.items.length} 项。`
          : "没有匹配对象。";
      setNotice(value.offline ? `${summary} ${OFFLINE_NOTE}` : summary);
    } catch (error) {
      if (ticket !== serialRef.current) return;
      setNotice(error instanceof Error ? error.message : "搜索失败，请重试。");
    } finally {
      if (ticket === serialRef.current) setLoading(false);
    }
  };

  return (
    <Dialog
      open={open && mode !== "signed-out"}
      onOpenChange={handleOpenChange}
      title="全局搜索"
      description="跨日程、记账、资料与邮件检索对象，点击结果直达详情。"
      titleId={titleId}
      className="w-[min(640px,calc(100vw-24px))]"
    >
      <form onSubmit={(e) => void handleSubmit(e)} className="space-y-3">
        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-[minmax(0,1fr)_168px_auto]">
          <Input
            ref={inputRef}
            id="search-query"
            type="search"
            maxLength={256}
            autoComplete="off"
            value={query}
            placeholder="输入关键词…"
            aria-label="关键词"
            leadingIcon={<Search />}
            onChange={(e) => {
              setQuery(e.target.value);
              invalidate();
            }}
          />
          <Select
            aria-label="模块范围"
            value={scope}
            options={SCOPE_OPTIONS}
            onValueChange={(next) => {
              setScope(next);
              invalidate();
            }}
          />
          <Button type="submit" variant="primary" disabled={!session || loading}>
            {loading ? "搜索中…" : "搜索"}
          </Button>
        </div>

        <p role="status" className="text-xs leading-relaxed text-ink-muted">
          {notice || defaultNotice}
        </p>

        {resultOffline ? (
          <Badge variant="warning">本机副本结果</Badge>
        ) : null}

        {items.length > 0 ? (
          <ul className="divide-y divide-line-subtle overflow-hidden rounded-xl border border-line-subtle bg-surface">
            {items.map((item) => (
              <li key={`${item.kind}:${item.id}`}>
                <AppLink
                  href={item.href}
                  onClick={() => {
                    if (isSpaPath(item.href)) {
                      handleOpenChange(false);
                    }
                  }}
                  className="group flex items-center justify-between gap-3 px-3.5 py-2.5 transition-colors hover:bg-surface-hover"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <Badge variant="accent" className="shrink-0">
                        {REFERENCE_KINDS[item.kind]}
                      </Badge>
                      <span className="truncate text-[13px] font-medium text-ink group-hover:text-white">
                        {item.title || "未命名对象"}
                      </span>
                    </div>
                    {item.detail ? (
                      <p className="mt-0.5 truncate text-xs text-ink-muted">
                        {item.detail}
                      </p>
                    ) : null}
                  </div>
                  <ArrowUpRight className="size-4 shrink-0 text-ink-muted transition-transform group-hover:-translate-y-0.5 group-hover:translate-x-0.5 group-hover:text-accent" />
                </AppLink>
              </li>
            ))}
          </ul>
        ) : searched && !loading ? (
          <EmptyState
            icon={<Search />}
            title="未找到匹配对象"
            description="尝试缩短关键词，或切换为单个模块范围重新搜索。"
          />
        ) : null}
      </form>
    </Dialog>
  );
}
