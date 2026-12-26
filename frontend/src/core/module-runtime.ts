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
  SyncChange,
  SyncSession,
  WorkspaceIO,
  WriteSettlementStage,
} from "./types";
import type { ActiveModuleHandle, WorkbenchStore } from "./workbench-store";

export interface ModulePendingWriteConfig {
  validReceipt: (
    item: PendingWriteItem,
    result: Record<string, unknown>,
  ) => Promise<boolean> | boolean;
  confirmed?: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
    reload: () => Promise<void> | void,
  ) => Promise<void> | void;
  onReceipt?: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
  ) => void;
  refreshAfterWrite?: (
    own: SyncSession,
    result: Record<string, unknown>,
    item: PendingWriteItem,
  ) => Promise<void>;
  onSettled?: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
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
  beforeLogout?: () => void;
  onSnapshotsChanged?: (own: SyncSession) => void;
  onChangesApplied?: (changes: SyncChange[], own: SyncSession) => void;
}

export interface ModuleRuntimeSnapshot {
  session: SyncSession | null;
  mode: ConnectionMode;
  statusMessage: string;
  isError: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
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
  readonly retrySettlement: () => Promise<void>;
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
  let settlementErrorText: string | null = null;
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
    settlementStage: null,
    settlementError: null,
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
    const settlementStage: WriteSettlementStage | null = io.pending?.result
      ? "receipt"
      : (io.completion?.stage ?? null);
    const settlementError = io.pending?.result
      ? settlementErrorText
      : (io.completion?.errorMessage ?? null);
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
      !io.pending &&
      !io.completion;
    snapshot = {
      session: own,
      mode,
      statusMessage,
      isError,
      isPendingWrite: pending,
      settlementStage,
      settlementError,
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
    io.completion = null;
    settlementErrorText = null;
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
    completion: null,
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
    changesApplied: (changes) => {
      if (!started || !io.session) return;
      currentOpts.onChangesApplied?.(changes, io.session);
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

  async function runSettlement(): Promise<Record<string, unknown> | undefined> {
    const completion = io.completion;
    const own = io.session;
    if (!completion || !own || own !== completion.item.own) return undefined;
    const { result, item } = completion;
    if (!completion.receiptApplied) {
      completion.receiptApplied = true;
      currentOpts.pendingWrites?.onReceipt?.(result, item);
    }
    try {
      if (completion.stage === "sync") {
        if (own.offline) {
          throw currentOpts.failure("offline_unavailable");
        }
        io.writeProgress = "正在同步";
        emit();
        await io.sync?.();
        if (own !== io.session) return result;
        if (own.offline) {
          throw currentOpts.failure("network");
        }
        completion.stage = "views";
        completion.errorMessage = undefined;
        emit();
      }
      if (completion.stage === "views") {
        if (own.offline) {
          throw currentOpts.failure("offline_unavailable");
        }
        io.writeProgress = "正在刷新当前视图";
        emit();
        await currentOpts.pendingWrites?.refreshAfterWrite?.(own, result, item);
        if (own !== io.session) return result;
      }
      io.completion = null;
      settlementErrorText = null;
      io.busy = false;
      io.writeProgress = "";
      emit();
      await currentOpts.pendingWrites?.onSettled?.(result, item);
      return result;
    } catch (error) {
      if (own !== io.session) return result;
      const hubError = error as HubError;
      const stageLabel =
        completion.stage === "sync" ? "同步本机副本失败" : "视图刷新失败";
      const detail =
        hubError.message ||
        (error instanceof Error ? error.message : "请重试。");
      const message = `已保存到服务器。${stageLabel}：${detail}`;
      completion.errorMessage = message;
      settlementErrorText = message;
      setStatus(message, true);
      if (currentOpts.pendingWrites?.show) {
        currentOpts.pendingWrites.show(hubError, item, setStatus);
      }
      return result;
    }
  }

  const useTwoPhaseSettlement = Boolean(
    initialOpts.pendingWrites?.refreshAfterWrite,
  );

  const pendingController = initialOpts.pendingWrites
    ? createPendingWrites(io, accessProxy, {
        failure: (code, status, data) =>
          currentOpts.failure(code, status, data),
        validReceipt: (item, result) =>
          currentOpts.pendingWrites!.validReceipt(item, result),
        canCommit: () => !io.preparing && !io.completion,
        confirmed: async (result, item, reload) => {
          await currentOpts.pendingWrites?.confirmed?.(result, item, reload);
        },
        settle: useTwoPhaseSettlement
          ? async (result, item) => {
              io.completion = {
                result,
                item,
                stage: "sync",
                receiptApplied: false,
              };
              settlementErrorText = null;
              emit();
              await runSettlement();
            }
          : undefined,
        rejected: (error, item) => {
          if (currentOpts.pendingWrites?.rejected) {
            currentOpts.pendingWrites.rejected(error, item, setStatus);
          } else {
            setStatus(error.message, true);
          }
        },
        show: (error, item) => {
          if (item?.result) {
            const detail =
              error.message || "本地存储写入失败。";
            const message = `已保存到服务器。本机回执记录更新失败：${detail}`;
            settlementErrorText = message;
            setStatus(message, true);
          }
          if (currentOpts.pendingWrites?.show) {
            currentOpts.pendingWrites.show(error, item, setStatus);
          } else if (!item?.result) {
            setStatus(error.message || "操作未完成。", true);
          }
        },
        disconnect,
      })
    : null;

  async function refresh({ sync = true }: { sync?: boolean } = {}): Promise<void> {
    const own = io.session;
    const epoch = runEpoch;
    if (
      !started ||
      !own ||
      io.busy ||
      io.accessing ||
      io.preparing ||
      io.pending ||
      io.completion
    ) {
      return;
    }
    io.busy = true;
    emit();
    try {
      if (sync) {
        if (io.refreshCache) {
          io.refreshCache();
        } else if (io.sync) {
          try {
            await io.sync();
          } catch (error) {
            if (
              !isEpochActive(epoch) ||
              own !== io.session ||
              !own.offline ||
              (error as Partial<HubError> | null)?.code !== "network"
            ) {
              throw error;
            }
          }
        }
      }
      if (isEpochActive(epoch) && own === io.session && currentOpts.onRefreshed) {
        await currentOpts.onRefreshed(own);
      }
    } catch (error) {
      if (isEpochActive(epoch) && own === io.session) {
        const hubError = error as Partial<HubError> | null;
        if (hubError?.code !== "cancelled") {
          const message =
            error instanceof Error ? error.message : "刷新失败，请稍后重试。";
          setStatus(message, true);
          store.notify("error", "刷新失败", message);
        }
      }
    } finally {
      if (isEpochActive(epoch) && own === io.session) {
        io.busy = false;
        emit();
      }
    }
  }
  io.refresh = refresh;

  async function retrySettlement(): Promise<void> {
    if (!started || !io.session || io.busy || io.accessing) return;
    if (!io.completion && !io.pending?.result) {
      await refresh({ sync: true });
      return;
    }
    if (io.session.offline) {
      await reconnectOnline();
    }
    if (!started || !io.session || io.session.offline || io.busy || io.accessing) {
      return;
    }
    // Receipt was already confirmed by server: NEVER re-send HTTP mutation here.
    if (io.pending?.result) {
      await pendingController?.sendPending();
      return;
    }
    const completion = io.completion;
    const own = io.session;
    const epoch = runEpoch;
    if (!completion) return;
    io.busy = true;
    setStatus("已保存到服务器，正在更新页面。", false);
    try {
      await runSettlement();
    } finally {
      if (isEpochActive(epoch) && own === io.session) {
        io.busy = false;
        io.writeProgress = "";
        emit();
      }
    }
  }

  async function activate(
    saved: StoredAreaState,
    epoch: number,
  ): Promise<void> {
    if (!isEpochActive(epoch)) return;
    const opts = currentOpts;
    const previous = io.session;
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
    const sameContext =
      previous?.clientId === own.clientId &&
      previous?.generation === own.generation;
    const retainedReceipt = sameContext ? io.pending?.result : undefined;
    if (saved.pending) {
      io.pending = {
        ...saved.pending,
        own,
        durable: true,
        ...(retainedReceipt ? { result: retainedReceipt } : {}),
      };
    }
    if (!sameContext) {
      io.completion = null;
      settlementErrorText = null;
    } else if (io.completion) {
      io.completion = {
        ...io.completion,
        item: { ...io.completion.item, own },
      };
    }
    if (opts.onActivated && !io.pending && !io.completion) {
      await opts.onActivated(own, saved);
    }
    if (!isEpochActive(epoch) || own !== io.session) return;
    isError = Boolean(io.completion || io.pending?.result);
    statusMessage = own.offline
      ? (opts.offlineStatusMessage ??
        "当前显示离线副本，恢复联网后可核对会话并查看最新数据。")
      : io.pending?.result
        ? (settlementErrorText ?? "已保存到服务器，请重试更新本机回执。")
        : io.completion
          ? (io.completion.errorMessage ?? "已保存到服务器，请完成刷新。")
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
      currentOpts.beforeLogout?.();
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
    io.completion = null;
    settlementErrorText = null;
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
    io.completion = null;
    settlementErrorText = null;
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
    retrySettlement,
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
