import { useLayoutEffect, useRef, useState } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { useModuleRuntime } from "@/core/module-runtime";
import { failure, createProbeApi } from "@/modules/probe/api";
import { ProbeLayout } from "@/modules/probe/ProbeLayout";
import { mountMonitor } from "@/modules/probe/monitor.js";
import "@/modules/probe/probe.css";

interface Confirmation {
  title: string;
  description: string;
  resolve: (accepted: boolean) => void;
}

export default function ProbePage() {
  const host = useRef<HTMLDivElement>(null);
  const monitor = useRef<ReturnType<typeof mountMonitor> | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const { runtime, state } = useModuleRuntime({
    area: "probe",
    scope: null,
    schema: null,
    failure,
    onlineStatusMessage: "已连接探针。",
    onRefreshed: () => monitor.current?.refresh(),
    onDisconnected: () => monitor.current?.dispose(),
    beforeLogout: () => monitor.current?.dispose(),
  });

  const session = state.session;
  useLayoutEffect(() => {
    if (!session || session.offline || !host.current) return;
    const current = mountMonitor(host.current, session, createProbeApi(runtime, session),
      (title: string, description: string, signal: AbortSignal) =>
        new Promise<boolean>((resolve) => {
          const finish = (accepted: boolean) => {
            signal.removeEventListener("abort", cancel);
            setConfirmation(null);
            resolve(accepted);
          };
          const cancel = () => finish(false);
          signal.addEventListener("abort", cancel, { once: true });
          setConfirmation({ title, description, resolve: finish });
        }),
    );
    monitor.current = current;
    return () => {
      current.dispose();
      monitor.current = null;
    };
  }, [runtime, session]);

  if (!session) {
    return state.mode === "connecting"
      ? <p className="text-sm text-ink-secondary">正在连接探针…</p>
      : null;
  }
  if (session.offline) {
    return <p className="text-sm text-ink-secondary">当前离线，探针需要在线连接才能读取实时数据。</p>;
  }
  return (
    <>
      <div ref={host} className="probe-monitor">
        <ProbeLayout />
      </div>
      {confirmation && (
        <AlertDialog open destructive title={confirmation.title}
          description={confirmation.description} confirmLabel={confirmation.title}
          onOpenChange={(open) => { if (!open) confirmation.resolve(false); }}
          onConfirm={() => confirmation.resolve(true)}
        />
      )}
    </>
  );
}
