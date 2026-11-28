import { validVersionReceipt } from "/assets/shared/requests.js";

const bytes = (s) => new TextEncoder().encode(s).length;
export const validId = (s) => typeof s === "string" && /^[\w-]{1,64}$/.test(s);
const hash = (s) => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const obj = (s) => s && typeof s === "object" && !Array.isArray(s);
const exact = (s, keys) =>
  obj(s) && Object.keys(s).sort().join("|") === keys.split(" ").sort().join("|");
const text = (s, n) => typeof s === "string" && bytes(s) <= n && !s.includes("\0");
const line = (s, n) => text(s, n) && !/[\u0000-\u001f\u007f-\u009f]/.test(s);
const remote = (s) => !!s && line(s, 4096);
const optional = (s, fn) => s === null || fn(s);
const instant = (s) => optional(s, (v) => typeof v === "string" && Number.isFinite(Date.parse(v)));
const err = (s) => optional(s, (v) => typeof v === "string" && /^[a-z_]{1,80}$/.test(v));
const size = (n, max = Number.MAX_SAFE_INTEGER) => Number.isSafeInteger(n) && n >= 0 && n <= max;
const list = (s, max, fn) => Array.isArray(s) && s.length <= max && s.every(fn);
const unique = (s) => new Set(s).size === s.length;
const address = (s) =>
  exact(s, "name address") &&
  line(s.name, 512) &&
  !!s.address &&
  line(s.address, 320) &&
  s.address.includes("@");
const addresses = (s) => list(s, 100, address);
export function validTags(s) {
  return list(s, 32, (v) => !!v && line(v, 64)) && unique(s);
}
export function validLinks(s) {
  return (
    list(
      s,
      32,
      (v) =>
        exact(v, "kind id") &&
        ["todo", "project", "event", "finance", "material", "mail"].includes(v.kind) &&
        validId(v.id),
    ) && unique(s.map((v) => v.kind + ":" + v.id))
  );
}
export function validLocal(s) {
  return (
    exact(s, "read tags archived links") &&
    typeof s.read === "boolean" &&
    validTags(s.tags) &&
    typeof s.archived === "boolean" &&
    validLinks(s.links)
  );
}
const url = (s) => {
  try {
    const u = new URL(s);
    return ["https:", "http:"].includes(u.protocol) && !!u.hostname && !u.username && !u.password;
  } catch (_) {
    return false;
  }
};
const blob = (s) => exact(s, "hash bytes") && hash(s.hash) && size(s.bytes, 33554432);
const attachment = (s) =>
  exact(s, "remote_id name content_type byte_length blob reference_url availability") &&
  remote(s.remote_id) &&
  line(s.name, 1024) &&
  line(s.content_type, 255) &&
  size(s.byte_length) &&
  optional(s.blob, hash) &&
  optional(s.reference_url, url) &&
  ["stored", "reference", "missing", "too_large"].includes(s.availability) &&
  (s.availability === "stored") === !!s.blob;
