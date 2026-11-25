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
    exact(s, "tags archived links") &&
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
  exact(s, "remote_id name content_type byte_length blob reference_url complete") &&
  remote(s.remote_id) &&
  line(s.name, 1024) &&
  line(s.content_type, 255) &&
  size(s.byte_length) &&
  optional(s.blob, hash) &&
  optional(s.reference_url, url) &&
  typeof s.complete === "boolean" &&
  (!s.complete || !!s.blob || !!s.reference_url);
const draftAttachment = (s) =>
  exact(s, "hash name content_type bytes") &&
  hash(s.hash) &&
  !!s.name &&
  line(s.name, 255) &&
  line(s.content_type, 255) &&
  size(s.bytes, 2097152);
export function validDraft(s) {
  return (
    exact(
      s,
      "account_id mode source_message_id to cc bcc subject body_text attachments tags links",
    ) &&
    validId(s.account_id) &&
    ["new", "reply", "reply_all", "forward"].includes(s.mode) &&
    (s.mode === "new") === (s.source_message_id === null) &&
    optional(s.source_message_id, validId) &&
    addresses(s.to) &&
    addresses(s.cc) &&
    addresses(s.bcc) &&
    s.to.length + s.cc.length + s.bcc.length <= 100 &&
    line(s.subject, 1024) &&
    text(s.body_text, 65536) &&
    list(s.attachments, 10, draftAttachment) &&
    validTags(s.tags) &&
    validLinks(s.links)
  );
}
function validAccount(s) {
  return (
    exact(s, "provider config_id label enabled remote_id address status error last_sync_at") &&
    ["graph", "gmail", "hosted", "cloud_mail"].includes(s.provider) &&
    line(s.config_id, 2048) &&
    (s.provider === "cloud_mail" ? url(s.config_id) : s.config_id === s.provider) &&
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
    (!s.content_complete || (!!s.body && !!s.raw && s.attachments.every((v) => v.complete)))
  );
}
function validAction(s) {
  if (!obj(s)) return false;
  switch (s.type) {
    case "sync":
      return exact(s, "type");
    case "save_draft":
      return (
        exact(s, "type draft_id draft_version") &&
        validId(s.draft_id) &&
        size(s.draft_version) &&
        s.draft_version > 0
      );
    case "send":
      return (
        exact(s, "type draft_id draft_version retry_of duplicate_warning_ack") &&
        validId(s.draft_id) &&
        size(s.draft_version) &&
        s.draft_version > 0 &&
        optional(s.retry_of, validId) &&
        typeof s.duplicate_warning_ack === "boolean" &&
        (s.retry_of !== null || !s.duplicate_warning_ack)
      );
    case "set_read":
      return (
        exact(s, "type message_id source_version is_read") &&
        validId(s.message_id) &&
        size(s.source_version) &&
        s.source_version > 0 &&
        typeof s.is_read === "boolean"
      );
    case "move":
      return (
        exact(s, "type message_id source_version folder_id") &&
        validId(s.message_id) &&
        size(s.source_version) &&
        s.source_version > 0 &&
        validId(s.folder_id)
      );
    case "delete":
      return (
        exact(s, "type message_id source_version") &&
        validId(s.message_id) &&
        size(s.source_version) &&
        s.source_version > 0
      );
    default:
      return false;
  }
}
function validOperation(s) {
  return (
    exact(
      s,
      "account_id action state phase actor_id frozen_draft base_message remote_draft_id remote_ids error",
    ) &&
    validId(s.account_id) &&
    validId(s.actor_id) &&
    validAction(s.action) &&
    [
      "queued",
      "in_flight",
      "accepted",
      "confirmed",
      "failed",
      "unknown",
      "conflict",
      "cancelled",
    ].includes(s.state) &&
    [
      "initial",
      "preparing",
      "remote_draft",
      "attachments",
      "dispatch",
      "accepted",
      "done",
      "smtp_queued", "smtp_deferred", "smtp_partial_failure", "smtp_delivered", "smtp_failed", "smtp_unobserved",
    ].includes(s.phase) &&
    optional(s.frozen_draft, (v) => validDraft(v) && v.account_id === s.account_id) &&
    optional(s.base_message, (v) => validMessage(v) && v.account_id === s.account_id) &&
    ["send", "save_draft"].includes(s.action.type) === (s.frozen_draft !== null) &&
    optional(s.remote_draft_id, remote) &&
    list(s.remote_ids, 100, remote) &&
    err(s.error)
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
    draft: validDraft,
    operation: validOperation,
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
    if (s.kind === "draft" && s.data.source_message_id) {
      const source = state.get("mail:" + s.data.source_message_id);
      if (source?.kind !== "message" || source.data?.account_id !== s.data.account_id)
        throw new Error("邮件草稿原始来源不一致。");
    }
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
      return data.subject || data.name || { operation: "邮件操作", folder: "邮件文件夹", account: "邮箱" }[snapshot.kind];
    },
  },
];

export const mailConflictRedirect = {
  href: "/mail#conflicts",
  linkText: "前往邮件核对草稿与本地整理",
  description: "邮件来源状态和本地编辑分别处理；外部发送结果请在邮件任务中核对。",
};
