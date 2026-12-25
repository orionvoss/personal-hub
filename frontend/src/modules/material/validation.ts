import { validVersionReceipt } from "@/core/api";
import { REFERENCE_KINDS } from "@/core/references";
import type { ModuleSyncSchema } from "@/core/sync";
import {
  HubError,
  type ErrorFactory,
  type PendingWriteItem,
  type SnapshotRecord,
  type SyncSession,
} from "@/core/types";
import type {
  MaterialEntryData,
  MaterialFileRef,
  MaterialFilter,
  MaterialKind,
  MaterialLink,
  MaterialSnapshot,
} from "./types";

const encoder = new TextEncoder();

export const MAX_TITLE_BYTES = 256;
export const MAX_COLLECTION_BYTES = 128;
export const MAX_TAG_BYTES = 64;
export const MAX_TAGS = 32;
export const MAX_LINKS = 32;
export const MAX_URL_BYTES = 4096;
export const MAX_CONTENT_BYTES = 64 * 1024;
export const MAX_FILE_BYTES = 32 * 1024 * 1024;
export const MAX_FILENAME_BYTES = 255;
export const MAX_CONTENT_TYPE_BYTES = 255;

export const MATERIAL_KINDS: Record<MaterialKind, string> = {
  note: "笔记",
  file: "文件",
  bookmark: "书签",
};

export const MATERIAL_KIND_OPTIONS: { value: "" | MaterialKind; label: string }[] = [
  { value: "", label: "全部类型" },
  { value: "note", label: "笔记" },
  { value: "file", label: "文件" },
  { value: "bookmark", label: "书签" },
];

export const EMPTY_MATERIAL_FILTER: MaterialFilter = {
  kind: "",
  collection: null,
  tag: "",
  q: "",
};

const ID_RE = /^[\w-]{1,64}$/;
const HASH_RE = /^[a-f0-9]{64}$/;
// eslint-disable-next-line no-control-regex
const CTRL_RE = /[\u0000-\u001f\u007f-\u009f]/;

export function utf8Bytes(value: string): number {
  return encoder.encode(value).length;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function hasExactKeys(value: unknown, keys: string[]): value is Record<string, unknown> {
  if (!isObject(value)) return false;
  const actual = Object.keys(value).sort();
  const expected = [...keys].sort();
  return (
    actual.length === expected.length &&
    actual.every((key, idx) => key === expected[idx])
  );
}

function isText(value: unknown, maxBytes: number): value is string {
  return (
    typeof value === "string" &&
    utf8Bytes(value) <= maxBytes &&
    !value.includes("\0")
  );
}

function isLine(value: unknown, maxBytes: number): value is string {
  return isText(value, maxBytes) && !CTRL_RE.test(value);
}

export function validMaterialId(value: unknown): value is string {
  return typeof value === "string" && ID_RE.test(value);
}

export function validHash(value: unknown): value is string {
  return typeof value === "string" && HASH_RE.test(value);
}

export function validBookmarkUrl(value: unknown): value is string {
  if (!isLine(value, MAX_URL_BYTES)) return false;
  try {
    const url = new URL(value);
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      Boolean(url.hostname) &&
      !url.username &&
      !url.password
    );
  } catch {
    return false;
  }
}

export function validMaterialFile(value: unknown): value is MaterialFileRef {
  return (
    hasExactKeys(value, ["hash", "bytes", "filename", "content_type"]) &&
    validHash(value.hash) &&
    typeof value.bytes === "number" &&
    Number.isSafeInteger(value.bytes) &&
    value.bytes >= 0 &&
    value.bytes <= MAX_FILE_BYTES &&
    isLine(value.filename, MAX_FILENAME_BYTES) &&
    Boolean(value.filename.trim()) &&
    !/[\\/]/.test(value.filename) &&
    value.filename !== "." &&
    value.filename !== ".." &&
    isLine(value.content_type, MAX_CONTENT_TYPE_BYTES) &&
    Boolean(value.content_type)
  );
}

export function validTags(value: unknown): value is string[] {
  return (
    Array.isArray(value) &&
    value.length <= MAX_TAGS &&
    value.every((tag) => isLine(tag, MAX_TAG_BYTES) && Boolean(tag.trim())) &&
    new Set(value).size === value.length
  );
}

export function validLinks(value: unknown): value is MaterialLink[] {
  return (
    Array.isArray(value) &&
    value.length <= MAX_LINKS &&
    value.every(
      (link) =>
        hasExactKeys(link, ["kind", "id"]) &&
        typeof link.kind === "string" &&
        Object.hasOwn(REFERENCE_KINDS, link.kind) &&
        validMaterialId(link.id),
    ) &&
    new Set(value.map((link) => `${link.kind}:${link.id}`)).size === value.length
  );
}

