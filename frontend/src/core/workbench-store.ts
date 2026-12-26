import {
  readDisplayZone,
  saveDisplayZone,
  subscribeDisplayZone,
} from "./preferences";
import { registerShellController } from "./service-worker";
import {
  createSharedAuth,
  type AccessClient,
  type SharedAuthClient,
} from "./storage";
import {
  HubError,
  type ConnectionMode,
  type ShellStatus,
  type SyncSession,
  type ToastItem,
  type ToastTone,
  type WorkspaceIO,
} from "./types";

export interface ActiveModuleState {
  area: string;
  mode: ConnectionMode;
  statusMessage: string;
  isError: boolean;
  isPendingWrite: boolean;
  busy: boolean;
  session: SyncSession | null;
}

export interface ActiveModuleHandle {
  area: string;
  io: WorkspaceIO;
  access: AccessClient;
  getState: () => ActiveModuleState;
  refresh: () => Promise<void>;
  reconnectOnline: () => Promise<void>;
  beforeLogout: () => void;
  onAuthInvalidated: () => void;
}

export interface WorkbenchSnapshot {
  session: SyncSession | null;
  mode: ConnectionMode;
  statusMessage: string;
  isError: boolean;
  isPendingWrite: boolean;
  busy: boolean;
  activeArea: string | null;
  displayZone: string;
  refreshTick: number;
  shellStatus: ShellStatus;
  toasts: ToastItem[];
}

export class WorkbenchStore {
  readonly sharedAuth: SharedAuthClient;

  private listeners = new Set<() => void>();
  private toastSeq = 0;
  private toastTimers = new Map<number, number>();
  private shellApply: () => void = () => {};
  private shellUnsub: () => void = () => {};
  private activeModule: ActiveModuleHandle | null = null;
  private authInvalidated = false;
  private authBusy = false;
  private started = false;
  private cleanupFns: (() => void)[] = [];

  private snapshot: WorkbenchSnapshot = {
    session: null,
    mode: "connecting",
    statusMessage: "正在接入…",
    isError: false,
    isPendingWrite: false,
    busy: false,
    activeArea: null,
    displayZone: readDisplayZone(),
    refreshTick: 0,
    shellStatus: { state: "idle", message: "", hasUpdate: false },
    toasts: [],
  };

  constructor() {
    this.sharedAuth = createSharedAuth();
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): WorkbenchSnapshot => this.snapshot;

  getActiveModule = (): ActiveModuleHandle | null => this.activeModule;

  private patch(partial: Partial<WorkbenchSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...partial };
    for (const listener of this.listeners) {
      listener();
    }
  }

  private publishModuleState(): void {
    const mod = this.activeModule;
    if (!mod) {
      const mode: ConnectionMode = this.authInvalidated
        ? "signed-out"
        : "connecting";
      this.patch({
        activeArea: null,
        session: null,
        mode,
        isPendingWrite: false,
        busy: this.authBusy,
      });
      return;
    }
    const state = mod.getState();
    this.patch({
      activeArea: state.area,
      session: state.session,
      mode: state.mode,
      statusMessage: state.statusMessage,
      isError: state.isError,
      isPendingWrite: state.isPendingWrite,
      busy: state.busy || this.authBusy,
    });
    document.dispatchEvent(
      new CustomEvent("personal-hub-access-state", {
        detail: { mode: state.mode, pending: state.isPendingWrite },
      }),
    );
  }

  registerModule = (handle: ActiveModuleHandle): (() => void) => {
    this.activeModule = handle;
    this.publishModuleState();
    return () => {
      if (this.activeModule === handle) {
        this.activeModule = null;
        this.publishModuleState();
      }
    };
  };

  syncModule = (handle: ActiveModuleHandle): void => {
    if (this.activeModule !== handle) return;
    if (handle.getState().mode === "online") {
      this.authInvalidated = false;
    }
    this.publishModuleState();
  };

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

  triggerRefresh = (): void => {
    const mod = this.activeModule;
    if (!mod || this.snapshot.busy || !this.snapshot.session) return;
    this.patch({ refreshTick: this.snapshot.refreshTick + 1 });
    void mod.refresh();
  };

  applyShellUpdate = (): void => {
    this.shellApply();
  };

  reconnectOnline = async (): Promise<void> => {
    const mod = this.activeModule;
    if (!mod || this.authBusy) return;
    await mod.reconnectOnline();
  };

  logout = async (): Promise<void> => {
    if (this.authBusy) return;
    this.authBusy = true;
    this.publishModuleState();
    this.activeModule?.beforeLogout();
    try {
      const { remotePending } = await this.sharedAuth.logout();
      this.authInvalidated = true;
      this.activeModule?.onAuthInvalidated();
      if (!remotePending) {
        window.location.replace("/login");
        return;
      }
      const message =
        "本机已退出。服务器会话尚未撤销；联网后将先撤销该会话，再重新登录。";
      this.patch({ isError: true, statusMessage: message });
      this.notify("warning", "等待撤销远端会话", message);
    } catch (error) {
      const message =
        error instanceof Error ? error.message : "退出登录未完成，请重试。";
      this.patch({ isError: true, statusMessage: message });
      this.notify("error", "退出异常", message);
    } finally {
      this.authBusy = false;
      this.publishModuleState();
    }
  };

  updateTimeZone = async (time_zone: string): Promise<void> => {
    const session = this.snapshot.session;
    if (!session || session.offline || this.snapshot.busy) {
      throw new HubError("当前离线，此操作需要联网。", "offline_unavailable");
    }
    this.authBusy = true;
    this.publishModuleState();
    try {
      const result = await this.sharedAuth.sharedApi<{ time_zone: string }>(
        "/settings/time-zone",
        "POST",
        { time_zone },
      );
      if (!saveDisplayZone(result.time_zone)) {
        throw new HubError("服务器响应异常，请刷新重试。", "invalid_response");
      }
      this.patch({ displayZone: result.time_zone });
      this.notify(
        "success",
        "工作台时区已更新",
        `当前时区：${result.time_zone}`,
      );
    } finally {
      this.authBusy = false;
      this.publishModuleState();
    }
  };

  start(): void {
    if (this.started) return;
    this.started = true;

    const unsubBlocked = this.sharedAuth.onBlocked(() => {
      this.authInvalidated = true;
      this.activeModule?.beforeLogout();
      this.activeModule?.onAuthInvalidated();
      this.patch({
        mode: "signed-out",
        session: null,
        isError: false,
        statusMessage: "已退出登录，本地会话已清除。",
      });
    });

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
    this.shellUnsub = controller.unsubscribe;

    const onOnline = async () => {
      try {
        await this.sharedAuth.ownerAccess(async () => {
          if (!(await this.sharedAuth.readGate()).logoutPending) return;
          try {
            await this.sharedAuth.verifySession();
          } catch (error) {
            if (!(error instanceof HubError && error.status === 401)) throw error;
            window.location.replace("/login");
          }
        });
      } catch (error) {
        this.notify("error", "无法核对会话", error instanceof Error ? error.message : "请重试。");
      }
    };
    window.addEventListener("online", onOnline);
    this.cleanupFns = [unsubBlocked, unsubZone, () => window.removeEventListener("online", onOnline)];
  }

  stop(): void {
    if (!this.started) return;
    this.started = false;
    this.shellUnsub();
    for (const fn of this.cleanupFns) fn();
    this.cleanupFns = [];
    for (const timer of this.toastTimers.values()) {
      window.clearTimeout(timer);
    }
    this.toastTimers.clear();
  }
}
