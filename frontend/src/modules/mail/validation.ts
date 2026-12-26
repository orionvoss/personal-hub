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
  FolderTreeNode,
  MailAccountData,
  MailAccountSnapshot,
  MailAccountStatus,
  MailAttachment,
  MailBlobRef,
  MailFilter,
  MailFolderData,
  MailFolderSnapshot,
  MailLink,
  MailLocal,
  MailMessageData,
  MailMessageSnapshot,
  MailProvider,
  MailSnapshot,
} from "./types";

const encoder = new TextEncoder();

export const MAX_MAIL_TAGS = 32;
export const MAX_MAIL_TAG_BYTES = 64;
export const MAX_MAIL_LINKS = 32;
export const MAX_MAIL_QUERY_BYTES = 256;
export const MAX_MAIL_LABEL_BYTES = 256;
export const MAX_MAIL_BLOB_BYTES = 33_554_432;
export const MAX_MAIL_FOLDER_DEPTH = 12;

export const EMPTY_MAIL_FILTER: MailFilter = {
  account_id: "",
  folder_id: "",
  q: "",
  tag: "",
  archived: "",
  is_read: "",
};

export const MAIL_PROVIDER_NAMES: Record<MailProvider, string> = {
  graph: "Outlook",
  gmail: "Gmail",
  hosted: "自建域名邮箱",
};

export const MAIL_ACCOUNT_STATES: Record<MailAccountStatus, string> = {
  authorization_required: "等待授权",
  ready: "可连接",
  expired: "授权过期",
  error: "连接错误",
  disconnected: "未连接",
};

export const MAIL_ACCOUNT_DETAIL_STATES: Record<MailAccountStatus, string> = {
  ready: "已授权",
  authorization_required: "需要授权",
  expired: "授权已过期",
  error: "连接错误",
  disconnected: "已断开",
};

const ID_RE = /^[\w-]{1,64}$/;
const HASH_RE = /^[a-f0-9]{64}$/;
const ERR_CODE_RE = /^[a-z_]{1,80}$/;
// eslint-disable-next-line no-control-regex
const CTRL_RE = /[\u0000-\u001f\u007f-\u009f]/;

