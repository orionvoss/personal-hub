import { useEffect, useState, useSyncExternalStore } from "react";
import {
  createBinaryApi,
  createPendingWrites,
  createSyncApi,
  writeResultUnknown,
} from "./api";
import { useHub } from "./hub-context";
import type { OfflinePolicy } from "./offline";
import { createModuleAccess, type AccessClient } from "./storage";
import { activateModule, type ModuleSyncSchema } from "./sync";
import type {
  ConnectionMode,
  ErrorFactory,
  HubError,
  PendingWriteItem,
  StoredAreaState,
  SyncSession,
  WorkspaceIO,
} from "./types";
import type { ActiveModuleHandle, WorkbenchStore } from "./workbench-store";

export interface ModulePendingWriteConfig {
  validReceipt: (
    item: PendingWriteItem,
    result: Record<string, unknown>,
  ) => Promise<boolean> | boolean;
  confirmed: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
    reload: () => Promise<void> | void,
  ) => Promise<void> | void;
  rejected?: (
    error: HubError,
    item: PendingWriteItem,
    setStatus: (message: string, isError?: boolean) => void,
  ) => void;
  show?: (
    error: HubError,
    item: PendingWriteItem | undefined,
    setStatus: (message: string, isError?: boolean) => void,
  ) => void;
}

export interface ModuleRuntimeOptions {
  area: string;
  scope: string | null;
  schema: ModuleSyncSchema | null;
  failure: ErrorFactory;
  offlinePolicy?: OfflinePolicy;
  binaryFallbackCode?: string;
  onlineStatusMessage?: string;
  offlineStatusMessage?: string;
  pendingStatusMessage?: string;
  signedOutMessage?: string;
  pendingWrites?: ModulePendingWriteConfig;
  onActivated?: (own: SyncSession, saved: StoredAreaState) => Promise<void> | void;
  onRefreshed?: (own: SyncSession) => Promise<void> | void;
  onDisconnected?: () => void;
  onSnapshotsChanged?: (own: SyncSession) => void;
}

export interface ModuleRuntimeSnapshot {
  session: SyncSession | null;
  mode: ConnectionMode;
  statusMessage: string;
  isError: boolean;
  isPendingWrite: boolean;
  busy: boolean;
  accessing: boolean;
  preparing: boolean;
  available: boolean;
  online: boolean;
  writeProgress: string;
  version: number;
}

export interface ModuleRuntime {
  readonly area: string;
  readonly access: AccessClient;
  readonly io: WorkspaceIO;
  readonly binary: ReturnType<typeof createBinaryApi> | null;
  readonly commit: (
    path: string,
    method: "POST" | "PUT" | "PATCH" | "DELETE",
    body: Record<string, unknown>,
    success?: () => void | Promise<void>,
  ) => Promise<Record<string, unknown> | undefined> | undefined;
  readonly sendPending: () => Promise<Record<string, unknown> | undefined>;
  readonly subscribe: (listener: () => void) => () => void;
  readonly getSnapshot: () => ModuleRuntimeSnapshot;
  readonly setStatus: (message: string, isError?: boolean) => void;
  readonly setBusy: (busy: boolean) => void;
  readonly setPreparing: (preparing: boolean) => void;
  readonly refresh: (options?: { sync?: boolean }) => Promise<void>;
  readonly reconnectOnline: () => Promise<void>;
  readonly updateOptions: (next: ModuleRuntimeOptions) => void;
  readonly start: () => void;
  readonly stop: () => void;
}

