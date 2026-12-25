import { createSyncApi, writeResultUnknown } from "./api";
import { homeOfflinePolicy } from "./offline";
import {
  readDisplayZone,
  saveDisplayZone,
  subscribeDisplayZone,
} from "./preferences";
import { registerShellController } from "./service-worker";
import { createAccess, type AccessClient } from "./storage";
import { activateModule } from "./sync";
import {
  HubError,
  type ConnectionMode,
  type ShellStatus,
  type SyncSession,
  type ToastItem,
  type ToastTone,
  type WorkspaceIO,
} from "./types";

export function homeFailure(
  code: string,
  status = 0,
  data?: Record<string, unknown>,
): HubError {
  const messages: Record<string, string> = {
    unauthorized: "请登录后访问工作台。",
    invalid_response: "服务器响应异常，请刷新重试。",
    network: "网络暂不可用，可打开已缓存的模块。",
    offline_unavailable: "当前离线，此操作需要联网。",
    offline_cache_miss: "当前离线，尚无此查询的本机缓存。",
    unknown_time_zone: "此时区不可用，请重新选择。",
  };
  return new HubError(messages[code] || `操作未完成：${code}`, code, status, data);
}

export interface HubSnapshot {
  session: SyncSession | null;
  mode: ConnectionMode;
  statusMessage: string;
  isError: boolean;
  isPendingWrite: boolean;
  busy: boolean;
  displayZone: string;
  refreshTick: number;
  shellStatus: ShellStatus;
  toasts: ToastItem[];
}

export class HubStore {
  readonly access: AccessClient;
  readonly io: WorkspaceIO;

  private listeners = new Set<() => void>();
  private toastSeq = 0;
  private toastTimers = new Map<number, number>();
  private shellApply: () => void = () => {};
  private restoring = true;
  private started = false;
  private cleanupFns: (() => void)[] = [];

  private snapshot: HubSnapshot = {
    session: null,
    mode: "connecting",
    statusMessage: "正在接入…",
    isError: false,
    isPendingWrite: false,
    busy: false,
    displayZone: readDisplayZone(),
    refreshTick: 0,
    shellStatus: { state: "idle", message: "", hasUpdate: false },
    toasts: [],
  };

  constructor() {
    this.access = createAccess("home");
    const io: WorkspaceIO = {
      session: null,
      pending: null,
      busy: false,
      accessing: false,
      preparing: false,
      lock: () => {
        this.syncMode();
      },
      disconnect: () => {
        io.session?.controller.abort();
        io.session = null;
        io.pending = null;
        io.busy = false;
        this.restoring = false;
        this.patch({
          busy: false,
          isError: false,
          statusMessage: "已退出登录，本地会话已清除。",
        });
        this.syncMode();
      },
      api: async () => {
        throw homeFailure("cancelled");
      },
    };
    io.api = createSyncApi(io, this.access, homeFailure, io.disconnect, {
      offline: homeOfflinePolicy,
    });
    this.io = io;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): HubSnapshot => this.snapshot;