const MAIL_ERROR_MESSAGES: Record<string, string> = {
  invalid_response: "服务器响应异常，请稍后重试。",
  invalid_snapshot: "邮件快照格式无效，请刷新重试。",
  invalid_mail_content: "邮件正文格式无效，请刷新重试。",
  invalid_mail_list: "邮件列表格式无效，请刷新重试。",
  invalid_write_receipt: "服务器返回的保存回执无效，已保留原请求供重试。",
  invalid_sequence: "同步序号异常，请刷新重试。",
  invalid_json: "请求格式无效，请核对输入后重试。",
  invalid_query: "查询参数无效，请检查筛选条件。",
  invalid_mail_id: "邮件对象 ID 格式无效。",
  invalid_mail_blob_hash: "附件或原件校验哈希无效。",
  invalid_mail_cursor: "邮件分页游标无效，请从最新列表重新读取。",
  invalid_mail_mutation: "邮件修改请求无效，请核对表单内容。",
  invalid_mail_query: "筛选条件超出限制或格式无效。",
  invalid_mail_sync_request: "同步请求参数无效。",
  invalid_binary_path: "文件下载地址无效。",
  network: "连接失败，Hub 未确认请求仍保留。同步结果请查看同步记录。",
  unauthorized: "请重新登录。",
  cancelled: "操作已取消。",
  offline_unavailable: "此操作需要联网。",
  offline_pending_requires_connection: "存在待确认请求，请联网后原样重试。",
  offline_cache_miss: "当前离线，尚无该查询的本机缓存。",
  sync_generation_mismatch: "服务器已切换数据库世代，请重新登录后下载。",
  sync_protocol_upgrade_required: "同步协议已更新，请刷新页面。",
  version_conflict: "服务器上的内容已变更，请核对最新版本后再保存。",
  version_exhausted: "对象版本已达上限，无法继续修改。",
  idempotency_key_reused: "请求标识已被其他内容使用，请重新操作。",
  mail_account_not_ready: "邮箱尚未授权或已停用。",
  mail_account_not_found: "未找到对应的来源邮箱。",
  mail_account_unavailable: "来源邮箱当前不可用或已停用。",
  mail_account_busy: "该邮箱正在同步，请等待当前任务结束后再操作。",
  mail_account_changed: "来源邮箱状态已变化，请刷新后重试。",
  mail_account_already_connected: "该邮箱已连接，无需重复创建。",
  mail_account_identity_mismatch: "授权返回的邮箱地址与已绑定邮箱不一致。",
  mail_source_changed: "原邮箱副本已变化，请刷新后重新核对。",
  mail_list_changed: "邮件已变化，现有列表尚待更新。请点击查找或刷新，从最新邮件重新读取。",
  mail_capability_unavailable: "此来源邮箱不支持该操作。",
  mail_content_not_cached: "此版本正文尚未在本机缓存，请联网读取。",
  mail_file_unavailable: "邮件附件或原件下载失败，请稍后重试。",
  mail_blob_not_found: "附件或原件内容在服务器上不可用。",
  mail_blob_limit: "邮件文件超过服务端大小上限。",
  mail_message_limit: "邮件体积或附件数量超过服务端上限。",
  mail_object_not_found: "未找到这项邮件对象，可能尚未同步或已删除。",
  mail_object_deleted: "这项邮件对象已删除，无法继续修改。",
  mail_kind_mismatch: "对象类型不匹配，无法执行此操作。",
  mail_provider_mismatch: "来源邮箱服务商不匹配。",
  mail_provider_unavailable: "邮件服务商暂不可用，请稍后重试。",
  mail_confirmation_required: "同步原邮箱需要明确确认。",
  mail_server_stopping: "服务器正在停止，暂不接受新的同步任务。",
  mail_execution_interrupted: "同步任务因服务中断而停止，可重新同步。",
  mail_preview_unavailable: "此邮件 HTML 无法安全预览，可继续阅读纯文本。",
  mail_preview_busy: "当前 HTML 预览渲染繁忙，请稍后再试。",
  mail_authorization_required: "邮箱授权已失效或尚未完成，请重新授权。",
  mail_authorization_denied: "邮箱授权已被拒绝或取消。",
  mail_authorization_changed: "授权状态在操作期间已变化，请刷新后重试。",
  mail_authorization_code_missing: "授权回调缺少授权码。",
  mail_authorization_code_invalid: "授权回调授权码无效。",
  mail_invalid_authorization_state: "授权会话无效或已过期，请重新发起授权。",
  mail_graph_not_configured: "Outlook 应用尚未在服务端配置。",
  mail_graph_configuration_incomplete: "Outlook 服务端配置不完整。",
  mail_gmail_not_configured: "Gmail 应用尚未在服务端配置。",
  mail_gmail_configuration_incomplete: "Gmail 服务端配置不完整。",
  mail_hosted_not_configured: "自建域名邮箱服务尚未在服务端配置。",
  mail_hosted_configuration_incomplete: "自建域名邮箱服务端配置不完整。",
  mail_hosted_address_not_allowed: "该邮箱地址域名不在服务端允许列表中。",
  mail_hosted_address_in_use: "该邮箱地址已被占用。",
  mail_hosted_password_required: "连接此自建邮箱需要填写邮箱凭据。",
  mail_hosted_provision_mismatch: "创建邮箱请求与已有记录不一致。",
  mail_hosted_provision_failed: "在自建服务器创建邮箱失败，请检查服务日志。",
  mail_hosted_provisioning_unavailable: "服务端未启用自建邮箱开户能力。",
  mail_hosted_control_failed: "自建邮箱管理接口调用失败。",
  mail_hosted_control_limit: "自建邮箱管理接口请求受限。",
  mail_hosted_control_unavailable: "自建邮箱管理接口暂不可用。",
  mail_hosted_imap_unavailable: "无法连接自建邮箱 IMAP 服务。",
  mail_hosted_worker_failed: "自建邮箱同步任务执行失败。",
  mail_key_not_configured: "服务端连接密钥尚未配置。",
  mail_key_unavailable: "服务端连接密钥暂不可读取。",
  mail_invalid_key_file: "服务端连接密钥文件无效。",
  mail_invalid_configuration: "服务端邮件配置无效。",
  mail_invalid_credentials: "邮箱凭据无效或已过期。",
  mail_invalid_credential_binding: "邮箱凭据绑定校验失败。",
  mail_refresh_token_missing: "缺少刷新令牌，请重新授权。",
  mail_required_permission_missing: "邮箱授权缺少只读权限，请重新授权。",
  mail_delta_expired: "同步游标已过期，请重新同步。",
  mail_invalid_cursor: "同步游标无效。",
  mail_invalid_history_id: "Gmail 同步历史记录无效。",
  mail_invalid_delta_response: "Outlook 增量响应格式无效。",
  mail_invalid_folder: "原邮箱文件夹信息无效。",
  mail_invalid_mime: "邮件 MIME 内容格式无效。",
  mail_invalid_mime_encoding: "邮件 MIME 编码无效。",
  mail_invalid_oauth_request: "OAuth 授权请求无效。",
  mail_invalid_remote_date: "来源邮件时间格式无效。",
  mail_invalid_remote_id: "来源对象 ID 格式无效。",
  mail_invalid_remote_identity: "来源邮箱身份信息无效。",
  mail_invalid_remote_response: "来源邮箱响应格式无效。",
  mail_invalid_request: "邮件请求参数无效。",
  mail_invalid_secret: "凭据密文无效。",
  mail_invalid_token_response: "授权令牌响应无效。",
  mail_content_incomplete: "部分邮件正文或附件未能完整获取。",
  mail_remote_attachment_limit: "附件数量或大小超出限制。",
  mail_remote_batch_limit: "同步批次超出限制。",
  mail_remote_content_too_large: "邮件正文过大，未能完整保存。",
  mail_remote_failure: "来源邮箱返回异常。",
  mail_remote_folder_limit: "原邮箱文件夹数量超出限制。",
  mail_remote_forbidden: "来源邮箱拒绝访问。",
  mail_remote_identity_mismatch: "来源邮箱身份与已绑定记录不符。",
  mail_remote_message_limit: "同步邮件数量超出单轮限制。",
  mail_remote_message_too_large: "单封邮件超出限制，未能完整保存。",
  mail_remote_not_found: "原邮箱中已找不到该内容。",
  mail_remote_page_limit: "同步分页次数超出限制。",
  mail_remote_pagination_stalled: "来源邮箱分页未能推进。",
  mail_remote_rate_limited: "来源邮箱接口限流，请稍后再试。",
  mail_remote_redirect_rejected: "来源邮箱返回了不安全的重定向。",
  mail_remote_rejected: "来源邮箱拒绝了此次请求。",
  mail_remote_response_lost: "来源邮箱响应中断。",
  mail_remote_unavailable: "来源邮箱暂不可达。",
  mail_http_unavailable: "服务端 HTTP 客户端不可用。",
  mail_local_operation_failed: "本地邮件数据保存失败。",
  mail_recovery_failed: "邮件同步状态恢复失败。",
  mail_shutdown_failed: "邮件服务停止异常。",
  mail_secret_encoding: "凭据编码异常。",
  mail_secret_encryption: "凭据加解密失败。",
  mail_secret_key_mismatch: "凭据加密密钥与已存密文不匹配。",
  mail_secret_too_large: "凭据内容超出长度限制。",
  mail_unsafe_remote_link: "来源链接未通过安全校验。",
};

