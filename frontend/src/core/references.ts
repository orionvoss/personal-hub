import { isNetworkFailure } from "./offline";
import type { AccessClient, SharedAuthClient } from "./storage";
import type {
  ReferenceResponse,
  SearchItem,
  SearchKind,
  SearchResponse,
  SnapshotRecord,
  SyncSession,
  WorkspaceIO,
} from "./types";

const VALID_ID_RE = /^[\w-]{1,64}$/;

export const REFERENCE_KINDS: Record<SearchKind, string> = {
  todo: "日程任务",
  project: "项目／时期",
  event: "事件",
  finance: "记账",
  mail: "邮件",
  material: "资料",
};

export const REFERENCE_KIND_LIST = Object.entries(REFERENCE_KINDS) as [
  SearchKind,
  string,
][];

export function validReferenceId(id: unknown): id is string {
  return typeof id === "string" && VALID_ID_RE.test(id);
}

export function isValidReferenceLink(
  link: unknown,
): link is { kind: SearchKind; id: string } {
  if (!link || typeof link !== "object") return false;
  const candidate = link as { kind?: unknown; id?: unknown };
  return (
    typeof candidate.kind === "string" &&
    Object.hasOwn(REFERENCE_KINDS, candidate.kind) &&
    validReferenceId(candidate.id)
  );
}

export function referenceHref(kind: SearchKind, id: string): string | null {
  if (!validReferenceId(id)) return null;
  switch (kind) {
    case "todo":
    case "project":
    case "event":
      return "/calendar?" + new URLSearchParams({ open: kind, id });
    case "finance":
      return "/finance?" + new URLSearchParams({ open: "entry", id });
    case "mail":
      return "/mail?" + new URLSearchParams({ open: "object", id });
    case "material":
      return "/materials?" + new URLSearchParams({ open: "entry", id });
  }
}

function isValidSearchItem(item: unknown): item is SearchItem {
  if (!item || typeof item !== "object") return false;
  const candidate = item as Partial<SearchItem>;
  return (
    typeof candidate.kind === "string" &&
    Object.hasOwn(REFERENCE_KINDS, candidate.kind) &&
    validReferenceId(candidate.id) &&
    typeof candidate.title === "string" &&
    typeof candidate.detail === "string" &&
    candidate.href === referenceHref(candidate.kind as SearchKind, candidate.id)
  );
}

function cachedTitleFor(kind: SearchKind, snapshot: SnapshotRecord): string {
  const data = (snapshot.data || snapshot) as Record<string, unknown>;
  switch (kind) {
    case "todo":
    case "project":
    case "event":
    case "material":
      return typeof data.title === "string" && data.title
        ? data.title
        : REFERENCE_KINDS[kind];
    case "finance": {
      const terms = data.terms as { name?: unknown } | undefined;
      const revisions = Array.isArray(data.revisions)
        ? (data.revisions.at(-1) as { terms?: { name?: unknown } } | undefined)
        : undefined;
      const candidate =
        data.name ??
        terms?.name ??
        revisions?.terms?.name ??
        data.category ??
        data.note;
      return typeof candidate === "string" && candidate
        ? candidate
        : snapshot.kind === "budget" ? "月预算" : REFERENCE_KINDS[kind];
    }
    case "mail": {
      const candidate = data.subject ?? data.display_name ?? data.label ?? data.address;
      if (typeof candidate === "string" && candidate) return candidate;
      if (snapshot.kind === "folder") return "邮件文件夹";
      if (snapshot.kind === "account") return "邮箱";
      return REFERENCE_KINDS[kind];
    }
  }
}

export function cachedReference(
  session: SyncSession | null,
  link: { kind: SearchKind; id: string },
): SearchItem | null {
  if (!session || !isValidReferenceLink(link)) return null;
  const snapshot = session.state.get(`${link.kind}:${link.id}`);
  if (!snapshot || snapshot.deleted) return null;
  const href = referenceHref(link.kind, link.id);
  if (!href) return null;
  return {
    kind: link.kind,
    id: link.id,
    title: cachedTitleFor(link.kind, snapshot),
    detail: `离线副本 · 版本 ${snapshot.version}`,
    href,
  };
}