function validAccount(s) {
  return (
    exact(s, "provider config_id label enabled remote_id address status error last_sync_at") &&
    ["graph", "gmail", "hosted"].includes(s.provider) &&
    line(s.config_id, 2048) &&
    s.config_id === s.provider &&
    !!s.label &&
    line(s.label, 256) &&
    typeof s.enabled === "boolean" &&
    optional(s.remote_id, remote) &&
    optional(s.address, (v) => line(v, 320)) &&
    ["authorization_required", "ready", "expired", "error", "disconnected"].includes(s.status) &&
    err(s.error) &&
    instant(s.last_sync_at)
  );
}
function validFolder(s) {
  return (
    exact(s, "account_id remote_id parent_remote_id display_name remote_missing") &&
    validId(s.account_id) &&
    remote(s.remote_id) &&
    optional(s.parent_remote_id, remote) &&
    line(s.display_name, 1024) &&
    typeof s.remote_missing === "boolean"
  );
}
function validMessage(s) {
  return (
    exact(
      s,
      "account_id remote_id folder_ids remote_revision subject from to cc reply_to received_at sent_at is_read is_draft remote_missing body raw mime attachments content_complete content_error local" + (Object.hasOwn(s, "thread_id") ? " thread_id" : "") + (Object.hasOwn(s, "bcc") ? " bcc" : ""),
    ) &&
    validId(s.account_id) &&
    remote(s.remote_id) &&
    (!Object.hasOwn(s, "thread_id") || remote(s.thread_id)) &&
    list(s.folder_ids, 200, validId) &&
    unique(s.folder_ids) &&
    optional(s.remote_revision, (v) => line(v, 4096)) &&
    text(s.subject, 4096) &&
    optional(s.from, address) &&
    addresses(s.to) &&
    addresses(s.cc) &&
    addresses(s.reply_to) &&
    (!Object.hasOwn(s, "bcc") || addresses(s.bcc)) &&
    instant(s.received_at) &&
    instant(s.sent_at) &&
    [s.is_read, s.is_draft, s.remote_missing, s.content_complete].every(
      (v) => typeof v === "boolean",
    ) &&
    [s.body, s.raw, s.mime].every((v) => optional(v, blob)) &&
    list(s.attachments, 100, attachment) &&
    err(s.content_error) &&
    validLocal(s.local) &&
    (!s.content_complete || (!!s.body && !!s.raw && s.attachments.every((v) => v.availability === "stored")))
  );
}
export function validateMail(snapshot, safe, fail) {
  const invalid = () => {
    throw fail ? fail("invalid_baseline") : new Error("邮件快照格式无效。");
  };
  if (
    !exact(snapshot, "id kind version deleted data") ||
    !validId(snapshot.id) ||
    !size(snapshot.version) ||
    snapshot.version < 1 ||
    typeof snapshot.deleted !== "boolean"
  )
    invalid();
  const validator = {
    account: validAccount,
    folder: validFolder,
    message: validMessage,
  }[snapshot.kind];
  if (!validator || (snapshot.deleted ? snapshot.data !== null : !validator(snapshot.data)))
    invalid();
  if (safe) safe(snapshot.version);
  return snapshot;
}
export function validateMailLinks(state) {
  for (const [key, s] of state) {
    if (!key.startsWith("mail:") || s.deleted || s.kind === "account") continue;
    const account = state.get("mail:" + s.data.account_id);
    if (account?.kind !== "account" || account.deleted) throw new Error("邮件来源账户缺失。");
    if (s.kind === "message")
      for (const id of s.data.folder_ids) {
        const f = state.get("mail:" + id);
        if (f?.kind !== "folder" || f.data?.account_id !== s.data.account_id)
          throw new Error("邮件文件夹来源不一致。");
      }
  }
}
export function objects(io, kind) {
  return [...(io.session?.state || [])]
    .filter(([key, s]) => key.startsWith("mail:") && !s.deleted && (!kind || s.kind === kind))
    .map(([, s]) => s);
}
export function current(io, id) {
  return io.session?.state.get("mail:" + id) || null;
}

export const mailSync = {
  entities: { mail: validateMail },
  linkValidators: [validateMailLinks],
};

export function validMailReceipt(item, data) {
  const sync = /^\/mail\/accounts\/([\w-]+)\/sync$/.exec(item.path);
  if (sync) {
    const saved = data.sync;
    return exact(saved, "account_id request_id started_at") &&
      saved.account_id === sync[1] && saved.request_id === item.body.request_id &&
      size(saved.started_at) && saved.started_at > 0;
  }
  // A matching envelope alone cannot acknowledge a durable write. Validate the
  // same complete snapshot contract used by baseline and incremental sync.
  try {
    validateMail(data.mail);
  } catch (_) {
    return false;
  }
  const body = item.body;
  return validVersionReceipt(data, "mail", body.mail_object_id ?? body.id ?? item.path.split("/")[3], body.base_version);
}

export const mailReferences = [
  {
    kind: "mail",
    label: "邮件",
    href: (id) => "/mail?" + new URLSearchParams({ open: "object", id }),
    cachedTitle(snapshot) {
      const data = snapshot.data || snapshot;
      return data.subject || data.name || { folder: "邮件文件夹", account: "邮箱" }[snapshot.kind];
    },
  },
];

export const mailConflictRedirect = {
  href: "/mail#conflicts",
  linkText: "前往邮件核对本地整理",
  description: "查看并核对本地整理的两方版本。",
};