export function validMaterialData(
  kind: MaterialKind,
  value: unknown,
): value is MaterialEntryData {
  return (
    Object.hasOwn(MATERIAL_KINDS, kind) &&
    hasExactKeys(value, [
      "title",
      "collection",
      "tags",
      "links",
      "content",
      "url",
      "file",
    ]) &&
    isLine(value.title, MAX_TITLE_BYTES) &&
    Boolean(value.title.trim()) &&
    isLine(value.collection, MAX_COLLECTION_BYTES) &&
    validTags(value.tags) &&
    validLinks(value.links) &&
    isText(value.content, MAX_CONTENT_BYTES) &&
    (kind === "bookmark" ? validBookmarkUrl(value.url) : value.url === null) &&
    (kind === "file" ? validMaterialFile(value.file) : value.file === null)
  );
}

export function diagnoseMaterialData(
  kind: MaterialKind,
  data: MaterialEntryData,
): string | null {
  if (!data.title.trim()) return "请填写标题。";
  if (!isLine(data.title, MAX_TITLE_BYTES)) {
    return "标题最多 256 字节，且不能包含控制字符。";
  }
  if (!isLine(data.collection, MAX_COLLECTION_BYTES)) {
    return "分类最多 128 字节，且不能包含控制字符。";
  }
  if (data.tags.length > MAX_TAGS) return "标签最多 32 个。";
  if (new Set(data.tags).size !== data.tags.length) return "标签不能重复。";
  for (const tag of data.tags) {
    if (!tag.trim() || !isLine(tag, MAX_TAG_BYTES)) {
      return `标签「${tag}」须非空、最多 64 字节且不含控制字符。`;
    }
  }
  if (data.links.length > MAX_LINKS) return "关联最多 32 个。";
  if (new Set(data.links.map((l) => `${l.kind}:${l.id}`)).size !== data.links.length) {
    return "关联对象不能重复。";
  }
  for (const link of data.links) {
    if (!Object.hasOwn(REFERENCE_KINDS, link.kind) || !validMaterialId(link.id)) {
      return `关联格式无效：${link.kind}:${link.id}`;
    }
  }
  if (data.content.includes("\0")) return "正文或备注不能包含空字符。";
  if (utf8Bytes(data.content) > MAX_CONTENT_BYTES) {
    return "正文或备注最多 64 KiB。";
  }
  if (kind === "bookmark") {
    if (!data.url || !validBookmarkUrl(data.url)) {
      return "书签网址须为合法 HTTP/HTTPS 完整地址，不含用户名密码，且最多 4096 字节。";
    }
  }
  if (kind === "file") {
    if (!data.file) return "请先上传文件。";
    if (!validHash(data.file.hash)) return "文件校验哈希无效，请重新上传。";
    if (
      !Number.isSafeInteger(data.file.bytes) ||
      data.file.bytes < 0 ||
      data.file.bytes > MAX_FILE_BYTES
    ) {
      return "单文件大小须在 0 到 32 MiB 之间。";
    }
    if (
      !data.file.filename.trim() ||
      !isLine(data.file.filename, MAX_FILENAME_BYTES) ||
      /[\\/]/.test(data.file.filename) ||
      data.file.filename === "." ||
      data.file.filename === ".."
    ) {
      return "下载文件名须非空、最多 255 字节，且不含路径分隔符或控制字符。";
    }
    if (
      !data.file.content_type ||
      !isLine(data.file.content_type, MAX_CONTENT_TYPE_BYTES)
    ) {
      return "文件类型说明须非空、最多 255 字节且不含控制字符。";
    }
  }
  return null;
}

export function validateMaterial(
  value: unknown,
  safe?: (n: number) => number,
  fail?: ErrorFactory,
): MaterialSnapshot {
  const invalid = (): never => {
    throw fail ? fail("invalid_snapshot") : new Error("资料快照格式无效。");
  };
  if (
    !hasExactKeys(value, ["id", "kind", "version", "deleted", "data"]) ||
    !validMaterialId(value.id) ||
    typeof value.kind !== "string" ||
    !Object.hasOwn(MATERIAL_KINDS, value.kind) ||
    typeof value.version !== "number" ||
    !Number.isSafeInteger(value.version) ||
    value.version < 1 ||
    typeof value.deleted !== "boolean" ||
    (value.deleted
      ? value.data !== null
      : !validMaterialData(value.kind as MaterialKind, value.data))
  ) {
    invalid();
  }
  safe?.((value as { version: number }).version);
  return value as unknown as MaterialSnapshot;
}

export function validateMaterialLinks(state: Map<string, SnapshotRecord>): void {
  for (const [key, item] of state) {
    if (key.startsWith("material:") && !item.deleted) {
      const data = item.data as { links?: unknown } | null | undefined;
      if (!validLinks(data?.links)) {
        throw new Error("资料关联格式无效。");
      }
    }
  }
}

