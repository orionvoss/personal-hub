import { KeyRound, Plus, RefreshCw, Settings2, Unplug } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { formatMailTimestamp } from "./order";
import type { MailAccountSnapshot, MailConfigResponse } from "./types";
import {
  MAIL_ACCOUNT_STATES,
  MAIL_PROVIDER_NAMES,
  mailErrorMessage,
} from "./validation";

export function MailSettingsTab({
  accounts,
  config,
  configStatusText,
  displayZone,
  canRead,
  online,
  onSelectAccountInbox,
  onAddAccount,
  onEditAccount,
  onAuthorizeAccount,
  onSyncAccount,
  onRequestDisconnect,
}: {
  accounts: MailAccountSnapshot[];
  config: MailConfigResponse | null;
  configStatusText: string;
  displayZone: string;
  canRead: boolean;
  online: boolean;
  onSelectAccountInbox: (accountId: string) => void;
  onAddAccount: () => void;
  onEditAccount: (account: MailAccountSnapshot) => void;
  onAuthorizeAccount: (account: MailAccountSnapshot) => void;
  onSyncAccount: (accountId: string) => void;
  onRequestDisconnect: (account: MailAccountSnapshot) => void;
}) {
  return (
    <section
      aria-labelledby="mail-settings-heading"
      className="space-y-4 rounded-xl border border-line-subtle bg-surface p-4 sm:p-5"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2
            id="mail-settings-heading"
            tabIndex={-1}
            className="text-base font-semibold text-ink outline-none"
          >
            来源邮箱
          </h2>
          <p className="mt-0.5 text-xs text-ink-muted">
            {configStatusText || "管理 Gmail、Outlook 与自建邮箱。"}
          </p>
          {config && <p className="mt-1 break-all text-xs text-ink-secondary">
            {config.inbound_domains.length
              ? "自建邮箱接收域名：" + config.inbound_domains.join("、")
              : "服务器尚未配置自建邮箱接收服务。"}
          </p>}
        </div>
        <Button
          variant="primary"
          size="sm"
          disabled={!online || !config}
          onClick={onAddAccount}
        >
          <Plus />
          <span>添加邮箱</span>
        </Button>
      </div>

      {accounts.length === 0 ? (
        <EmptyState
          icon={<KeyRound />}
          title="尚未添加来源邮箱"
          description="添加 Gmail、Outlook 或自建域名邮箱开始使用。"
        />
      ) : (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          {accounts.map((snapshot) => {
            const d = snapshot.data;
            if (!d) return null;
            const inbound = d.provider === "cloudflare";
            const legacy = d.provider === "hosted";
            const removed = inbound && d.status === "disconnected";
            const unavailable = inbound && !config?.inbound_domains.includes(d.address?.split("@")[1] ?? "");
            const statusText = legacy ? "历史记录" : removed ? "地址已删除"
              : inbound && d.enabled ? unavailable ? "域名未就绪" : "已启用收信" : d.enabled
              ? MAIL_ACCOUNT_STATES[d.status]
              : "已停用";
            const statusVariant = !d.enabled || unavailable || legacy
              ? "secondary"
              : d.status === "ready"
                ? "success"
                : d.status === "error" || d.status === "expired"
                  ? "destructive"
                  : "warning";

            return (
              <article
                key={snapshot.id}
                className="flex min-w-0 flex-col gap-3 rounded-xl border border-line-subtle bg-input/40 p-4"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <button
                      type="button"
                      disabled={!canRead}
                      onClick={() => onSelectAccountInbox(snapshot.id)}
                      className="cursor-pointer truncate text-left text-sm font-semibold text-ink transition-colors hover:text-accent disabled:pointer-events-none disabled:opacity-45"
                    >
                      {d.label}
                    </button>
                    <Badge variant={statusVariant}>{statusText}</Badge>
                  </div>
                  <p className="break-all text-xs text-ink-secondary">
                    {d.address || "尚未选择来源邮箱"} ·{" "}
                    {MAIL_PROVIDER_NAMES[d.provider]}
                  </p>
                  <p className="text-[11px] text-ink-muted tabular-nums">
                    {legacy || removed ? "仅保留已存邮件" : inbound ? "邮件由服务器接收，刷新即可查看。" : d.last_sync_at
                      ? `最后完整同步 ${formatMailTimestamp(d.last_sync_at, displayZone)}`
                      : "尚无完整同步"}
                  </p>
                </div>

                {!legacy && d.error ? (
                  <p className="rounded-lg border border-danger/35 bg-danger-soft/50 px-2.5 py-1.5 text-xs text-danger">
                    连接提示：{mailErrorMessage(d.error)}
                  </p>
                ) : null}

                {!removed && !legacy && <div className="mt-auto flex flex-wrap items-center gap-2 border-t border-line-subtle/70 pt-3">
                  {!inbound && <>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={!online}
                    onClick={() => onAuthorizeAccount(snapshot)}
                  >
                    <KeyRound />
                    <span>{d.remote_id ? "重新授权" : "授权连接"}</span>
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={!online}
                    onClick={() => onSyncAccount(snapshot.id)}
                  >
                    <RefreshCw />
                    <span>同步原邮箱</span>
                  </Button>
                  </>}
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={!online}
                    onClick={() => onEditAccount(snapshot)}
                  >
                    <Settings2 />
                    <span>设置</span>
                  </Button>
                  {d.status !== "disconnected" && d.remote_id ? (
                    <Button
                      variant="destructive"
                      size="sm"
                      disabled={!online}
                      onClick={() => onRequestDisconnect(snapshot)}
                    >
                      <Unplug />
                      <span>{inbound ? "删除邮箱" : "断开连接"}</span>
                    </Button>
                  ) : null}
                </div>}
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
