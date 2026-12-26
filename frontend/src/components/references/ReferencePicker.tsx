import { ChevronDown, Link2, Plus, Search, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import {
  isValidReferenceLink,
  REFERENCE_KIND_LIST,
  REFERENCE_KINDS,
  resolveReference,
  searchReferences,
} from "@/core/references";
import type { SearchItem, SearchKind, WorkspaceIO } from "@/core/types";
import { cn } from "@/lib/utils";

export interface ReferenceLink {
  kind: SearchKind;
  id: string;
}

const MAX_LINKS = 32;
const encoder = new TextEncoder();

function utf8Bytes(value: string): number {
  return encoder.encode(value).length;
}

function parseLinksText(value: string): { kind: string; id: string }[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const idx = line.indexOf(":");
      if (idx === -1) return { kind: "", id: line };
      return {
        kind: line.slice(0, idx).trim(),
        id: line.slice(idx + 1).trim(),
      };
    });
}

function formatLinksText(links: ReferenceLink[]): string {
  return links.map((link) => `${link.kind}:${link.id}`).join("\n");
}

const KIND_OPTIONS: SelectOption[] = REFERENCE_KIND_LIST.map(([value, label]) => ({
  value,
  label,
}));

export function ReferencePicker({
  io,
  links,
  disabled,
  offline,
  onChange,
  saveHint = "已加入关联列表，保存后生效。",
}: {
  io: WorkspaceIO;
  links: ReferenceLink[];
  disabled: boolean;
  offline: boolean;
  onChange: (next: ReferenceLink[]) => void;
  saveHint?: string;
}) {
  const [kind, setKind] = useState<SearchKind>("material");
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<SearchItem[]>([]);
  const [message, setMessage] = useState(
    "联网可按类型与关键词查找对象；离线可保留或移除已有引用。",
  );
  const [resolvedMap, setResolvedMap] = useState<
    Record<string, SearchItem | null | "error">
  >({});
  const [rawOpen, setRawOpen] = useState(false);
  const linksKey = links.map((link) => `${link.kind}:${link.id}`).join("\n");
  const [rawState, setRawState] = useState<{
    base: string;
    text: string;
    error: string;
  }>({ base: linksKey, text: linksKey, error: "" });
  const rawDraft = rawState.base === linksKey ? rawState.text : linksKey;
  const rawError = rawState.base === linksKey ? rawState.error : "";
  const searchSerialRef = useRef(0);
  const resolveSerialRef = useRef(0);

  useEffect(() => {
    const own = io.session;
    const ticket = ++resolveSerialRef.current;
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
    ).then((entries) => {
      if (cancelled || ticket !== resolveSerialRef.current || own !== io.session) {
        return;
      }
      setResolvedMap(Object.fromEntries(entries));
    });
    return () => {
      cancelled = true;
    };
  }, [io, io.session, offline, linksKey, links]);

  const handleSearch = async () => {
    if (disabled || offline || searching) return;
    const trimmed = query.trim();
    if (utf8Bytes(trimmed) > 256) {
      setMessage("搜索关键词最多 256 字节，请缩短关键词。");
      return;
    }
    const own = io.session;
    const ticket = ++searchSerialRef.current;
    setSearching(true);
    setMessage("正在查找…");
    try {
      const found = await searchReferences(io, { kind, q: trimmed, limit: 20 });
      if (ticket !== searchSerialRef.current || own !== io.session) return;
      setResults(found.items);
      setMessage(
        found.has_more
          ? "只显示前 20 项，请缩小关键词。"
          : found.items.length
            ? "选择对象将添加弱引用，不会修改目标对象。"
            : "没有符合条件的对象。",
      );
    } catch (error) {
      if (ticket !== searchSerialRef.current) return;
      setResults([]);
      setMessage(error instanceof Error ? error.message : "查找失败，请重试。");
    } finally {
      if (ticket === searchSerialRef.current) setSearching(false);
    }
  };

  const addLink = (item: SearchItem) => {
    if (disabled) return;
    if (links.some((link) => link.kind === item.kind && link.id === item.id)) {
      setMessage("此对象已在关联列表中。");
      return;
    }
    if (links.length >= MAX_LINKS) {
      setMessage(`每个对象最多 ${MAX_LINKS} 条关联。`);
      return;
    }
    onChange([...links, { kind: item.kind, id: item.id }]);
    setResolvedMap((prev) => ({ ...prev, [`${item.kind}:${item.id}`]: item }));
    setMessage(saveHint);
  };

  const removeLink = (index: number) => {
    if (disabled) return;
    const next = [...links];
    next.splice(index, 1);
    onChange(next);
  };

  const applyRawText = () => {
    const parsed = parseLinksText(rawDraft);
    if (parsed.length > MAX_LINKS) {
      setRawState({
        base: linksKey,
        text: rawDraft,
        error: `关联最多 ${MAX_LINKS} 条。`,
      });
      return;
    }
    const seen = new Set<string>();
    const valid: ReferenceLink[] = [];
    for (const entry of parsed) {
      if (!isValidReferenceLink(entry)) {
        setRawState({
          base: linksKey,
          text: rawDraft,
          error: `无效引用「${entry.kind}:${entry.id}」。请使用 类型:ID（支持 todo/project/event/finance/mail/material）。`,
        });
        return;
      }
      const key = `${entry.kind}:${entry.id}`;
      if (seen.has(key)) {
        setRawState({
          base: linksKey,
          text: rawDraft,
          error: `存在重复引用：${key}`,
        });
        return;
      }
      seen.add(key);
      valid.push(entry);
    }
    setRawState({
      base: formatLinksText(valid),
      text: formatLinksText(valid),
      error: "",
    });
    onChange(valid);
  };

  return (
    <div className="space-y-3 rounded-xl border border-line-subtle bg-input/60 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-xs font-medium text-ink">
          <Link2 className="size-3.5 text-accent" />
          <span>跨模块关联</span>
          <Badge variant="secondary">
            {links.length}/{MAX_LINKS}
          </Badge>
        </div>
        <span className="text-[11px] text-ink-muted">
          弱引用打开原对象，目标删除后仍保留标识
        </span>
      </div>

      <div className="grid grid-cols-1 gap-2 sm:grid-cols-[148px_minmax(0,1fr)_auto]">
        <Select
          aria-label="关联对象类型"
          value={kind}
          options={KIND_OPTIONS}
          disabled={disabled || offline}
          onValueChange={(next) => {
            searchSerialRef.current++;
            setKind(next as SearchKind);
            setResults([]);
            setSearching(false);
          }}
        />
        <Input
          type="search"
          maxLength={256}
          value={query}
          disabled={disabled || offline}
          placeholder="搜索目标标题或关键词…"
          aria-label="关联关键词"
          leadingIcon={<Search />}
          onChange={(e) => {
            searchSerialRef.current++;
            setQuery(e.target.value);
            setResults([]);
            setSearching(false);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void handleSearch();
            }
          }}
        />
        <Button
          variant="outline"
          disabled={disabled || offline || searching}
          onClick={() => void handleSearch()}
        >
          {searching ? "查找中…" : "查找对象"}
        </Button>
      </div>

      <p role="status" className="text-[11px] leading-relaxed text-ink-muted">
        {message}
      </p>

      {results.length > 0 ? (
        <ul className="max-h-48 divide-y divide-line-subtle overflow-y-auto rounded-lg border border-line-subtle bg-surface">
          {results.map((item) => {
            const exists = links.some(
              (link) => link.kind === item.kind && link.id === item.id,
            );
            return (
              <li
                key={`${item.kind}:${item.id}`}
                className="flex items-center justify-between gap-2.5 px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <Badge variant="accent" className="shrink-0">
                      {REFERENCE_KINDS[item.kind]}
                    </Badge>
                    <span className="truncate text-xs font-medium text-ink">
                      {item.title || "未命名对象"}
                    </span>
                  </div>
                  {item.detail ? (
                    <p className="mt-0.5 truncate text-[11px] text-ink-muted">
                      {item.detail}
                    </p>
                  ) : null}
                </div>
                <Button
                  variant={exists ? "ghost" : "subtle"}
                  size="sm"
                  disabled={disabled || exists}
                  onClick={() => addLink(item)}
                >
                  <Plus />
                  <span>{exists ? "已添加" : "添加"}</span>
                </Button>
              </li>
            );
          })}
        </ul>
      ) : null}

      {links.length > 0 ? (
        <ul className="space-y-1.5">
          {links.map((link, index) => {
            const key = `${link.kind}:${link.id}`;
            const resolved = resolvedMap[key];
            const label =
              resolved && resolved !== "error"
                ? resolved.title || "未命名对象"
                : key;
            const hint =
              resolved === undefined
                ? "核对中…"
                : resolved === "error"
                  ? "暂无法核对，原引用保留"
                  : resolved === null
                    ? offline
                      ? "本机未缓存或已删除，联网后核对"
                      : "目标已删除或不可用，原引用保留"
                    : resolved.detail;
            return (
              <li
                key={key}
                className="flex items-center justify-between gap-2 rounded-lg border border-line-subtle bg-surface px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Badge variant="outline">
                      {REFERENCE_KINDS[link.kind]}
                    </Badge>
                    <span className="truncate text-xs font-medium text-ink">
                      {label}
                    </span>
                  </div>
                  <p className="mt-0.5 truncate font-mono text-[11px] text-ink-muted">
                    {link.id}
                    {hint ? ` · ${hint}` : ""}
                  </p>
                </div>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`移除关联 ${key}`}
                  disabled={disabled}
                  onClick={() => removeLink(index)}
                  className="text-ink-muted hover:text-danger"
                >
                  <Trash2 />
                </Button>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="text-[11px] text-ink-muted">暂未添加任何关联对象。</p>
      )}

      <div className="border-t border-line-subtle/70 pt-2">
        <button
          type="button"
          onClick={() => setRawOpen((prev) => !prev)}
          aria-expanded={rawOpen}
          className="inline-flex cursor-pointer items-center gap-1 text-[11px] font-medium text-ink-secondary transition-colors hover:text-ink"
        >
          <ChevronDown
            className={cn(
              "size-3.5 transition-transform",
              rawOpen && "rotate-180",
            )}
          />
          <span>高级：查看或手动编辑 类型:ID</span>
        </button>

        {rawOpen ? (
          <div className="mt-2 space-y-2">
            <textarea
              rows={3}
              value={rawDraft}
              disabled={disabled}
              placeholder={"todo:目标ID\nmaterial:资料ID"}
              aria-label="手动编辑关联（每行 类型:ID）"
              onChange={(e) => {
                setRawState({
                  base: linksKey,
                  text: e.target.value,
                  error: "",
                });
              }}
              className="w-full rounded-lg border border-line bg-canvas px-3 py-2 font-mono text-xs text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none disabled:opacity-45"
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="text-[11px] text-danger">{rawError}</p>
              <Button
                variant="outline"
                size="sm"
                disabled={disabled}
                onClick={applyRawText}
              >
                应用文本关联
              </Button>
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
