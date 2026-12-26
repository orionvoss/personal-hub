import { ArrowUpRight, Link2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AppLink } from "@/app/router";
import { Badge } from "@/components/ui/badge";
import { REFERENCE_KINDS, resolveReference } from "@/core/references";
import type { SearchItem, WorkspaceIO } from "@/core/types";
import type { ReferenceLink } from "./ReferencePicker";

export function ReferenceList({
  io,
  links,
  offline,
  cacheKey,
}: {
  io: WorkspaceIO;
  links: ReferenceLink[];
  offline: boolean;
  cacheKey: string;
}) {
  const [resolvedLinks, setResolvedLinks] = useState<
    Record<string, SearchItem | null | "error">
  >({});
  const resolveSerialRef = useRef(0);
  const linksKey = links.map((link) => `${link.kind}:${link.id}`).join("\n");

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
    ).then((pairs) => {
      if (cancelled || ticket !== resolveSerialRef.current || own !== io.session) {
        return;
      }
      setResolvedLinks(Object.fromEntries(pairs));
    });
    return () => {
      cancelled = true;
    };
  }, [io, io.session, offline, cacheKey, linksKey, links]);

  return (
    <section className="space-y-2.5 border-t border-line-subtle pt-4">
      <div className="flex items-center gap-2 text-xs font-medium text-ink-secondary">
        <Link2 className="size-3.5 text-accent" />
        <span>关联对象</span>
        <Badge variant="secondary">{links.length}</Badge>
      </div>

      {links.length === 0 ? (
        <p className="text-xs text-ink-muted">暂无关联。</p>
      ) : (
        <ul className="space-y-2">
          {links.map((link) => {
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
  );
}
