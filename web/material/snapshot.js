import { validVersionReceipt } from "/assets/shared/requests.js";

const bytes = (s) => new TextEncoder().encode(s).length;
const object = (s) => s !== null && typeof s === "object" && !Array.isArray(s);
const exact = (s, keys) =>
  object(s) && Object.keys(s).sort().join("|") === keys.split(" ").sort().join("|");
const text = (s, max) => typeof s === "string" && bytes(s) <= max && !s.includes("\0");
const line = (s, max) => text(s, max) && !/[\u0000-\u001f\u007f-\u009f]/.test(s);
export const validId = (s) => typeof s === "string" && /^[\w-]{1,64}$/.test(s);
export const kinds = { note: "笔记", file: "文件", bookmark: "书签" };
export function validUrl(s) {
  try {
    const u = new URL(s);
    return (
      line(s, 4096) &&
      ["http:", "https:"].includes(u.protocol) &&
      !!u.hostname &&
      !u.username &&
      !u.password
    );
  } catch (_) {
    return false;
  }
}
export const validFile = (s) =>
  exact(s, "hash bytes filename content_type") &&
  typeof s.hash === "string" &&
  /^[a-f0-9]{64}$/.test(s.hash) &&
  Number.isSafeInteger(s.bytes) &&
  s.bytes >= 0 &&
  s.bytes <= 33554432 &&
  line(s.filename, 255) &&
  !!s.filename.trim() &&
  !/[\\/]/.test(s.filename) &&
  ![".", ".."].includes(s.filename) &&
  line(s.content_type, 255) &&
  !!s.content_type;
export const validTags = (s) =>
  Array.isArray(s) &&
  s.length <= 32 &&
  s.every((v) => line(v, 64) && !!v.trim()) &&
  new Set(s).size === s.length;
export const validLinks = (s) =>
  Array.isArray(s) &&
  s.length <= 32 &&
  s.every(
    (v) =>
      exact(v, "kind id") &&
      ["todo", "project", "event", "finance", "mail", "material"].includes(v.kind) &&
      validId(v.id),
  ) &&
  new Set(s.map((v) => v.kind + ":" + v.id)).size === s.length;
export function validData(kind, s) {
  return (
    Object.hasOwn(kinds, kind) &&
    exact(s, "title collection tags links content url file") &&
    line(s.title, 256) &&
    !!s.title.trim() &&
    line(s.collection, 128) &&
    validTags(s.tags) &&
    validLinks(s.links) &&
    text(s.content, 65536) &&
    (kind === "bookmark" ? validUrl(s.url) : s.url === null) &&
    (kind === "file" ? validFile(s.file) : s.file === null)
  );
}
export function validateMaterial(s, safe, fail) {
  const invalid = () => {
    throw fail ? fail("invalid_baseline") : new Error("资料快照格式无效。");
  };
  if (
    !exact(s, "id kind version deleted data") ||
    !validId(s.id) ||
    !Object.hasOwn(kinds, s.kind) ||
    !Number.isSafeInteger(s.version) ||
    s.version < 1 ||
    typeof s.deleted !== "boolean" ||
    (s.deleted ? s.data !== null : !validData(s.kind, s.data))
  )
    invalid();
  safe?.(s.version);
  return s;
}
// References preserve identity even when their target is absent, deleted, or not yet synchronized.
export function validateMaterialLinks(state) {
  for (const [key, s] of state)
    if (key.startsWith("material:") && !s.deleted && !validLinks(s.data.links))
      throw new Error("资料关联格式无效。");
}
export function objects(io) {
  return [...(io.session?.state || [])]
    .filter(([key, s]) => key.startsWith("material:") && !s.deleted)
    .map(([, s]) => s);
}
export const current = (io, id) => io.session?.state.get("material:" + id) || null;
export const parseTags = (value) => [
  ...new Set(
    value
      .split(/[,，\n]/)
      .map((v) => v.trim())
      .filter(Boolean),
  ),
];
export function parseLinks(value) {
  return value
    .split(/\r?\n/)
    .map((v) => v.trim())
    .filter(Boolean)
    .map((v) => {
      const i = v.indexOf(":");
      return { kind: v.slice(0, i), id: v.slice(i + 1) };
    });
}
export const fileSize = (bytes) =>
  bytes < 1024
    ? bytes + " 字节"
    : bytes < 1048576
      ? (bytes / 1024).toFixed(1) + " KiB"
      : (bytes / 1048576).toFixed(1) + " MiB";

export const materialSync = {
  entities: { material: validateMaterial },
  linkValidators: [validateMaterialLinks],
};

export function validMaterialReceipt(item, data) {
  return validVersionReceipt(data, "material", item.body.material_id, item.body.base_version);
}

export const materialReferences = [
  {
    kind: "material",
    label: "资料",
    href: (id) => "/materials?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle: (snapshot) => (snapshot.data || snapshot).title,
  },
];

export const materialConflictRedirect = {
  href: "/materials#conflicts",
  linkText: "前往资料比较完整候选",
  description: "资料的正文、分类、标签和文件引用在专用页面逐字段核对。",
};