export async function resolveReference(
  io: WorkspaceIO,
  link: { kind: SearchKind; id: string },
): Promise<SearchItem | null> {
  const own = io.session;
  if (!own) return null;
  if (own.offline) return cachedReference(own, link);
  const query = new URLSearchParams({ kind: link.kind, id: link.id });
  const result = await io.api<ReferenceResponse>("/references?" + query);
  if (
    result.item !== null &&
    (!isValidSearchItem(result.item) ||
      result.item.kind !== link.kind ||
      result.item.id !== link.id)
  ) {
    throw new Error("关联结果格式无效。");
  }
  return result.item;
}

function extractTerms(kind: SearchKind, data: Record<string, unknown>): unknown[] {
  switch (kind) {
    case "todo":
      return [data.title];
    case "project":
      return [data.title, data.description];
    case "event":
      return [data.title, data.description, data.location];
    case "finance": {
      const terms = data.terms as { name?: unknown } | undefined;
      const revisions = Array.isArray(data.revisions)
        ? (data.revisions.at(-1) as { terms?: { name?: unknown } } | undefined)
        : undefined;
      const from = data.from as { amount?: unknown } | undefined;
      const to = data.to as { amount?: unknown } | undefined;
      return [
        data.name,
        terms?.name,
        revisions?.terms?.name,
        data.label,
        data.category,
        data.note,
        data.date,
        from?.amount,
        to?.amount,
      ];
    }
    case "material": {
      const file = data.file as { filename?: unknown } | undefined;
      const tags = Array.isArray(data.tags) ? data.tags : [];
      return [data.title, data.collection, ...tags, data.content, data.url, file?.filename];
    }
    case "mail": {
      const from = data.from as { address?: unknown; name?: unknown } | undefined;
      const to = Array.isArray(data.to)
        ? data.to.flatMap((a: { address?: unknown; name?: unknown }) => [a?.address, a?.name])
        : [];
      const cc = Array.isArray(data.cc)
        ? data.cc.flatMap((a: { address?: unknown; name?: unknown }) => [a?.address, a?.name])
        : [];
      const bcc = Array.isArray(data.bcc)
        ? data.bcc.flatMap((a: { address?: unknown; name?: unknown }) => [a?.address, a?.name])
        : [];
      const local = data.local as { tags?: unknown[] } | undefined;
      return [
        data.subject,
        data.display_name,
        data.label,
        data.address,
        from?.address,
        from?.name,
        ...to,
        ...cc,
        ...bcc,
        ...(Array.isArray(local?.tags) ? local.tags : []),
      ];
    }
  }
}

async function searchCached(
  io: WorkspaceIO,
  access: AccessClient,
  own: SyncSession,
  {
    kind,
    q,
    limit = 20,
  }: { kind?: SearchKind | ""; q: string; limit?: number },
): Promise<SearchResponse> {
  await access.assertAccess();
  const saved = await access.load();
  if (
    io.session !== own ||
    own.controller.signal.aborted ||
    saved.client?.id !== own.clientId ||
    saved.generation !== own.generation ||
    saved.localAccess === false
  ) {
    throw new Error("当前本机副本已失效。");
  }
  const cachedBodies =
    !kind || kind === "mail" ? await access.loadCache("mailDetails", own) : [];
  if (io.session !== own || own.controller.signal.aborted) {
    throw new Error("当前本机副本已失效。");
  }
  const bodies = new Map(
    cachedBodies
      .filter((body) => body.generation === own.generation)
      .map((body) => [body.id, body]),
  );
  const items: SearchItem[] = [];
  const needle = q.toLowerCase();
  for (const [key, snapshot] of own.state) {
    const entity = key.split(":", 1)[0] as SearchKind;
    if (
      snapshot.deleted ||
      (kind && entity !== kind) ||
      !Object.hasOwn(REFERENCE_KINDS, entity)
    ) {
      continue;
    }
    const data = (snapshot.data || snapshot) as Record<string, unknown>;
    if (entity === "mail" && (data.trashed_at || (snapshot.kind === "folder" && data.remote_missing))) {
      continue;
    }
    const fields = extractTerms(entity, data);
    const body = entity === "mail" ? bodies.get(snapshot.id) : null;
    const bodyHash =
      (data.body as { hash?: string } | null | undefined)?.hash ??
      snapshot.body?.hash;
    if (
      body &&
      (body.version === snapshot.version ||
        (Boolean(body.bodyHash) && body.bodyHash === bodyHash))
    ) {
      fields.push(body.content?.text);
    }
    if (
      needle &&
      !fields.some(
        (value) =>
          typeof value === "string" && value.toLowerCase().includes(needle),
      )
    ) {
      continue;
    }
    const href = referenceHref(entity, snapshot.id);
    if (!href) continue;
    if (items.length === limit) {
      return { items, has_more: true, offline: true };
    }
    const firstText = fields.find(
      (value): value is string => typeof value === "string" && value.length > 0,
    );
    items.push({
      kind: entity,
      id: snapshot.id,
      title: firstText || REFERENCE_KINDS[entity],
      detail: `本机副本 · 版本 ${snapshot.version}`,
      href,
    });
  }
  return { items, has_more: false, offline: true };
}

