import { RotateCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { StatusBanner } from "@/components/ui/toast";
import type { WriteSettlementStage } from "@/core/types";

export function settlementActionLabel(stage: WriteSettlementStage): string {
  switch (stage) {
    case "receipt":
      return "重试更新本机回执";
    case "sync":
      return "重试同步";
    case "views":
      return "刷新当前视图";
  }
}

export function WriteRecoveryBanner({
  isPendingWrite,
  settlementStage,
  settlementError,
  busy,
  offline,
  onRetryPending,
  onRetrySettlement,
  compact = false,
}: {
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  busy: boolean;
  offline: boolean;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  compact?: boolean;
}) {
  if (isPendingWrite) {
    return (
      <StatusBanner
        tone="warning"
        className={compact ? "px-3 py-2 text-xs" : undefined}
        action={
          <Button
            variant="primary"
            size="sm"
            disabled={busy || offline}
            onClick={onRetryPending}
          >
            <RotateCw />
            <span>原样重试</span>
          </Button>
        }
      >
        {offline
          ? "上次记账请求结果尚未确认，原请求已冻结；请恢复联网后原样重试。"
          : "上次记账请求结果尚未确认，原请求已冻结。请按原键重试，禁止重复发起新请求。"}
      </StatusBanner>
    );
  }

  if (settlementStage) {
    const label = settlementActionLabel(settlementStage);
    return (
      <StatusBanner
        tone="info"
        className={compact ? "px-3 py-2 text-xs" : undefined}
        action={
          <Button
            variant="primary"
            size="sm"
            disabled={busy}
            onClick={onRetrySettlement}
          >
            <RotateCw />
            <span>{label}</span>
          </Button>
        }
      >
        {settlementError ??
          "已保存到服务器（写入已结算），请完成本机状态更新。"}
      </StatusBanner>
    );
  }

  return null;
}
