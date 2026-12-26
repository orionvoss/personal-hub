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
  { value: "hosted", label: "自己服务器上的域名邮箱" },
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
    enabled: boolean;
  }) => void;
}) {
  const titleId = useId();
  const isEditing = Boolean(snapshot);
  const [label, setLabel] = useState(() => snapshot?.data?.label ?? "");
  const [provider, setProvider] = useState<MailProvider>(
    () => snapshot?.data?.provider ?? "graph",
  );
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
      if (provider === "hosted" && !config?.hosted) {
        setError("自建邮箱服务尚未配置。");
        return;
      }
    }
    setError("");
    onSave({
      id: draftId,
      version: snapshot?.version ?? 0,
      label: trimmed,
      provider,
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
          : "添加后可完成授权并显式同步邮件。"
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
            disabled={!online}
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
          <p className="text-[11px] leading-relaxed text-ink-muted">
            {provider === "hosted"
              ? "通过 IMAP 读取邮件。服务器启用开户能力时，可创建自己的邮箱地址。"
              : "从来源邮箱只读获取邮件、正文与附件。"}
          </p>
        </div>

        <div className="flex items-center justify-between gap-3 rounded-xl border border-line-subtle bg-input/50 px-3.5 py-2.5">
          <div>
            <p className="text-xs font-medium text-ink">启用连接</p>
            <p className="text-[11px] text-ink-muted">
              停用后暂停授权与同步，保留已同步副本。
            </p>
          </div>
          <Switch
            aria-label="启用连接"
            checked={enabled}
            disabled={!isEditing || !online}
            onCheckedChange={setEnabled}
          />
        </div>

        {error ? (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        ) : null}
      </form>
    </Dialog>
  );
}
