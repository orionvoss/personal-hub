import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import type { SharedAuthClient } from "./storage";
import type { ToastTone } from "./types";
import {
  WorkbenchStore,
  type ActiveModuleHandle,
  type WorkbenchSnapshot,
} from "./workbench-store";

interface HubContextValue extends WorkbenchSnapshot {
  store: WorkbenchStore;
  sharedAuth: SharedAuthClient;
  getActiveModule: () => ActiveModuleHandle | null;
  updateTimeZone: (zone: string) => Promise<void>;
  triggerRefresh: () => void;
  reconnectOnline: () => Promise<void>;
  logout: () => Promise<void>;
  applyShellUpdate: () => void;
  notify: (tone: ToastTone, title: string, description?: string) => void;
  dismissToast: (id: number) => void;
}

const HubContext = createContext<HubContextValue | null>(null);

export function HubProvider({ children }: { children: ReactNode }) {
  const [store] = useState(() => new WorkbenchStore());
  const snapshot = useSyncExternalStore(
    store.subscribe,
    store.getSnapshot,
    store.getSnapshot,
  );

  useEffect(() => {
    store.start();
    return () => store.stop();
  }, [store]);

  const value = useMemo<HubContextValue>(
    () => ({
      ...snapshot,
      store,
      sharedAuth: store.sharedAuth,
      getActiveModule: store.getActiveModule,
      updateTimeZone: store.updateTimeZone,
      triggerRefresh: store.triggerRefresh,
      reconnectOnline: store.reconnectOnline,
      logout: store.logout,
      applyShellUpdate: store.applyShellUpdate,
      notify: store.notify,
      dismissToast: store.dismissToast,
    }),
    [snapshot, store],
  );

  return <HubContext.Provider value={value}>{children}</HubContext.Provider>;
}

export function useHub(): HubContextValue {
  const ctx = useContext(HubContext);
  if (!ctx) throw new Error("useHub must be used within HubProvider");
  return ctx;
}