  private patch(partial: Partial<HubSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...partial };
    for (const listener of this.listeners) {
      listener();
    }
  }

  private syncMode(): void {
    const own = this.io.session;
    const pending = writeResultUnknown(this.io);
    const mode: ConnectionMode = own?.offline
      ? "offline"
      : this.restoring || this.io.accessing
        ? "connecting"
        : own
          ? "online"
          : "signed-out";
    this.patch({
      mode,
      session: own,
      isPendingWrite: pending,
      busy: this.io.busy,
    });
    document.dispatchEvent(
      new CustomEvent("personal-hub-access-state", {
        detail: { mode, pending },
      }),
    );
  }

  notify = (tone: ToastTone, title: string, description?: string): void => {
    const id = ++this.toastSeq;
    this.patch({
      toasts: [...this.snapshot.toasts.slice(-3), { id, title, description, tone }],
    });
    const timer = window.setTimeout(
      () => this.dismissToast(id),
      tone === "error" ? 6500 : 4000,
    );
    this.toastTimers.set(id, timer);
  };

  dismissToast = (id: number): void => {
    const timer = this.toastTimers.get(id);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      this.toastTimers.delete(id);
    }
    this.patch({
      toasts: this.snapshot.toasts.filter((item) => item.id !== id),
    });
  };

  setBusy = (next: boolean): void => {
    this.io.busy = next;
    this.syncMode();
  };

  triggerRefresh = (): void => {
    if (!this.io.session || this.io.busy || this.io.accessing) return;
    this.patch({ refreshTick: this.snapshot.refreshTick + 1 });
  };

  applyShellUpdate = (): void => {
    this.shellApply();
  };

  private async runAccess(
    action: () => Promise<void>,
    options: { connecting?: boolean; silentUnauthorized?: boolean } = {},
  ): Promise<void> {
    if (this.io.accessing || this.io.busy) return;
    this.io.accessing = true;
    this.io.lock();
    try {
      await action();
    } catch (error) {
      const hubError = error as HubError;
      const invalid =
        hubError.status === 401 ||
        hubError.code === "sync_generation_mismatch" ||
        hubError.code === "sync_protocol_upgrade_required";
      if (invalid) {
        this.io.beforeLogout?.();
        try {
          await this.access.invalidateLocal(hubError.code);
        } finally {
          this.io.disconnect(hubError);
        }
      } else if (options.connecting) {
        this.io.disconnect(hubError);
      }
      if (!options.silentUnauthorized || hubError.status !== 401) {
        this.patch({
          isError: true,
          statusMessage: hubError.message || "无法接入工作台。",
        });
        this.notify("error", "连接异常", hubError.message);
      }
    } finally {
      this.io.accessing = false;
      this.io.lock();
    }
  }

  private async activate(
    saved: Awaited<ReturnType<AccessClient["restore"]>>,
  ): Promise<void> {
    const own = await activateModule(
      this.io,
      this.access,
      saved,
      null,
      null,
      homeFailure,
    );
    if (own !== this.io.session) return;
    this.patch({
      isError: false,
      statusMessage: own.offline
        ? "离线首页 · 可导航到已缓存模块，登录尚未验证。"
        : "已连接，可搜索或打开任意模块。",
      refreshTick: this.snapshot.refreshTick + 1,
    });
    this.io.lock();
  }

  reconnectOnline = async (): Promise<void> => {
    await this.runAccess(async () => {
      const saved = await this.access.restore({ allowOffline: false });
      await this.activate(saved);
      this.notify("success", "已重新联机", "会话已与服务端核对完成。");
    });
  };

  logout = async (): Promise<void> => {
    this.io.beforeLogout?.();
    await this.runAccess(async () => {
      const { remotePending } = await this.access.logout();
      this.io.disconnect();
      if (!remotePending) {
        window.location.replace("/login");
        return;
      }
      const message =
        "本机已退出。服务器会话尚未撤销；联网后将先撤销该会话，再重新登录。";
      this.patch({ isError: true, statusMessage: message });
      this.notify("warning", "等待撤销远端会话", message);
    });
  };

  updateTimeZone = async (time_zone: string): Promise<void> => {
    const own = this.io.session;
    if (!own || own.offline || this.io.busy) {
      throw homeFailure("offline_unavailable");
    }
    this.setBusy(true);
    try {
      const result = await this.io.api<{ time_zone: string }>(
        "/settings/time-zone",
        "POST",
        { time_zone },
      );
      if (own !== this.io.session) return;
      if (!saveDisplayZone(result.time_zone)) {
        throw homeFailure("invalid_response");
      }
      this.patch({ displayZone: result.time_zone });
      this.notify("success", "工作台时区已更新", `当前时区：${result.time_zone}`);
    } finally {
      if (own === this.io.session) this.setBusy(false);
    }
  };

  start(): void {
    if (this.started) return;
    this.started = true;

    this.access.onBlocked(() => {
      this.io.beforeLogout?.();
      this.io.disconnect();
    });

    const onOfflineChange = () => this.io.lock();
    const onOnline = () => {
      if (this.io.session?.offline) void this.reconnectOnline();
    };
    const onBrowserOffline = () => this.io.lock();
    window.addEventListener("personal-hub-offline-change", onOfflineChange);
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onBrowserOffline);

    const unsubZone = subscribeDisplayZone((zone) => {
      this.patch({
        displayZone: zone,
        refreshTick: this.snapshot.refreshTick + 1,
      });
    });

    const controller = registerShellController((shellStatus) => {
      this.patch({ shellStatus });
    });
    this.shellApply = controller.applyUpdate;

    this.cleanupFns = [
      () =>
        window.removeEventListener(
          "personal-hub-offline-change",
          onOfflineChange,
        ),
      () => window.removeEventListener("online", onOnline),
      () => window.removeEventListener("offline", onBrowserOffline),
      unsubZone,
    ];

    this.restoring = false;
    void this.runAccess(async () => this.activate(await this.access.restore()), {
      connecting: true,
      silentUnauthorized: true,
    });
  }

  stop(): void {
    if (!this.started) return;
    this.started = false;
    for (const fn of this.cleanupFns) fn();
    this.cleanupFns = [];
    for (const timer of this.toastTimers.values()) {
      window.clearTimeout(timer);
    }
    this.toastTimers.clear();
  }
}
