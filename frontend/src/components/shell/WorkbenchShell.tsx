import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { StatusBanner, ToastViewport } from "@/components/ui/toast";
import { useHub } from "@/core/hub-context";
import { GlobalSearchDialog } from "./GlobalSearchDialog";
import { SessionsDialog } from "./SessionsDialog";
import { Sidebar } from "./Sidebar";
import { TimeZoneDialog } from "./TimeZoneDialog";
import { Topbar } from "./Topbar";

export function WorkbenchShell({
  pageTitle,
  hidePendingBanner = false,
  children,
}: {
  pageTitle: string;
  hidePendingBanner?: boolean;
  children: ReactNode;
}) {
  const {
    mode,
    statusMessage,
    isError,
    isPendingWrite,
    shellStatus,
    applyShellUpdate,
    reconnectOnline,
    toasts,
    dismissToast,
  } = useHub();

  const [navOpen, setNavOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [zoneOpen, setZoneOpen] = useState(false);
  const [sessionsOpen, setSessionsOpen] = useState(false);

  const openSearch = useCallback(() => {
    setNavOpen(false);
    setSearchOpen(true);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && navOpen) {
        event.preventDefault();
        setNavOpen(false);
        return;
      }
      if (
        (event.ctrlKey || event.metaKey) &&
        event.key.toLowerCase() === "k" &&
        !document.querySelector("dialog[open]")
      ) {
        event.preventDefault();
        openSearch();
      }
    };
    const onHashChange = () => {
      if (window.location.hash === "#search-query") openSearch();
    };
    document.addEventListener("keydown", onKeyDown);
    window.addEventListener("hashchange", onHashChange);
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("hashchange", onHashChange);
    };
  }, [navOpen, openSearch]);

  useEffect(() => {
    if (
      window.location.hash === "#search-query" &&
      (mode === "online" || mode === "offline")
    ) {
      queueMicrotask(openSearch);
    }
  }, [mode, openSearch]);

  const browserOffline = typeof navigator !== "undefined" && !navigator.onLine;
  const effectiveOffline = mode === "offline" || (mode === "online" && browserOffline);

  return (
    <div className="min-h-dvh bg-canvas text-ink">
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[70] focus:rounded-lg focus:border focus:border-accent focus:bg-elevated focus:px-3 focus:py-2 focus:text-xs focus:font-medium focus:text-ink"
      >
        跳到主要内容
      </a>

      <Sidebar open={navOpen} onClose={() => setNavOpen(false)} />

      <div className="flex min-h-dvh flex-col lg:pl-[224px]">
        <Topbar
          pageTitle={pageTitle}
          onOpenNav={() => setNavOpen(true)}
          onOpenSearch={openSearch}
          onOpenTimeZone={() => setZoneOpen(true)}
          onOpenSessions={() => setSessionsOpen(true)}
        />

        <main
          id="main-content"
          tabIndex={-1}
          className="mx-auto w-full max-w-[1360px] flex-1 px-4 py-6 outline-none sm:px-6 lg:px-8 lg:py-7"
        >
          <div className="space-y-4">
            {isPendingWrite && !hidePendingBanner ? (
              <StatusBanner tone="warning">
                有一个保存结果尚待确认，请核对原请求后再继续操作。
              </StatusBanner>
            ) : isError || mode === "signed-out" ? (
              <StatusBanner
                tone="error"
                action={
                  mode === "signed-out" ? (
                    <Button variant="outline" size="sm" asChild>
                      <a href="/login">前往登录</a>
                    </Button>
                  ) : null
                }
              >
                {mode === "signed-out" ? "未登录或会话已失效，请重新登录。" : statusMessage}
              </StatusBanner>
            ) : effectiveOffline ? (
              <StatusBanner
                tone="warning"
                action={
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => void reconnectOnline()}
                  >
                    联网核对会话
                  </Button>
                }
              >
                当前显示离线副本，恢复联网后可核对会话并查看最新数据。
              </StatusBanner>
            ) : null}

            {shellStatus.hasUpdate ? (
              <StatusBanner
                tone="info"
                action={
                  <Button variant="primary" size="sm" onClick={applyShellUpdate}>
                    已保存，更新并重新载入
                  </Button>
                }
              >
                {shellStatus.message}
              </StatusBanner>
            ) : null}

            {children}
          </div>
        </main>
      </div>

      <GlobalSearchDialog open={searchOpen} onOpenChange={setSearchOpen} />
      <TimeZoneDialog
        key={zoneOpen ? "open" : "closed"}
        open={zoneOpen}
        onOpenChange={setZoneOpen}
      />
      <SessionsDialog open={sessionsOpen} onOpenChange={setSessionsOpen} />
      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
