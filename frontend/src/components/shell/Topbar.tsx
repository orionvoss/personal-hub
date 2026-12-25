import {
  Download,
  Globe,
  LogOut,
  Menu,
  RefreshCw,
  Search,
  ShieldCheck,
  Wifi,
  WifiOff,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { useHub } from "@/core/hub-context";
import { cn } from "@/lib/utils";

export function Topbar({
  pageTitle,
  onOpenNav,
  onOpenSearch,
  onOpenTimeZone,
  onOpenSessions,
}: {
  pageTitle: string;
  onOpenNav: () => void;
  onOpenSearch: () => void;
  onOpenTimeZone: () => void;
  onOpenSessions: () => void;
}) {
  const {
    mode,
    statusMessage,
    isError,
    isPendingWrite,
    busy,
    session,
    displayZone,
    triggerRefresh,
    reconnectOnline,
    logout,
    shellStatus,
    applyShellUpdate,
  } = useHub();

  const browserOffline = typeof navigator !== "undefined" && !navigator.onLine;
  const effectiveOffline = mode === "offline" || (mode === "online" && browserOffline);
  const attention = isError || isPendingWrite;

  const statusLabel = attention
    ? "需要处理"
    : effectiveOffline
      ? "离线副本"
      : mode === "online"
        ? "已连接"
        : mode === "signed-out"
          ? "未登录"
          : "连接中";

  const dotClass = attention
    ? "bg-danger"
    : effectiveOffline
      ? "bg-warning"
      : mode === "online"
        ? "bg-success"
        : "bg-ink-muted";

  const controlsDisabled = !session || busy;
  const onlineOnlyDisabled = !session || effectiveOffline || busy;

  return (
    <header className="sticky top-0 z-30 flex h-[58px] shrink-0 items-center justify-between gap-3 border-b border-line-subtle bg-sidebar/90 px-4 backdrop-blur-md lg:px-6">
      <div className="flex min-w-0 items-center gap-2.5">
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="打开模块导航"
          onClick={onOpenNav}
          className="lg:hidden"
        >
          <Menu />
        </Button>

        <nav aria-label="当前位置" className="flex min-w-0 items-center gap-2 text-xs">
          <span className="hidden text-ink-muted sm:inline">工作空间</span>
          <span aria-hidden="true" className="hidden text-line-strong sm:inline">
            /
          </span>
          <strong className="truncate text-[13px] font-medium text-ink">
            {pageTitle}
          </strong>
        </nav>
      </div>

      <div className="flex items-center gap-1.5 sm:gap-2">
        <button
          type="button"
          onClick={onOpenSearch}
          aria-label="全局搜索"
          className={cn(
            "inline-flex h-8 cursor-pointer items-center gap-2 rounded-lg border border-line bg-input/90 px-2.5 text-xs text-ink-secondary",
            "transition-colors hover:border-line-strong hover:bg-surface-hover hover:text-ink",
            "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
            "sm:min-w-[168px] sm:justify-between",
          )}
        >
          <span className="inline-flex items-center gap-1.5">
            <Search className="size-3.5 text-ink-muted" />
            <span className="hidden sm:inline">搜索全部模块…</span>
          </span>
          <kbd className="hidden rounded border border-line-subtle bg-elevated px-1.5 py-0.5 font-mono text-[10px] text-ink-muted sm:inline">
            Ctrl K
          </kbd>
        </button>

        <Button
          variant="ghost"
          size="sm"
          disabled={onlineOnlyDisabled}
          onClick={onOpenTimeZone}
          title={`工作台时区：${displayZone}`}
          className="hidden text-ink-secondary xl:inline-flex"
        >
          <Globe className="text-ink-muted" />
          <span className="max-w-[140px] truncate tabular-nums">{displayZone}</span>
        </Button>

        <Button
          variant="ghost"
          size="icon-sm"
          disabled={onlineOnlyDisabled}
          onClick={onOpenTimeZone}
          aria-label={`工作台时区：${displayZone}`}
          title={`工作台时区：${displayZone}`}
          className="text-ink-secondary xl:hidden"
        >
          <Globe />
        </Button>

        <Button
          variant="ghost"
          size="sm"
          disabled={onlineOnlyDisabled}
          onClick={onOpenSessions}
          title="登录会话管理"
          className="hidden text-ink-secondary md:inline-flex"
        >
          <ShieldCheck className="text-ink-muted" />
          <span>会话</span>
        </Button>

        <Button
          variant="ghost"
          size="icon-sm"
          disabled={onlineOnlyDisabled}
          onClick={onOpenSessions}
          aria-label="登录会话管理"
          title="登录会话管理"
          className="text-ink-secondary md:hidden"
        >
          <ShieldCheck />
        </Button>

        <Button
          variant="outline"
          size="icon-sm"
          disabled={controlsDisabled}
          onClick={triggerRefresh}
          aria-label="刷新工作台"
          title="刷新工作台"
        >
          <RefreshCw className={cn(busy && "animate-spin")} />
        </Button>

        {shellStatus.hasUpdate ? (
          <Button
            variant="subtle"
            size="sm"
            onClick={applyShellUpdate}
            className="hidden border-warning/40 bg-warning-soft text-warning hover:border-warning/60 hover:bg-warning-soft/80 sm:inline-flex"
          >
            <Download />
            <span>有更新</span>
          </Button>
        ) : null}

        <DropdownMenu
          trigger={(props) => (
            <button
              type="button"
              onClick={props.toggle}
              aria-expanded={props["aria-expanded"]}
              aria-haspopup={props["aria-haspopup"]}
              aria-label={`连接状态：${statusLabel}`}
              className={cn(
                "inline-flex h-8 cursor-pointer items-center gap-2 rounded-lg border border-transparent px-2.5 text-xs font-medium",
                "transition-colors hover:border-line hover:bg-surface-hover",
                "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
                attention
                  ? "text-danger"
                  : effectiveOffline
                    ? "text-warning"
                    : "text-ink-secondary hover:text-ink",
              )}
            >
              <span className={cn("size-2 rounded-full", dotClass)} />
              <span className="hidden sm:inline">{statusLabel}</span>
            </button>
          )}
        >
          {(close) => (
            <>
              <div className="px-2.5 py-2">
                <div className="flex items-center gap-2 text-xs font-medium text-ink">
                  {effectiveOffline ? (
                    <WifiOff className="size-3.5 text-warning" />
                  ) : (
                    <Wifi className="size-3.5 text-success" />
                  )}
                  <span>{statusLabel}</span>
                </div>
                <p className="mt-1 text-[11px] leading-relaxed text-ink-muted">
                  {statusMessage}
                </p>
                {shellStatus.message ? (
                  <p className="mt-1.5 border-t border-line-subtle pt-1.5 text-[11px] leading-relaxed text-ink-muted">
                    {shellStatus.message}
                  </p>
                ) : null}
              </div>

              <DropdownMenuSeparator />

              <DropdownMenuItem
                disabled={!session || busy}
                onClick={() => {
                  close();
                  void reconnectOnline();
                }}
              >
                <RefreshCw />
                <span>联网核对会话</span>
              </DropdownMenuItem>

              <DropdownMenuItem
                disabled={onlineOnlyDisabled}
                onClick={() => {
                  close();
                  onOpenTimeZone();
                }}
              >
                <Globe />
                <span className="truncate">时区：{displayZone}</span>
              </DropdownMenuItem>

              <DropdownMenuItem
                disabled={onlineOnlyDisabled}
                onClick={() => {
                  close();
                  onOpenSessions();
                }}
              >
                <ShieldCheck />
                <span>登录会话管理</span>
              </DropdownMenuItem>

              {shellStatus.hasUpdate ? (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onClick={() => {
                      close();
                      applyShellUpdate();
                    }}
                    className="text-warning hover:bg-warning-soft"
                  >
                    <Download />
                    <span>已保存，更新并重新载入</span>
                  </DropdownMenuItem>
                </>
              ) : null}

              <DropdownMenuSeparator />

              <DropdownMenuItem
                destructive
                disabled={busy}
                onClick={() => {
                  close();
                  void logout();
                }}
              >
                <LogOut />
                <span>退出登录</span>
              </DropdownMenuItem>
            </>
          )}
        </DropdownMenu>
      </div>
    </header>
  );
}
