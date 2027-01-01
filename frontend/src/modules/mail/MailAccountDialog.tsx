import { useId, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type {
  MailAccountSnapshot,
  MailConfigResponse,
  MailProvider,
} from "./types";

const PROVIDER_OPTIONS: SelectOption[] = [
  { value: "graph", label: "Outlook / Microsoft Graph" },
  { value: "gmail", label: "Gmail / Google" },
  { value: "cloudflare", label: "自建邮箱" },
];

export function MailAccountDialog({
  open,
  snapshot,
  config,
  online,
  onClose,
  onSave,
}: {
  open: boolean;
  snapshot: MailAccountSnapshot | null;
  config: MailConfigResponse | null;
  online: boolean;
  onClose: () => void;
  onSave: (payload: {
    id: string;
    version: number;
    label: string;
    provider: MailProvider;
    address?: string;
    enabled: boolean;
  }) => void;
}) {
  const titleId = useId();
  const isEditing = Boolean(snapshot);
  const [label, setLabel] = useState(() => snapshot?.data?.label ?? "");
  const [provider, setProvider] = useState<MailProvider>(
    () => snapshot?.data?.provider ?? "graph",
  );
  const inbound = provider === "cloudflare";
  const [prefix, setPrefix] = useState("");
  const [domain, setDomain] = useState(() => config?.inbound_domains[0] ?? "");
  const [enabled, setEnabled] = useState(
    () => snapshot?.data?.enabled ?? true,
  );
  const [error, setError] = useState("");
  const [draftId] = useState(() => snapshot?.id ?? crypto.randomUUID());

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!online) {
      setError("此操作需要联网。");
      return;
    }
    const trimmed = label.trim();
    if (!trimmed) {
      setError("请填写邮箱显示名称。");
      return;
    }
    if (!isEditing) {
      if (provider === "graph" && !config?.graph) {
        setError("Outlook 应用尚未配置。");
        return;
      }
      if (provider === "gmail" && !config?.gmail) {
        setError("Gmail 应用尚未配置。");
        return;
      }
      if (inbound && (!domain || !config?.inbound_domains.includes(domain))) {
        setError("服务器尚未配置自建邮箱接收服务。");
        return;
      }
      if (inbound && (!/^[a-z0-9_+-]+(?:\.[a-z0-9_+-]+)*$/i.test(prefix) || prefix.length + domain.length > 253)) {
        setError("请检查前缀。可使用英文字母、数字、点、下划线、加号和连字符，点不能连续或用于首尾。");
        return;
      }
    }
    setError("");
    onSave({
      id: draftId,
      version: snapshot?.version ?? 0,
      label: trimmed,
      provider,
      address: inbound ? [prefix, domain].join("@").toLowerCase() : undefined,
      enabled,
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={isEditing ? "来源邮箱设置" : "添加来源邮箱"}
      description={
        isEditing
          ? `当前版本 ${snapshot?.version}；服务商创建后锁定。`
          : inbound ? "创建后自动接收新邮件。" : "添加后可完成授权并显式同步邮件。"
      }
      titleId={titleId}
      className="w-[min(480px,calc(100vw-24px))]"
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            关闭
          </Button>
          <Button
            type="submit"
            form="mail-account-form"
            variant="primary"
            disabled={!online || (!isEditing && inbound && !domain)}
          >
            保存设置
          </Button>
        </>
      }
    >
      <form
        id="mail-account-form"
        onSubmit={handleSubmit}
        className="space-y-4"
      >
        <div className="space-y-1.5">
          <label
            htmlFor="mail-account-label"
            className="block text-xs font-medium text-ink"
          >
            显示名称
          </label>
          <Input
            id="mail-account-label"
            maxLength={256}
            required
            disabled={!online}
            value={label}
            placeholder="例如：工作邮箱"
            onChange={(e) => {
              setLabel(e.target.value);
              setError("");
            }}
          />
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="mail-account-provider"
            className="block text-xs font-medium text-ink"
          >
            服务商
          </label>
          <Select
            id="mail-account-provider"
            aria-label="服务商"
            value={provider}
            options={PROVIDER_OPTIONS}
            disabled={!online || isEditing}
            onValueChange={(next) => {
              setProvider(next as MailProvider);
              setError("");
            }}
          />
          <p className="text-[11px] leading-relaxed wrap-anywhere text-ink-muted">
            {inbound
              ? isEditing ? snapshot?.data?.address : domain ? "地址统一为小写，创建后不可更改。" : "服务器尚未配置自建邮箱接收服务。"
              : "从来源邮箱只读获取邮件、正文与附件。"}
          </p>
        </div>

        {inbound && !isEditing && domain && (
          <div className="grid min-w-0 gap-3 sm:grid-cols-2">
            <div className="min-w-0 space-y-1.5">
              <label htmlFor="mail-prefix" className="text-xs font-medium text-ink">地址前缀</label>
              <Input id="mail-prefix" value={prefix} maxLength={64} required disabled={!online}
                placeholder="work" onChange={(e) => { setPrefix(e.target.value); setError(""); }} />
            </div>
            <div className="min-w-0 space-y-1.5">
              <label htmlFor="mail-domain" className="text-xs font-medium text-ink">邮箱域名</label>
              <Select id="mail-domain" aria-label="邮箱域名" value={domain} disabled={!online}
                options={(config?.inbound_domains ?? []).map((d) => ({ value: d, label: "@" + d }))}
                onValueChange={setDomain} />
            </div>
          </div>
        )}

        {isEditing && <div className="flex items-center justify-between gap-3 rounded-xl border border-line-subtle bg-input/50 px-3.5 py-2.5">
          <div>
            <p className="text-xs font-medium text-ink">{inbound ? "启用收信" : "启用连接"}</p>
            <p className="text-[11px] text-ink-muted">
              {inbound ? "停用后拒收新邮件，保留已存邮件。" : "停用后暂停授权与同步，保留已同步副本。"}
            </p>
          </div>
          <Switch
            aria-label={inbound ? "启用收信" : "启用连接"}
            checked={enabled}
            disabled={!isEditing || !online}
            onCheckedChange={setEnabled}
          />
        </div>}

        {error ? (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        ) : null}
      </form>
    </Dialog>
  );
}
