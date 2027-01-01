import {
  Archive, ArrowLeft, ChevronRight, Folder, Inbox, Mail, Mails, Settings2, Trash2,
} from "lucide-react";
import { useMemo, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { MailCount } from "./MailAccountGroups";
import { MailAccountPicker } from "./MailAccountPicker";
import { buildFolderTree, groupAccounts, VIEW_NAMES, type FolderNode, type mailCounts } from "./navigation";
import {
  HUB_ARCHIVE, HUB_INBOX, HUB_TRASH, HUB_UNREAD,
  type MailAccountSnapshot, type MailFolderSnapshot,
} from "./types";
import { MAIL_PROVIDER_NAMES } from "./validation";

const views = [
  [HUB_INBOX, Inbox], [HUB_UNREAD, Mail], [HUB_ARCHIVE, Archive], ["", Mails], [HUB_TRASH, Trash2],
] as const;

function rowStyle(current: boolean, unread?: number) {
  return cn(
    "flex min-h-8 min-w-0 cursor-pointer items-center gap-2 rounded-lg border pr-2 text-left text-[13px] focus-visible:-outline-offset-2 disabled:pointer-events-none max-[980px]:min-h-10",
    current ? "border-accent/40 bg-accent-soft text-[#d4daff]" :
      "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
    unread && "font-semibold text-ink",
  );
}

export function MailFoldersSidebar({
  accounts, folders, selectedAccount, selectedFolder, counts, disabled, expanded, onExpand,
  onSelectAccount, onSelectFolder, onBackToList, onManageAccounts,
}: {
  accounts: MailAccountSnapshot[];
  folders: MailFolderSnapshot[];
  selectedAccount: string;
  selectedFolder: string;
  counts: ReturnType<typeof mailCounts>;
  disabled: boolean;
  expanded: Set<string>;
  onExpand: (next: Set<string>) => void;
  onSelectAccount: (accountId: string, fromList?: boolean) => void;
  onSelectFolder: (folderId: string, accountId: string) => void;
  onBackToList: () => void;
  onManageAccounts: () => void;
}) {
  const groups = useMemo(() => groupAccounts(accounts), [accounts]);
  const trees = useMemo(() => {
    const byAccount = new Map<string, MailFolderSnapshot[]>();
    for (const folder of folders) {
      if (!folder.data) continue;
      const id = folder.data.account_id;
      if (!byAccount.has(id)) byAccount.set(id, []);
      byAccount.get(id)!.push(folder);
    }
    const trees = new Map<string, FolderNode[]>();
    for (const { id, data } of accounts) {
      if (data?.provider === "graph" || data?.provider === "gmail") {
        trees.set(id, buildFolderTree(byAccount.get(id) ?? [], data.provider));
      }
    }
    return trees;
  }, [accounts, folders]);

  function toggle(key: string) {
    const next = new Set(expanded);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    onExpand(next);
  }

  function disclosure(id: string, name: string) {
    const open = expanded.has(id);
    return (
      <button
        type="button"
        aria-label={`${open ? "收起" : "展开"}${name}`}
        aria-expanded={open}
        onClick={() => toggle(id)}
        className="flex w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-ink-secondary hover:bg-surface-hover hover:text-ink max-[980px]:w-9"
      >
        <ChevronRight className={cn("size-3.5", open && "rotate-90")} />
      </button>
    );
  }

  function folderRows(nodes: FolderNode[], account: string, depth = 0): ReactNode {
    return nodes.map(({ id, name, path, children }) => {
      const current = selectedFolder === id;
      const unread = counts.folderCounts.get(id);
      return (
        <div key={id} className={cn(depth < 4 && "pl-3")}>
          <div className="flex">
            {children.length > 0 && disclosure(id, name)}
            <button
              type="button" data-folder={id} data-folder-depth={depth}
              aria-current={current ? "true" : undefined}
              disabled={disabled} title={`来源文件夹 · ${path}`}
              onClick={() => onSelectFolder(id, account)}
              className={cn(rowStyle(current, unread), "flex-1 pl-1.5 text-xs", !children.length && "ml-6 max-[980px]:ml-9")}
            >
              <Folder className="size-3.5 shrink-0 opacity-75" />
              <span className="truncate">{name}</span>
              <MailCount count={unread} />
            </button>
          </div>
          {expanded.has(id) && folderRows(children, account, depth + 1)}
        </div>
      );
    });
  }

  return (
    <aside aria-label="邮箱与文件夹" className="hub-mail-pane-folders flex min-w-0 flex-col border-line-subtle bg-sidebar/70 p-3 lg:border-r">
      <div className="mb-2 flex items-center justify-between gap-2">
        <label htmlFor="mail-filter-account" className="px-1 text-xs font-medium text-ink-secondary">来源邮箱</label>
        <Button variant="ghost" size="sm" className="hub-mail-mobile-only h-7 px-2 text-xs" onClick={onBackToList}>
          <ArrowLeft />返回邮件
        </Button>
      </div>
      <MailAccountPicker
        accounts={accounts} selectedAccount={selectedAccount} unread={counts.unread}
        disabled={disabled}
        onSelectAccount={onSelectAccount}
      />
      <nav aria-label="常用视图" className="mt-3 space-y-0.5">
        {views.map(([id, Icon]) => {
          const current = selectedFolder === id;
          const count = counts.views.get(id);
          return (
            <button
              key={id} type="button" data-folder={id}
              aria-current={current ? "true" : undefined}
              disabled={disabled} onClick={() => onSelectFolder(id, selectedAccount)}
              className={cn(rowStyle(current, id === HUB_TRASH ? 0 : count), "w-full pl-2")}
            >
              <Icon className="size-4 shrink-0" />
              {VIEW_NAMES.get(id)}
              <MailCount count={count} trash={id === HUB_TRASH} />
            </button>
          );
        })}
      </nav>
      {groups.length > 0 && (
        <nav aria-label="邮箱列表" className="mt-3 min-h-0 flex-1 overflow-y-auto border-t border-line-subtle pt-3">
          <h2 className="mb-1 px-1 text-xs font-medium text-ink-secondary">邮箱列表</h2>
          {groups.map(([provider, group]) => {
            const key = `group:${provider}`;
            const open = expanded.has(key);
            const unread = group.reduce((sum, { id }) => sum + (counts.unread.get(id) ?? 0), 0);
            return (
              <div key={provider}>
                <button
                  type="button" aria-expanded={open} onClick={() => toggle(key)}
                  className={cn(rowStyle(false, unread), "w-full pl-1")}
                >
                  <ChevronRight className={cn("size-4 shrink-0", open && "rotate-90")} />
                  {MAIL_PROVIDER_NAMES[provider]}
                  <MailCount count={unread} />
                </button>
                {open && group.map(({ id, data }) => {
                  const nodes = trees.get(id);
                  const current = id === selectedAccount;
                  const count = counts.unread.get(id);
                  return data && (
                    <div key={id} className="min-[981px]:pl-3">
                      <div className="flex">
                        {!!nodes?.length && disclosure(id, data.label)}
                        <button
                          type="button" data-account={id}
                          aria-current={current ? "true" : undefined}
                          disabled={disabled}
                          title={[data.label, data.address].filter(Boolean).join(" · ")}
                          onClick={() => onSelectAccount(id, true)}
                          className={cn(rowStyle(current, count), "flex-1 pl-1.5", !nodes?.length && "ml-6 max-[980px]:ml-9")}
                        >
                          <span className="truncate">{data.label}</span>
                          <MailCount count={count} />
                        </button>
                      </div>
                      {nodes && expanded.has(id) && folderRows(nodes, id)}
                    </div>
                  );
                })}
              </div>
            );
          })}
        </nav>
      )}
      <div className="mt-3 border-t border-line-subtle pt-2">
        <Button variant="ghost" size="sm" className="w-full justify-start px-2" onClick={onManageAccounts}>
          <Settings2 />管理来源邮箱
        </Button>
      </div>
    </aside>
  );
}
