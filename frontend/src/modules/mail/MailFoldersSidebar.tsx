import { ArrowLeft, Folder, Inbox, Settings2, Trash2 } from "lucide-react";
import { HUB_TRASH } from "./types";
import { useMemo } from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { MailAccountPicker } from "./MailAccountPicker";
import type { MailAccountSnapshot, MailFolderSnapshot } from "./types";
import { buildFolderTree } from "./validation";

const DEPTH_CLASSES = [
  "hub-mail-depth-0",
  "hub-mail-depth-1",
  "hub-mail-depth-2",
  "hub-mail-depth-3",
  "hub-mail-depth-4",
  "hub-mail-depth-5",
  "hub-mail-depth-6",
  "hub-mail-depth-7",
  "hub-mail-depth-8",
  "hub-mail-depth-9",
  "hub-mail-depth-10",
  "hub-mail-depth-11",
  "hub-mail-depth-12",
] as const;

export function MailFoldersSidebar({
  accounts,
  folders,
  selectedAccount,
  selectedFolder,
  trashCount,
  disabled,
  accountLabel,
  onSelectAccount,
  onSelectFolder,
  onBackToList,
  onManageAccounts,
}: {
  accounts: MailAccountSnapshot[];
  folders: MailFolderSnapshot[];
  selectedAccount: string;
  selectedFolder: string;
  trashCount: number;
  disabled: boolean;
  accountLabel: (id: string) => string;
  onSelectAccount: (accountId: string) => void;
  onSelectFolder: (folderId: string) => void;
  onBackToList: () => void;
  onManageAccounts: () => void;
}) {
  const folderTree = useMemo(
    () => buildFolderTree(folders, selectedAccount, accountLabel),
    [folders, selectedAccount, accountLabel],
  );

  return (
    <aside
      aria-label="邮箱与文件夹"
      className="hub-mail-pane-folders flex min-w-0 flex-col border-b border-line-subtle bg-sidebar/70 p-3.5 lg:border-r lg:border-b-0"
    >
      <div className="mb-3 flex items-center justify-between gap-2">
        <h2 className="text-[13px] font-semibold text-ink">邮箱与文件夹</h2>
        <Button
          variant="ghost"
          size="sm"
          className="hub-mail-mobile-only h-7 px-2 text-xs"
          onClick={onBackToList}
        >
          <ArrowLeft />
          <span>返回邮件</span>
        </Button>
      </div>

      <div className="space-y-1.5">
        <label
          htmlFor="mail-filter-account"
          className="block text-[11px] font-medium text-ink-muted"
        >
          来源邮箱
        </label>
        <MailAccountPicker
          accounts={accounts}
          selectedAccount={selectedAccount}
          disabled={disabled}
          onSelectAccount={onSelectAccount}
        />
      </div>

      <nav
        aria-label="邮件文件夹"
        className="mt-4 flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto"
      >
        <button
          type="button"
          data-folder=""
          aria-current={selectedFolder === "" ? "true" : undefined}
          disabled={disabled}
          onClick={() => onSelectFolder("")}
          className={cn(
            "hub-mail-depth-0 flex w-full cursor-pointer items-center gap-2 rounded-lg border py-1.5 pr-2.5 text-left text-xs transition-colors",
            "focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring disabled:pointer-events-none disabled:opacity-45",
            selectedFolder === ""
              ? "border-accent/35 bg-accent-soft/80 font-semibold text-[#d4daff]"
              : "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
          )}
        >
          <Inbox className="size-3.5 shrink-0" />
          <span className="truncate">全部文件夹</span>
        </button>

        <button
          type="button"
          aria-current={selectedFolder === HUB_TRASH ? "true" : undefined}
          disabled={disabled}
          onClick={() => onSelectFolder(HUB_TRASH)}
          className={cn(
            "flex w-full cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-left text-xs focus-visible:outline-ring disabled:opacity-45",
            selectedFolder === HUB_TRASH
              ? "border-accent/35 bg-accent-soft/80 font-semibold text-[#d4daff]"
              : "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
          )}
        >
          <Trash2 className="size-3.5 shrink-0" />
          <span>Hub 回收站</span>
          <span className="ml-auto tabular-nums">{trashCount}</span>
        </button>
        {folderTree.length > 0 && (
          <div className="mx-2.5 mt-2 border-t border-line-subtle pt-2 pb-1 text-[11px] text-ink-muted">来源文件夹</div>
        )}
        {folderTree.map((node) => {
          const isCurrent = selectedFolder === node.snapshot.id;
          const depthClass = DEPTH_CLASSES[node.depth] ?? "hub-mail-depth-12";
          return (
            <button
              key={node.snapshot.id}
              type="button"
              data-folder={node.snapshot.id}
              data-folder-depth={node.depth}
              aria-current={isCurrent ? "true" : undefined}
              disabled={disabled}
              onClick={() => onSelectFolder(node.snapshot.id)}
              title={`${node.accountPrefix}${node.label}`}
              className={cn(
                depthClass,
                "flex w-full cursor-pointer items-center gap-1.5 rounded-lg border py-1.5 pr-2.5 text-left text-xs transition-colors",
                "focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring disabled:pointer-events-none disabled:opacity-45",
                isCurrent
                  ? "border-accent/35 bg-accent-soft/80 font-semibold text-[#d4daff]"
                  : "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
              )}
            >
              <Folder className="size-3.5 shrink-0 opacity-75" />
              <span className="min-w-0 break-words">
                {node.accountPrefix ? (
                  <span className="text-ink-muted">{node.accountPrefix}</span>
                ) : null}
                <span>{node.label}</span>
              </span>
            </button>
          );
        })}
      </nav>

      <div className="mt-4 space-y-2.5 border-t border-line-subtle pt-3">
        <Button
          variant="outline"
          size="sm"
          className="w-full"
          onClick={onManageAccounts}
        >
          <Settings2 />
          <span>管理来源邮箱</span>
        </Button>
        <p className="text-[11px] leading-relaxed text-ink-muted">
          显示已同步到 Hub 的内容。原邮箱同步请在邮箱设置中明确执行。
        </p>
      </div>
    </aside>
  );
}