export const materialSync: ModuleSyncSchema = {
  entities: {
    material: (item, safe, fail) => {
      validateMaterial(item, safe, fail);
    },
  },
  linkValidators: [validateMaterialLinks],
};

export function validMaterialReceipt(
  item: PendingWriteItem,
  data: Record<string, unknown>,
): boolean {
  const expectedId = item.body.material_id;
  const baseVersion = item.body.base_version;
  if (typeof expectedId !== "string" || typeof baseVersion !== "number") {
    return false;
  }
  return validVersionReceipt(data, "material", expectedId, baseVersion);
}

export function materialFailure(
  code: string,
  status = 0,
  data?: Record<string, unknown>,
): HubError {
  const words: Record<string, string> = {
    invalid_response: "服务器响应异常，请稍后重试。",
    invalid_snapshot: "资料快照格式无效，请刷新重试。",
    invalid_write_receipt: "服务器返回的保存回执无效，已保留原请求供重试。",
    network: "连接失败。结果未知的请求已保留，请原样重试。",
    unauthorized: "请重新登录。",
    sync_generation_mismatch: "服务器已切换数据库世代，请重新登录后同步。",
    sync_protocol_upgrade_required: "同步协议已更新，请刷新页面。",
    version_conflict: "服务器上的内容已变更，请核对最新版本后再保存。",
    material_deleted: "该资料已删除，无法继续修改或重建。",
    material_not_found: "未找到对应资料，可能尚未同步或已删除。",
    material_blob_unavailable: "文件内容尚未上传或不可用，请重新上传后再保存。",
    material_file_unavailable: "文件服务暂不可用，请稍后重试。",
    material_blob_not_found: "文件内容不可用，请重新上传或恢复包含文件的备份。",
    material_file_too_large: "单文件最多 32 MiB，请重新选择。",
    material_kind_mismatch: "编辑不能更改资料类型。",
    offline_unavailable: "当前离线，此操作（上传/下载/写入）需要联网。",
    offline_pending_requires_connection: "存在待确认请求，请联网后原样重试。",
    offline_cache_miss: "当前离线，尚无该查询的本机缓存。",
    invalid_binary_path: "文件地址无效。",
    cancelled: "操作已取消。",
  };
  return new HubError(words[code] || `操作未完成：${code}`, code, status, data);
}

export function activeMaterialsFromState(
  session: SyncSession | null,
): MaterialSnapshot[] {
  if (!session) return [];
  const items: MaterialSnapshot[] = [];
  for (const [key, item] of session.state) {
    if (key.startsWith("material:") && !item.deleted) {
      items.push(item as unknown as MaterialSnapshot);
    }
  }
  return items;
}

export function currentMaterialFromState(
  session: SyncSession | null,
  id: string,
): MaterialSnapshot | null {
  if (!session) return null;
  const item = session.state.get(`material:${id}`);
  return item ? (item as unknown as MaterialSnapshot) : null;
}

function asciiLower(value: string): string {
  return value.replace(/[A-Z]/g, (ch) => ch.toLowerCase());
}

function byBinaryId(a: MaterialSnapshot, b: MaterialSnapshot): number {
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

export function filterOfflineMaterials(
  entries: MaterialSnapshot[],
  filter: MaterialFilter,
  after: string | null,
): MaterialSnapshot[] {
  const needle = asciiLower(filter.q.trim());
  return entries
    .filter((entry) => {
      const data = entry.data;
      if (entry.deleted || !data) return false;
      if (filter.kind && entry.kind !== filter.kind) return false;
      if (filter.collection !== null && data.collection !== filter.collection) {
        return false;
      }
      if (filter.tag && !data.tags.includes(filter.tag)) return false;
      if (after && !(entry.id > after)) return false;
      if (!needle) return true;
      const haystack = asciiLower(
        [
          data.title,
          data.collection,
          data.content,
          data.url ?? "",
          data.file?.filename ?? "",
        ].join(" "),
      );
      return (
        haystack.includes(needle) ||
        data.tags.some((tag) => asciiLower(tag).includes(needle))
      );
    })
    .sort(byBinaryId);
}

export function parseTagsInput(value: string): string[] {
  return [
    ...new Set(
      value
        .split(/[,，\n]/)
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ];
}

export function parseLinksText(value: string): { kind: string; id: string }[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const idx = line.indexOf(":");
      if (idx === -1) return { kind: "", id: line };
      return { kind: line.slice(0, idx).trim(), id: line.slice(idx + 1).trim() };
    });
}

export function formatLinksText(links: MaterialLink[]): string {
  return links.map((link) => `${link.kind}:${link.id}`).join("\n");
}

export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} 字节`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

export function sanitizeDownloadFilename(filename: string): string {
  // eslint-disable-next-line no-control-regex
  return filename.replace(/[\\/\u0000-\u001f]/g, "_");
}