export function mailErrorMessage(code: string): string {
  return MAIL_ERROR_MESSAGES[code] || `操作未完成：${code}`;
}

export function mailFailure(
  code: string,
  status = 0,
  data?: Record<string, unknown>,
): HubError {
  return new HubError(mailErrorMessage(code), code, status, data);
}

export function utf8Bytes(value: string): number {
  return encoder.encode(value).length;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function hasExactKeys(
  value: unknown,
  keys: string[],
): value is Record<string, unknown> {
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

function isRemoteId(value: unknown): value is string {
  return Boolean(value) && isLine(value, 4096);
}

function isOptional(
  value: unknown,
  check: (candidate: unknown) => boolean,
): boolean {
  return value === null || check(value);
}

function isInstant(value: unknown): boolean {
  return isOptional(
    value,
    (candidate) =>
      typeof candidate === "string" && Number.isFinite(Date.parse(candidate)),
  );
}

function isErrCode(value: unknown): boolean {
  return isOptional(
    value,
    (candidate) => typeof candidate === "string" && ERR_CODE_RE.test(candidate),
  );
}

function isSafeSize(
  value: unknown,
  max = Number.MAX_SAFE_INTEGER,
): value is number {
  return (
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 0 &&
    value <= max
  );
}

function isBoundedList(
  value: unknown,
  max: number,
  check: (item: unknown) => boolean,
): value is unknown[] {
  return Array.isArray(value) && value.length <= max && value.every(check);
}

function isUniqueStrings(values: string[]): boolean {
  return new Set(values).size === values.length;
}

export function validMailId(value: unknown): value is string {
  return typeof value === "string" && ID_RE.test(value);
}

export function validMailHash(value: unknown): value is string {
  return typeof value === "string" && HASH_RE.test(value);
}

export function validMailUrl(value: unknown): value is string {
  if (typeof value !== "string") return false;
  try {
    const parsed = new URL(value);
    return (
      (parsed.protocol === "https:" || parsed.protocol === "http:") &&
      Boolean(parsed.hostname) &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}

export function validSafeAuthorizationUrl(raw: string): string {
  const parsed = new URL(raw);
  const loopbackHosts = ["localhost", "127.0.0.1", "[::1]"];
  const bothLoopback =
    loopbackHosts.includes(parsed.hostname) &&
    loopbackHosts.includes(window.location.hostname);
  if (
    parsed.protocol !== "https:" &&
    !(parsed.protocol === "http:" && bothLoopback)
  ) {
    throw new Error("授权地址不是安全连接。");
  }
  return parsed.href;
}

function validAddress(value: unknown): boolean {
  return (
    hasExactKeys(value, ["name", "address"]) &&
    isLine(value.name, 512) &&
    typeof value.address === "string" &&
    value.address.length > 0 &&
    isLine(value.address, 320) &&
    value.address.includes("@")
  );
}

function validAddresses(value: unknown): boolean {
  return isBoundedList(value, 100, validAddress);
}

export function validMailTags(value: unknown): value is string[] {
  return (
    isBoundedList(
      value,
      MAX_MAIL_TAGS,
      (item) => typeof item === "string" && item.length > 0 && isLine(item, MAX_MAIL_TAG_BYTES),
    ) && isUniqueStrings(value as string[])
  );
}

export function validMailLinks(value: unknown): value is MailLink[] {
  return (
    isBoundedList(
      value,
      MAX_MAIL_LINKS,
      (item) =>
        hasExactKeys(item, ["kind", "id"]) &&
        typeof item.kind === "string" &&
        Object.hasOwn(REFERENCE_KINDS, item.kind) &&
        validMailId(item.id),
    ) &&
    isUniqueStrings(
      (value as MailLink[]).map((item) => `${item.kind}:${item.id}`),
    )
  );
}

export function validMailLocal(value: unknown): value is MailLocal {
  return (
    hasExactKeys(value, ["read", "tags", "archived", "links"]) &&
    typeof value.read === "boolean" &&
    validMailTags(value.tags) &&
    typeof value.archived === "boolean" &&
    validMailLinks(value.links)
  );
}

function validBlobRef(value: unknown): value is MailBlobRef {
  return (
    hasExactKeys(value, ["hash", "bytes"]) &&
    validMailHash(value.hash) &&
    isSafeSize(value.bytes, MAX_MAIL_BLOB_BYTES)
  );
}

function validAttachment(value: unknown): value is MailAttachment {
  return (
    hasExactKeys(value, [
      "remote_id",
      "name",
      "content_type",
      "byte_length",
      "blob",
      "reference_url",
      "availability",
    ]) &&
    isRemoteId(value.remote_id) &&
    isLine(value.name, 1024) &&
    isLine(value.content_type, 255) &&
    isSafeSize(value.byte_length) &&
    isOptional(value.blob, validMailHash) &&
    isOptional(value.reference_url, validMailUrl) &&
    typeof value.availability === "string" &&
    ["stored", "reference", "missing", "too_large"].includes(value.availability) &&
    (value.availability === "stored") === Boolean(value.blob)
  );
}

function validAccountData(value: unknown): value is MailAccountData {
  return (
    hasExactKeys(value, [
      "provider",
      "config_id",
      "label",
      "enabled",
      "remote_id",
      "address",
      "status",
      "error",
      "last_sync_at",
    ]) &&
    typeof value.provider === "string" &&
    ["graph", "gmail", "hosted"].includes(value.provider) &&
    isLine(value.config_id, 2048) &&
    value.config_id === value.provider &&
    typeof value.label === "string" &&
    value.label.length > 0 &&
    isLine(value.label, MAX_MAIL_LABEL_BYTES) &&
    typeof value.enabled === "boolean" &&
    isOptional(value.remote_id, isRemoteId) &&
    isOptional(value.address, (v) => isLine(v, 320)) &&
    typeof value.status === "string" &&
    [
      "authorization_required",
      "ready",
      "expired",
      "error",
      "disconnected",
    ].includes(value.status) &&
    isErrCode(value.error) &&
    isInstant(value.last_sync_at)
  );
}

function validFolderData(value: unknown): value is MailFolderData {
  return (
    hasExactKeys(value, [
      "account_id",
      "remote_id",
      "parent_remote_id",
      "display_name",
      "remote_missing",
    ]) &&
    validMailId(value.account_id) &&
    isRemoteId(value.remote_id) &&
    isOptional(value.parent_remote_id, isRemoteId) &&
    isLine(value.display_name, 1024) &&
    typeof value.remote_missing === "boolean"
  );
}

function validMessageData(value: unknown): value is MailMessageData {
  if (!isObject(value)) return false;
  const requiredKeys = [
    "account_id",
    "remote_id",
    "folder_ids",
    "remote_revision",
    "subject",
    "from",
    "to",
    "cc",
    "reply_to",
    "received_at",
    "sent_at",
    "is_read",
    "is_draft",
    "remote_missing",
    "body",
    "raw",
    "mime",
    "attachments",
    "content_complete",
    "content_error",
    "local",
  ];
  if (Object.hasOwn(value, "thread_id")) requiredKeys.push("thread_id");
  if (Object.hasOwn(value, "bcc")) requiredKeys.push("bcc");
  if (!hasExactKeys(value, requiredKeys)) return false;
  return (
    validMailId(value.account_id) &&
    isRemoteId(value.remote_id) &&
    (!Object.hasOwn(value, "thread_id") || isRemoteId(value.thread_id)) &&
    isBoundedList(value.folder_ids, 200, validMailId) &&
    isUniqueStrings(value.folder_ids as string[]) &&
    isOptional(value.remote_revision, (v) => isLine(v, 4096)) &&
    isText(value.subject, 4096) &&
    isOptional(value.from, validAddress) &&
    validAddresses(value.to) &&
    validAddresses(value.cc) &&
    validAddresses(value.reply_to) &&
    (!Object.hasOwn(value, "bcc") || validAddresses(value.bcc)) &&
    isInstant(value.received_at) &&
    isInstant(value.sent_at) &&
    typeof value.is_read === "boolean" &&
    typeof value.is_draft === "boolean" &&
    typeof value.remote_missing === "boolean" &&
    typeof value.content_complete === "boolean" &&
    isOptional(value.body, validBlobRef) &&
    isOptional(value.raw, validBlobRef) &&
    isOptional(value.mime, validBlobRef) &&
    isBoundedList(value.attachments, 100, validAttachment) &&
    isErrCode(value.content_error) &&
    validMailLocal(value.local) &&
    (!value.content_complete ||
      (Boolean(value.body) &&
        Boolean(value.raw) &&
        (value.attachments as MailAttachment[]).every(
          (item) => item.availability === "stored",
        )))
  );
}

export function validateMail(
  snapshot: unknown,
  safe?: (n: number) => number,
  fail?: ErrorFactory,
): MailSnapshot {
  const invalid = (): never => {
    throw fail ? fail("invalid_snapshot") : new Error("邮件快照格式无效。");
  };
  if (
    !hasExactKeys(snapshot, ["id", "kind", "version", "deleted", "data"]) ||
    !validMailId(snapshot.id) ||
    !isSafeSize(snapshot.version) ||
    snapshot.version < 1 ||
    typeof snapshot.deleted !== "boolean"
  ) {
    invalid();
  }
  const kind = (snapshot as { kind: unknown }).kind;
  const deleted = (snapshot as { deleted: boolean }).deleted;
  const data = (snapshot as { data: unknown }).data;
  const validator =
    kind === "account"
      ? validAccountData
      : kind === "folder"
        ? validFolderData
        : kind === "message"
          ? validMessageData
          : null;
  if (!validator || (deleted ? data !== null : !validator(data))) {
    invalid();
  }
  safe?.((snapshot as { version: number }).version);
  return snapshot as unknown as MailSnapshot;
}

export function validateMailLinks(state: Map<string, SnapshotRecord>): void {
  for (const [key, item] of state) {
    if (!key.startsWith("mail:") || item.deleted || item.kind === "account") {
      continue;
    }
    const data = item.data as { account_id?: string; folder_ids?: string[] } | null;
    const account = data?.account_id
      ? state.get(`mail:${data.account_id}`)
      : undefined;
    if (account?.kind !== "account" || account.deleted) {
      throw new Error("邮件来源账户缺失。");
    }
    if (item.kind === "message" && Array.isArray(data?.folder_ids)) {
      for (const folderId of data.folder_ids) {
        const folder = state.get(`mail:${folderId}`);
        const folderData = folder?.data as { account_id?: string } | null | undefined;
        if (
          folder?.kind !== "folder" ||
          folderData?.account_id !== data.account_id
        ) {
          throw new Error("邮件文件夹来源不一致。");
        }
      }
    }
  }
}

export const mailSync: ModuleSyncSchema = {
  entities: {
    mail: (item, safe, fail) => {
      validateMail(item, safe, fail);
    },
  },
  linkValidators: [validateMailLinks],
};

export function validMailReceipt(
  item: PendingWriteItem,
  data: Record<string, unknown>,
): boolean {
  const syncMatch = /^\/mail\/accounts\/([\w-]+)\/sync$/.exec(item.path);
  if (syncMatch) {
    const saved = data.sync;
    return (
      hasExactKeys(saved, ["account_id", "request_id", "started_at"]) &&
      saved.account_id === syncMatch[1] &&
      saved.request_id === item.body.request_id &&
      isSafeSize(saved.started_at) &&
      saved.started_at > 0
    );
  }
  try {
    validateMail(data.mail);
  } catch {
    return false;
  }
  const body = item.body;
  const expectedId =
    typeof body.mail_object_id === "string"
      ? body.mail_object_id
      : typeof body.id === "string"
        ? body.id
        : item.path.split("/")[3];
  const baseVersion = body.base_version;
  if (typeof expectedId !== "string" || typeof baseVersion !== "number") {
    return false;
  }
  return validVersionReceipt(data, "mail", expectedId, baseVersion);
}

export function mailObjectsFromState<T extends MailSnapshot["kind"]>(
  session: SyncSession | null,
  kind: T,
): Extract<MailSnapshot, { kind: T }>[] {
  if (!session) return [];
  const items: Extract<MailSnapshot, { kind: T }>[] = [];
  for (const [key, item] of session.state) {
    if (key.startsWith("mail:") && !item.deleted && item.kind === kind) {
      items.push(item as unknown as Extract<MailSnapshot, { kind: T }>);
    }
  }
  return items;
}

export function currentMailObject(
  session: SyncSession | null,
  id: string,
): MailSnapshot | null {
  if (!session) return null;
  const item = session.state.get(`mail:${id}`);
  return item ? (item as unknown as MailSnapshot) : null;
}

export function parseMailTagsInput(value: string): string[] {
  return [
    ...new Set(
      value
        .split(/[,，]/)
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ];
}

export function diagnoseMailLocal(local: MailLocal): string | null {
  if (local.tags.length > MAX_MAIL_TAGS) {
    return `标签最多 ${MAX_MAIL_TAGS} 个。`;
  }
  if (new Set(local.tags).size !== local.tags.length) {
    return "标签不能重复。";
  }
  for (const tag of local.tags) {
    if (!tag.length || !isLine(tag, MAX_MAIL_TAG_BYTES)) {
      return `标签「${tag}」须非空、最多 ${MAX_MAIL_TAG_BYTES} 字节且不含控制字符。`;
    }
  }
  if (local.links.length > MAX_MAIL_LINKS) {
    return `关联最多 ${MAX_MAIL_LINKS} 条。`;
  }
  if (!validMailLinks(local.links)) {
    return "关联格式无效或存在重复项。";
  }
  return null;
}

export function buildFolderTree(
  folders: MailFolderSnapshot[],
  accountFilter: string,
  accountLabel: (id: string) => string,
): FolderTreeNode[] {
  const visible = folders.filter(
    (item) =>
      item.data &&
      !item.data.remote_missing &&
      (!accountFilter || item.data.account_id === accountFilter),
  );
  const byKey = new Map<string, MailFolderSnapshot>();
  const children = new Map<string, MailFolderSnapshot[]>();
  const roots: MailFolderSnapshot[] = [];

  for (const item of visible) {
    const data = item.data!;
    byKey.set(`${data.account_id}:${data.remote_id}`, item);
  }

  for (const item of visible) {
    const data = item.data!;
    const parentKey = data.parent_remote_id
      ? `${data.account_id}:${data.parent_remote_id}`
      : "";
    if (parentKey && byKey.has(parentKey) && parentKey !== `${data.account_id}:${data.remote_id}`) {
      const list = children.get(parentKey) ?? [];
      list.push(item);
      children.set(parentKey, list);
    } else {
      roots.push(item);
    }
  }

  const ordered: FolderTreeNode[] = [];
  const visited = new Set<string>();

  const walk = (item: MailFolderSnapshot, depth: number) => {
    if (visited.has(item.id)) return;
    visited.add(item.id);
    const data = item.data!;
    const clampedDepth = Math.min(depth, MAX_MAIL_FOLDER_DEPTH);
    ordered.push({
      snapshot: item,
      depth: clampedDepth,
      label: data.display_name,
      accountPrefix: accountFilter ? "" : `${accountLabel(data.account_id)} / `,
    });
    const list = children.get(`${data.account_id}:${data.remote_id}`) ?? [];
    for (const child of list) {
      walk(child, depth + 1);
    }
  };

  for (const root of roots) {
    walk(root, 0);
  }
  for (const item of visible) {
    if (!visited.has(item.id)) {
      walk(item, 0);
    }
  }

  return ordered;
}

export function formatBytesCompact(bytes: number): string {
  if (bytes < 1024) return `${bytes} 字节`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

export function isAccountSnapshot(
  snapshot: MailSnapshot,
): snapshot is MailAccountSnapshot {
  return snapshot.kind === "account";
}

export function isFolderSnapshot(
  snapshot: MailSnapshot,
): snapshot is MailFolderSnapshot {
  return snapshot.kind === "folder";
}

export function isMessageSnapshot(
  snapshot: MailSnapshot,
): snapshot is MailMessageSnapshot {
  return snapshot.kind === "message";
}
