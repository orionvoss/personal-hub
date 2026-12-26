import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import type { MailAccountSnapshot, MailConfigResponse } from "./types";

// Passwords remain strictly transient in memory and clear on submit, close, unmount, or page hide.
export function MailHostedDialog({
  open,
  account,
  config,
  online,
  busy,
  onClose,
  onProvision,
  onAuthorize,
}: {
  open: boolean;
  account: MailAccountSnapshot | null;
  config: MailConfigResponse | null;
  online: boolean;
  busy: boolean;
  onClose: () => void;
  onProvision: (account: MailAccountSnapshot, address: string) => void;
  onAuthorize: (
    account: MailAccountSnapshot,
    address: string,
    password: string,
  ) => Promise<void>;
}) {
  const titleId = useId();
  const addressRef = useRef<HTMLInputElement>(null);
  const passwordRef = useRef<HTMLInputElement>(null);
  const [address, setAddress] = useState(
    () => account?.data?.address ?? "",
  );
  const [password, setPassword] = useState("");
  const [confirmProvisionOpen, setConfirmProvisionOpen] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const clearSecret = () => {
      if (document.hidden) {
        setPassword("");
        if (passwordRef.current) passwordRef.current.value = "";
      }
    };
    document.addEventListener("visibilitychange", clearSecret);
    return () => {
      document.removeEventListener("visibilitychange", clearSecret);
    };
  }, []);

  const handleClose = () => {
    setPassword("");
    if (passwordRef.current) passwordRef.current.value = "";
    setConfirmProvisionOpen(false);
    setError("");
    onClose();
  };

  const validateAddress = (): string | null => {
    const trimmed = address.trim();
    if (!trimmed || (addressRef.current && !addressRef.current.checkValidity())) {
      setError("请填写完整邮箱地址。");
      return null;
    }
    setError("");
    return trimmed;
  };

  const handleRequestProvision = () => {
    if (!online || !account) return;
    const valid = validateAddress();
    if (!valid) return;
    setConfirmProvisionOpen(true);
  };

  const handleConfirmProvision = () => {
    if (!online || !account) return;
    const valid = validateAddress();
    if (!valid) {
      setConfirmProvisionOpen(false);
      return;
    }
    setConfirmProvisionOpen(false);
    onProvision(account, valid);
  };

  const handleAuthorizeSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!online || !account || busy) return;
    const valid = validateAddress();
    if (!valid) return;
    const secret = password;
    setPassword("");
    if (passwordRef.current) passwordRef.current.value = "";
    try {
      await onAuthorize(account, valid, secret);
    } catch (err) {
      setError(err instanceof Error ? err.message : "连接自建邮箱失败，请重试。");
    }
  };

  const canProvision =
    Boolean(account?.data) &&
    !account?.data?.remote_id &&
    Boolean(config?.hosted_provisioning);
  const domainsText = (config?.hosted_domains ?? []).join("、") || "无";

  return (
    <>
      <Dialog
        open={open && Boolean(account)}
        onOpenChange={(next) => {
          if (!next) handleClose();
        }}
        title="自建域名邮箱"
        description={`允许的域名：${domainsText}`}
        titleId={titleId}
        className="w-[min(500px,calc(100vw-24px))]"
        footer={
          <Button variant="secondary" onClick={handleClose}>
            关闭
          </Button>
        }
      >
        <form
          onSubmit={(e) => void handleAuthorizeSubmit(e)}
          autoComplete="off"
          className="space-y-4"
        >
          <div className="space-y-1.5">
            <label
              htmlFor="mail-hosted-address"
              className="block text-xs font-medium text-ink"
            >
              邮箱地址
            </label>
            <Input
              ref={addressRef}
              id="mail-hosted-address"
              type="email"
              autoComplete="off"
              required
              readOnly={Boolean(account?.data?.address)}
              disabled={!online || busy}
              value={address}
              placeholder="name@example.test"
              onChange={(e) => {
                setAddress(e.target.value);
                setError("");
              }}
            />
          </div>

          {canProvision ? (
            <Button
              variant="primary"
              className="w-full"
              disabled={!online || busy}
              onClick={handleRequestProvision}
            >
              在自己的服务器创建邮箱
            </Button>
          ) : null}

          <details className="rounded-xl border border-line-subtle bg-input/40 p-3.5 text-xs">
            <summary className="cursor-pointer font-medium text-ink-secondary hover:text-ink">
              连接或重新连接邮箱
            </summary>
            <div className="mt-3 space-y-3">
              <p className="leading-relaxed text-ink-muted">
                由本系统创建的邮箱重新连接时可留空；其他已有邮箱需要当前凭据。
              </p>
              <div className="space-y-1.5">
                <label
                  htmlFor="mail-hosted-password"
                  className="block text-xs font-medium text-ink"
                >
                  邮箱凭据
                </label>
                <Input
                  ref={passwordRef}
                  id="mail-hosted-password"
                  type="password"
                  autoComplete="off"
                  disabled={!online || busy}
                  value={password}
                  placeholder="凭据仅用于本次连接，绝不保存在浏览器"
                  onChange={(e) => {
                    setPassword(e.target.value);
                    setError("");
                  }}
                />
              </div>
              <Button
                type="submit"
                variant="outline"
                disabled={!online || busy}
              >
                {busy ? "正在连接…" : "连接邮箱"}
              </Button>
            </div>
          </details>

          <p className="text-[11px] leading-relaxed text-ink-muted">
            新邮箱的访问凭据由服务器安全生成。创建地址不会修改真实域名的 DNS。
          </p>

          {error ? (
            <p role="alert" className="text-xs text-danger">
              {error}
            </p>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={confirmProvisionOpen}
        onOpenChange={setConfirmProvisionOpen}
        title="创建自建域名邮箱"
        description={
          <>
            确认在你自己的邮件服务器创建{" "}
            <span className="font-mono text-ink">{address.trim()}</span>？
            新凭据将由服务器安全生成并加密保存。
          </>
        }
        confirmLabel="确认创建"
        cancelLabel="取消"
        onConfirm={handleConfirmProvision}
      />
    </>
  );
}
