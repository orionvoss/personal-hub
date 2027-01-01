import {
  HUB_ARCHIVE, HUB_INBOX, HUB_TRASH, HUB_UNREAD,
  type MailAccountSnapshot, type MailFolderData, type MailFolderSnapshot,
  type MailMessageData, type MailMessageSnapshot, type MailProvider,
} from "./types";

export const VIEW_NAMES = new Map([
  [HUB_INBOX, "收件箱"],
  [HUB_UNREAD, "未读邮件"],
  [HUB_ARCHIVE, "已归档"],
  ["", "全部邮件"],
  [HUB_TRASH, "回收站"],
]);

export function groupAccounts(accounts: MailAccountSnapshot[]) {
  const groups = new Map<MailProvider, MailAccountSnapshot[]>([
    ["cloudflare", []], ["gmail", []], ["graph", []],
  ]);
  for (const account of accounts) {
    const provider = account.data?.provider;
    if (provider) groups.get(provider === "hosted" ? "cloudflare" : provider)!.push(account);
  }
  return [...groups].filter(([, group]) => group.length);
}

const gmailLabels = new Map([
  ["INBOX", "收件箱"], ["SENT", "已发送"], ["DRAFT", "草稿箱"],
  ["TRASH", "垃圾箱"], ["SPAM", "垃圾邮件"], ["UNREAD", "来源未读"],
  ["IMPORTANT", "重要邮件"], ["STARRED", "星标邮件"], ["ALL_MAIL", "所有邮件"],
  ["CATEGORY_PERSONAL", "主要"], ["CATEGORY_SOCIAL", "社交"],
  ["CATEGORY_PROMOTIONS", "促销"], ["CATEGORY_UPDATES", "更新"], ["CATEGORY_FORUMS", "论坛"],
]);
const outlookFolders = new Map([
  ["inbox", "收件箱"], ["sentitems", "已发送"], ["drafts", "草稿箱"],
  ["deleteditems", "垃圾箱"], ["junkemail", "垃圾邮件"], ["archive", "来源归档"],
]);

export function folderName(folder: MailFolderData, provider?: MailProvider) {
  if (provider === "graph") return outlookFolders.get(folder.well_known_name ?? "") ?? folder.display_name;
  return gmailLabels.get(folder.remote_id) ?? folder.display_name;
}

export interface FolderNode {
  id: string;
  name: string;
  path: string;
  children: FolderNode[];
}

export function buildFolderTree(folders: MailFolderSnapshot[], provider: MailProvider) {
  const nodes = new Map<string, FolderNode>();
  const paths = new Map<string, FolderNode>();
  for (const { id, data } of folders) {
    if (!data || data.remote_missing) continue;
    const node = { id, name: folderName(data, provider), path: data.display_name, children: [] };
    nodes.set(data.remote_id, node);
    paths.set(data.display_name, node);
  }
  const roots: FolderNode[] = [];
  for (const { data } of folders) {
    if (!data || data.remote_missing) continue;
    const node = nodes.get(data.remote_id)!;
    let parent = data.parent_remote_id ? nodes.get(data.parent_remote_id) : undefined;
    // Gmail returns paths. Nest only under a label that actually synced.
    const slash = node.path.lastIndexOf("/");
    if (provider === "gmail" && slash > 0) {
      parent = paths.get(node.path.slice(0, slash));
      if (parent) node.name = node.path.slice(slash + 1);
    }
    if (parent && parent !== node) parent.children.push(node);
    else if (isInboxFolder(data, provider)) roots.unshift(node);
    else roots.push(node);
  }
  return roots;
}

function isInboxFolder(folder: MailFolderData, provider?: MailProvider) {
  return provider === "graph" ? folder.well_known_name === "inbox" :
    provider === "gmail" && folder.remote_id === "INBOX";
}

// Same membership as /mail/messages?inbox=true. Inbound-only accounts have
// no other delivery destination. Hub archiving never rewrites folder_ids.
export function inInbox(
  message: MailMessageData, provider: MailProvider | undefined,
  folderFor: (id: string) => MailFolderData | null | undefined,
) {
  return !message.local.archived && (provider === "cloudflare" || provider === "hosted" ||
    message.folder_ids.some((id) => {
      const folder = folderFor(id);
      return folder && !folder.remote_missing && isInboxFolder(folder, provider);
    }));
}

export function mailCounts(
  messages: MailMessageSnapshot[], accounts: Map<string, MailAccountSnapshot>,
  folders: Map<string, MailFolderSnapshot>, selectedAccount: string,
) {
  const unread = new Map<string, number>();
  const views = new Map<string, number>();
  const folderCounts = new Map<string, number>();
  const increment = (map: Map<string, number>, id: string) => map.set(id, (map.get(id) ?? 0) + 1);
  const folderFor = (id: string) => folders.get(id)?.data;
  let total = 0;
  for (const { data } of messages) {
    if (!data) continue;
    const scoped = !selectedAccount || selectedAccount === data.account_id;
    if (data.trashed_at) {
      if (scoped) increment(views, HUB_TRASH);
      continue;
    }
    total++;
    if (data.local.read) continue;
    increment(unread, "");
    increment(unread, data.account_id);
    for (const id of data.folder_ids) increment(folderCounts, id);
    if (!scoped) continue;
    increment(views, HUB_UNREAD);
    if (data.local.archived) increment(views, HUB_ARCHIVE);
    else if (inInbox(data, accounts.get(data.account_id)?.data?.provider, folderFor)) {
      increment(views, HUB_INBOX);
    }
  }
  return { total, unread, views, folderCounts };
}