function createModuleRuntime(
  store: WorkbenchStore,
  initialOpts: ModuleRuntimeOptions,
): ModuleRuntime {
  let currentOpts = initialOpts;
  let activeAccess: AccessClient | null = null;
  const listeners = new Set<() => void>();

  let restoring = true;
  let started = false;
  let runEpoch = 0;
  let statusMessage = "正在接入…";
  let isError = false;
  let unregisterHandle: (() => void) | null = null;
  let cleanupEvents: (() => void)[] = [];
  let version = 0;

  const requireAccess = (): AccessClient => {
    if (!activeAccess) throw currentOpts.failure("cancelled");
    return activeAccess;
  };

  // Thin proxy forwarding to the current start()/stop() epoch's ModuleAccessClient
  // so api/pendingWrites helpers remain safe across React StrictMode double mounts.
  const accessProxy: AccessClient = {
    restore: (options) => requireAccess().restore(options),
    save: (values, clientId, cacheOwner) =>
      requireAccess().save(values, clientId, cacheOwner),
    updateState: (change, clientId) =>
      requireAccess().updateState(change, clientId),
    load: () => requireAccess().load(),
    loadCache: (kind, own) => requireAccess().loadCache(kind, own),
    updateCache: (kind, own, isCurrent, change) =>
      requireAccess().updateCache(kind, own, isCurrent, change),
    headers: (clientId) => requireAccess().headers(clientId),
    logout: () =>
      activeAccess ? activeAccess.logout() : store.sharedAuth.logout(),
    invalidateLocal: (reason) => requireAccess().invalidateLocal(reason),
    assertAccess: () =>
      activeAccess
        ? activeAccess.assertAccess()
        : store.sharedAuth.assertAccess(),
    onBlocked: (handler) => store.sharedAuth.onBlocked(handler),
    dispose: () => {
      activeAccess?.dispose();
      activeAccess = null;
    },
  };

  let snapshot: ModuleRuntimeSnapshot = {
    session: null,
    mode: "connecting",
    statusMessage,
    isError: false,
    isPendingWrite: false,
    busy: false,
    accessing: false,
    preparing: false,
    available: false,
    online: false,
    writeProgress: "",
    version: 0,
  };

  function isEpochActive(epoch: number): boolean {
    return started && epoch === runEpoch;
  }

  function emit(): void {
    if (!started) return;
    const own = io.session;
    const pending = writeResultUnknown(io);
    const mode: ConnectionMode = own?.offline
      ? "offline"
      : restoring || io.accessing
        ? "connecting"
        : own
          ? "online"
          : "signed-out";
    const available =
      Boolean(own) &&
      !io.busy &&
      !io.accessing &&
      !io.preparing &&
      !io.pending;
    snapshot = {
      session: own,
      mode,
      statusMessage,
      isError,
      isPendingWrite: pending,
      busy: io.busy,
      accessing: io.accessing,
      preparing: io.preparing,
      available,
      online: available && !own!.offline,
      writeProgress: io.writeProgress ?? "",
      version: ++version,
    };
    for (const listener of listeners) listener();
    store.syncModule(handle);
  }

  function setStatus(message: string, error = false): void {
    statusMessage = message;
    isError = error;
    emit();
  }

  function disconnect(): void {
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.preparing = false;
    io.writeProgress = "";
    restoring = false;
    currentOpts.onDisconnected?.();
    statusMessage =
      currentOpts.signedOutMessage ?? "已退出登录，本地会话已清除。";
    isError = false;
    emit();
  }

  const io: WorkspaceIO = {
    session: null,
    pending: null,
    busy: false,
    accessing: false,
    preparing: false,
    writeProgress: "",
    lock: emit,
    disconnect,
    snapshotsChanged: (own) => {
      if (!started) return;
      currentOpts.onSnapshotsChanged?.(own);
    },
    api: async () => {
      throw currentOpts.failure("cancelled");
    },
  };

  io.api = createSyncApi(
    io,
    accessProxy,
    (code, status, data) => currentOpts.failure(code, status, data),
    disconnect,
    initialOpts.offlinePolicy ? { offline: initialOpts.offlinePolicy } : {},
  );

  const binary = initialOpts.binaryFallbackCode
    ? createBinaryApi(
        io,
        accessProxy,
        (code, status, data) => currentOpts.failure(code, status, data),
        disconnect,
        initialOpts.binaryFallbackCode,
      )
    : null;

  const pendingController = initialOpts.pendingWrites
    ? createPendingWrites(io, accessProxy, {
        failure: (code, status, data) =>
          currentOpts.failure(code, status, data),
        validReceipt: (item, result) =>
          currentOpts.pendingWrites!.validReceipt(item, result),
        canCommit: () => !io.preparing,
        confirmed: async (result, item, reload) => {
          await currentOpts.pendingWrites!.confirmed(result, item, reload);
        },
        rejected: (error, item) => {
          if (currentOpts.pendingWrites?.rejected) {
            currentOpts.pendingWrites.rejected(error, item, setStatus);
          } else {
            setStatus(error.message, true);
          }
        },
        show: (error, item) => {
          if (currentOpts.pendingWrites?.show) {
            currentOpts.pendingWrites.show(error, item, setStatus);
          } else {
            setStatus(error.message || "操作未完成。", true);
          }
        },
        disconnect,
      })
    : null;

  async function refresh({ sync = true }: { sync?: boolean } = {}): Promise<void> {
    const own = io.session;
    const epoch = runEpoch;
    if (!started || !own || io.busy || io.accessing || io.preparing || io.pending) {
      return;
    }
    io.busy = true;
    emit();
    try {
      if (sync) io.refreshCache?.();
      if (isEpochActive(epoch) && own === io.session && currentOpts.onRefreshed) {
        await currentOpts.onRefreshed(own);
      }
    } finally {
      if (isEpochActive(epoch) && own === io.session) {
        io.busy = false;
        emit();
      }
    }
  }
  io.refresh = refresh;

  async function activate(
    saved: StoredAreaState,
    epoch: number,
  ): Promise<void> {
    if (!isEpochActive(epoch)) return;
    const opts = currentOpts;
    opts.onDisconnected?.();
    const own = await activateModule(
      io,
      accessProxy,
      saved,
      opts.scope,
      opts.schema,
      (code, status, data) => currentOpts.failure(code, status, data),
    );
    if (!isEpochActive(epoch) || own !== io.session) return;
    if (saved.pending) {
      io.pending = { ...saved.pending, own, durable: true };
    }
    if (opts.onActivated) {
      await opts.onActivated(own, saved);
    }
    if (!isEpochActive(epoch) || own !== io.session) return;
    isError = false;
    statusMessage = own.offline
      ? (opts.offlineStatusMessage ??
        "当前显示离线副本，恢复联网后可核对会话并查看最新数据。")
      : io.pending
        ? (opts.pendingStatusMessage ?? "上次请求结果未知，请原样重试。")
        : (opts.onlineStatusMessage ?? "已连接，可搜索或打开任意模块。");
    emit();
  }

  async function runAccess(
    action: (epoch: number) => Promise<void>,
    { connecting = false, silentUnauthorized = false } = {},
  ): Promise<void> {
    const epoch = runEpoch;
    if (!isEpochActive(epoch) || io.accessing || io.busy) return;
    io.accessing = true;
    emit();
    try {
      await action(epoch);
    } catch (error) {
      if (!isEpochActive(epoch)) return;
      const hubError = error as HubError;
      if (hubError.code === "cancelled") return;
      const invalid =
        hubError.status === 401 ||
        hubError.code === "sync_generation_mismatch" ||
        hubError.code === "sync_protocol_upgrade_required";
      if (invalid) {
        io.beforeLogout?.();
        try {
          await accessProxy.invalidateLocal(hubError.code);
        } finally {
          if (isEpochActive(epoch)) disconnect();
        }
      } else if (connecting) {
        disconnect();
      }
      if (isEpochActive(epoch) && (!silentUnauthorized || hubError.status !== 401)) {
        const message =
          hubError.message ||
          (error instanceof Error ? error.message : "无法接入当前模块。");
        setStatus(message, true);
        store.notify("error", "连接异常", message);
      }
    } finally {
      if (isEpochActive(epoch)) {
        io.accessing = false;
        emit();
      }
    }
  }

  async function reconnectOnline(): Promise<void> {
    await runAccess(async (epoch) => {
      const saved = await accessProxy.restore({ allowOffline: false });
      if (!isEpochActive(epoch)) return;
      await activate(saved, epoch);
      if (isEpochActive(epoch)) {
        store.notify("success", "已重新联机", "会话已与服务端核对完成。");
      }
    });
  }

  const handle: ActiveModuleHandle = {
    area: initialOpts.area,
    io,
    access: accessProxy,
    getState: () => ({
      area: initialOpts.area,
      mode: snapshot.mode,
      statusMessage: snapshot.statusMessage,
      isError: snapshot.isError,
      isPendingWrite: snapshot.isPendingWrite,
      busy: snapshot.busy || snapshot.preparing || snapshot.accessing,
      session: snapshot.session,
    }),
    refresh: () => refresh({ sync: true }),
    reconnectOnline,
    beforeLogout: () => {
      io.beforeLogout?.();
    },
    onAuthInvalidated: () => {
      if (started) disconnect();
    },
  };

  function start(): void {
    if (started) return;
    started = true;
    const epoch = ++runEpoch;
    restoring = true;
    io.accessing = false;
    io.busy = false;
    io.preparing = false;
    io.writeProgress = "";
    statusMessage = "正在接入…";
    isError = false;
    activeAccess = createModuleAccess(initialOpts.area, store.sharedAuth);
    unregisterHandle = store.registerModule(handle);

    const onOfflineChange = () => {
      if (isEpochActive(epoch)) emit();
    };
    const onOnline = () => {
      if (isEpochActive(epoch) && io.session?.offline) void reconnectOnline();
    };
    const onBrowserOffline = () => {
      if (isEpochActive(epoch)) emit();
    };
    window.addEventListener("personal-hub-offline-change", onOfflineChange);
    window.addEventListener("online", onOnline);
    window.addEventListener("offline", onBrowserOffline);
    cleanupEvents = [
      () =>
        window.removeEventListener(
          "personal-hub-offline-change",
          onOfflineChange,
        ),
      () => window.removeEventListener("online", onOnline),
      () => window.removeEventListener("offline", onBrowserOffline),
    ];

    restoring = false;
    void runAccess(
      async (currentEpoch) => {
        const saved = await accessProxy.restore();
        if (!isEpochActive(currentEpoch)) return;
        await activate(saved, currentEpoch);
      },
      {
        connecting: true,
        silentUnauthorized: true,
      },
    );
  }

  function stop(): void {
    if (!started) return;
    started = false;
    runEpoch++;
    for (const fn of cleanupEvents) fn();
    cleanupEvents = [];
    unregisterHandle?.();
    unregisterHandle = null;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.accessing = false;
    io.preparing = false;
    io.writeProgress = "";
    const oldAccess = activeAccess;
    activeAccess = null;
    oldAccess?.dispose();
  }

  return {
    area: initialOpts.area,
    access: accessProxy,
    io,
    binary,
    commit: (path, method, body, success) =>
      pendingController?.commit(path, method, body, success),
    sendPending: async () => pendingController?.sendPending(),
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    getSnapshot: () => snapshot,
    setStatus,
    setBusy: (busy: boolean) => {
      io.busy = busy;
      emit();
    },
    setPreparing: (preparing: boolean) => {
      io.preparing = preparing;
      emit();
    },
    refresh,
    reconnectOnline,
    updateOptions: (next: ModuleRuntimeOptions) => {
      currentOpts = next;
    },
    start,
    stop,
  };
}

export function useModuleRuntime(options: ModuleRuntimeOptions): {
  runtime: ModuleRuntime;
  state: ModuleRuntimeSnapshot;
} {
  const { store } = useHub();
  const [runtime] = useState(() => createModuleRuntime(store, options));
  const state = useSyncExternalStore(
    runtime.subscribe,
    runtime.getSnapshot,
    runtime.getSnapshot,
  );

  useEffect(() => {
    runtime.updateOptions(options);
  });

  useEffect(() => {
    runtime.start();
    return () => {
      runtime.stop();
    };
  }, [runtime]);

  return { runtime, state };
}
