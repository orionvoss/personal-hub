import type { SearchKind } from "@/core/types";

export type MailKind = "account" | "folder" | "message";
export type MailProvider = "graph" | "gmail" | "cloudflare" | "hosted";
export type MailAccountStatus =
  | "authorization_required"
  | "ready"
  | "expired"
  | "error"
  | "disconnected";
export type MailAttachmentAvailability =
  | "stored"
  | "reference"
  | "missing"
  | "too_large";

export interface MailAddress {
  name: string;
  address: string;
}

export interface MailLink {
  kind: SearchKind;
  id: string;
}

export interface MailLocal {
  read: boolean;
  tags: string[];
  archived: boolean;
  links: MailLink[];
}

export interface MailBlobRef {
  hash: string;
  bytes: number;
}

export interface MailAttachment {
  remote_id: string;
  name: string;
  content_type: string;
  byte_length: number;
  blob: string | null;
  reference_url: string | null;
  availability: MailAttachmentAvailability;
}

export interface MailAccountData {
  provider: MailProvider;
  config_id: string;
  label: string;
  enabled: boolean;
  remote_id: string | null;
  address: string | null;
  status: MailAccountStatus;
  error: string | null;
  last_sync_at: string | null;
}

export interface MailFolderData {
  account_id: string;
  remote_id: string;
  parent_remote_id: string | null;
  well_known_name?: string;
  display_name: string;
  remote_missing: boolean;
}

export interface MailMessageData {
  trashed_at?: number;
  account_id: string;
  remote_id: string;
  thread_id?: string;
  folder_ids: string[];
  remote_revision: string | null;
  subject: string;
  from: MailAddress | null;
  to: MailAddress[];
  cc: MailAddress[];
  reply_to: MailAddress[];
  bcc?: MailAddress[];
  received_at: string | null;
  sent_at: string | null;
  is_read: boolean;
  is_draft: boolean;
  remote_missing: boolean;
  body: MailBlobRef | null;
  raw: MailBlobRef | null;
  mime: MailBlobRef | null;
  attachments: MailAttachment[];
  content_complete: boolean;
  content_error: string | null;
  local: MailLocal;
}

export interface MailAccountSnapshot {
  id: string;
  kind: "account";
  version: number;
  deleted: boolean;
  data: MailAccountData | null;
}

export interface MailFolderSnapshot {
  id: string;
  kind: "folder";
  version: number;
  deleted: boolean;
  data: MailFolderData | null;
}

export interface MailMessageSnapshot {
  id: string;
  kind: "message";
  version: number;
  deleted: boolean;
  data: MailMessageData | null;
}

export type MailSnapshot =
  | MailAccountSnapshot
  | MailFolderSnapshot
  | MailMessageSnapshot;

export type MailOperation =
  | { type: "create_mailbox"; address: string; label: string }
  | {
      type: "create_account";
      provider: MailProvider;
      config_id: string;
      label: string;
    }
  | {
      type: "update_account";
      label: string;
      enabled: boolean;
    }
  | {
      type: "disconnect_account";
    }
  | {
      type: "annotate";
      local: MailLocal;
    }
  | {
      type: "set_local_read";
      read: boolean;
    };

export interface MailConfigResponse {
  graph: boolean;
  gmail: boolean;
  inbound_domains: string[];
  credentials_ready: boolean;
}

export type MailSyncState = "running" | "complete" | "failed" | "interrupted";

export interface MailSyncRun {
  account_id: string;
  request_id: string;
  started_at: number;
  finished_at: number | null;
  state: MailSyncState;
  error: string | null;
}

export interface MailSyncListResponse {
  items: MailSyncRun[];
}

export interface MailMessagesResponse {
  items: MailMessageSnapshot[];
  next_after: string | null;
  has_more: boolean;
  sequence: number;
}

export interface MailContentPayload {
  text: string;
  html: string;
}

export interface MailContentResponse {
  mail: MailMessageSnapshot;
  content: MailContentPayload;
  sequence: number;
}

export interface MailObjectResponse {
  mail: MailSnapshot;
  sequence: number;
}

export interface MailFilter {
  account_id: string;
  folder_id: string;
  q: string;
  tag: string;
  archived: "" | "true" | "false";
  is_read: "" | "true" | "false";
}

// Source folder IDs cannot include a colon.
export const HUB_INBOX = "hub:inbox";
export const HUB_UNREAD = "hub:unread";
export const HUB_ARCHIVE = "hub:archive";
export const HUB_TRASH = "hub:trash";
export type MailSelectionAction = "archive" | "unarchive" | "trash" | "restore" | "purge";
export type MailBatch =
  | { type: MailSelectionAction; items: [string, number][]; confirm?: true }
  | { type: "empty"; account_id: string | null; through: number; messages: number; confirm: true }
  | { type: "delete_mailbox"; account_id: string; base_version: number; through: number; messages: number; attachments: number; confirm: true };

export type MailTabKey = "mail-inbox" | "mail-operations" | "mail-settings";
export type MailPane = "folders" | "list" | "reading";
