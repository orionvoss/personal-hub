import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { HubStore, type HubSnapshot } from "./store";
import type { AccessClient } from "./storage";
import type { ToastTone, WorkspaceIO } from "./types";

interface HubContextValue extends HubSnapshot {
  io: WorkspaceIO;
  access: AccessClient;
  setBusy: (busy: boolean) => void;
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
  const [store] = useState(() => new HubStore());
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
      io: store.io,
      access: store.access,
      setBusy: store.setBusy,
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