export async function searchReferences(
  io: WorkspaceIO,
  options: { kind?: SearchKind | ""; q?: string; limit?: number } = {},
): Promise<SearchResponse> {
  const own = io.session;
  if (!own || own.offline) {
    throw new Error("关联查找和全局搜索需要联网。");
  }
  const kind = options.kind || "";
  const q = (options.q ?? "").trim();
  const limit = options.limit ?? 20;
  if (kind && !Object.hasOwn(REFERENCE_KINDS, kind)) {
    throw new Error("请选择支持的对象类型。");
  }
  if (!kind && !q) {
    throw new Error("请输入关键词，或先选择一种对象类型。");
  }
  if (new TextEncoder().encode(q).length > 256) {
    throw new Error("搜索关键词最多 256 字节，请缩短关键词。");
  }
  const query = new URLSearchParams({ q, limit: String(limit) });
  if (kind) query.set("kind", kind);
  const result = await io.api<SearchResponse>("/search?" + query);
  if (own !== io.session) throw new Error("会话已改变。");
  if (
    !Array.isArray(result.items) ||
    result.items.length > limit ||
    !result.items.every(isValidSearchItem) ||
    typeof result.has_more !== "boolean"
  ) {
    throw new Error("搜索结果格式无效。");
  }
  return result;
}

export async function searchGlobal(
  io: WorkspaceIO | null,
  access: AccessClient | null,
  sharedApi: SharedAuthClient["sharedApi"] | null,
  options: { kind?: SearchKind | ""; q: string; limit?: number },
): Promise<SearchResponse> {
  const own = io?.session ?? null;
  if (!own && !sharedApi) throw new Error("请登录后搜索。");
  const q = options.q.trim();
  const kind = options.kind || "";
  const limit = options.limit ?? 20;
  if (kind && !Object.hasOwn(REFERENCE_KINDS, kind)) {
    throw new Error("请选择支持的对象类型。");
  }
  if (!kind && !q) throw new Error("请输入关键词或选择一种对象。");
  if (new TextEncoder().encode(q).length > 256) {
    throw new Error("搜索关键词最多 256 字节。");
  }

  const normalized = { kind: kind as SearchKind | "", q, limit };
  if (own?.offline && io && access) {
    return searchCached(io, access, own, normalized);
  }
  try {
    const query = new URLSearchParams({ q, limit: String(limit) });
    if (kind) query.set("kind", kind);
    const result =
      own && io
        ? await io.api<SearchResponse>("/search?" + query)
        : await sharedApi!<SearchResponse>("/search?" + query);
    if (own && io && own !== io.session) throw new Error("会话已改变。");
    if (
      !Array.isArray(result.items) ||
      result.items.length > limit ||
      !result.items.every(isValidSearchItem) ||
      typeof result.has_more !== "boolean"
    ) {
      throw new Error("搜索结果格式无效。");
    }
    return result;
  } catch (error) {
    if (!isNetworkFailure(error) || !own || !io || !access) throw error;
    return searchCached(io, access, own, normalized);
  }
}
