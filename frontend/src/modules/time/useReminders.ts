import { useCallback, useEffect, useRef, useState } from "react";
import type { SyncSession, TodoOccurrence, WorkspaceIO } from "@/core/types";
import type { TimeDisplay } from "./dates";
import type {
  CalendarEventItem,
  ReminderItem,
  ReminderSettings,
  ReminderSource,
  ResolveTimeResponse,
} from "./types";

const SETTINGS_KEY = "personal-hub.time.reminders.v1";
const SEEN_KEY = "personal-hub.time.reminders.seen.v1";
const LOCK_NAME = "personal-hub.time.reminders.claim.v1";
const CATCH_UP_MS = 5 * 60_000;

export function parseReminderOffsets(value: string): number[] {
  const parts = value.split(/[,，]/).map((part) => part.trim());
  if (
    !parts.length ||
    parts.length > 3 ||
    parts.some((part) => !/^\d{1,5}$/.test(part))
  ) {
    throw new Error(
      "请填写 1–3 个提前分钟，用逗号分隔；每项为 0–10080 的整数。",
    );
  }
  const offsets = [...new Set(parts.map(Number))].sort((a, b) => b - a);
  if (offsets.length !== parts.length || offsets.some((v) => v > 10080)) {
    throw new Error("提前分钟不能重复，且每项须在 0–10080 之间。");
  }
  return offsets;
}

function readSettings(): ReminderSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    const saved = raw ? (JSON.parse(raw) as unknown) : null;
    if (
      saved &&
      typeof saved === "object" &&
      (saved as { version?: number }).version === 1 &&
      typeof (saved as { enabled?: unknown }).enabled === "boolean" &&
      Array.isArray((saved as { offsets?: unknown }).offsets)
    ) {
      const s = saved as { enabled: boolean; offsets: number[] };
      return {
        enabled: s.enabled,
        offsets: parseReminderOffsets(s.offsets.join(",")),
      };
    }
  } catch {
    // A corrupt or unavailable preference never enables notifications.
  }
  return { enabled: false, offsets: [5, 0] };
}

type RawProjectionItem = {
  identity: (string | number)[];
  at: number;
  kind: string;
  title: string;
  zone: string;
  event?: CalendarEventItem;
  todoId?: string;
  occurrence?: TodoOccurrence;
};

export function dueReminders(
  items: RawProjectionItem[],
  offsets: number[],
  after: number,
  now: number,
): ReminderItem[] {
  const lower = Math.max(after, now - CATCH_UP_MS);
  return items
    .flatMap((item) =>
      offsets.map((lead) => ({
        ...item,
        lead,
        due: item.at - lead * 60_000,
        key: JSON.stringify([item.identity, item.at, lead]),
      })),
    )
    .filter((item) => item.due > lower && item.due <= now)
    .sort((a, b) => a.due - b.due || a.key.localeCompare(b.key));
}

function readPermission(): NotificationPermission | "unsupported" {
  return typeof window !== "undefined" && "Notification" in window
    ? Notification.permission
    : "unsupported";
}

export function useReminders({
  io,
  time,
  onRevealReminders,
}: {
  io: WorkspaceIO;
  time: TimeDisplay;
  onRevealReminders: () => void;
}) {
  const [settings, setSettings] = useState<ReminderSettings>(() =>
    readSettings(),
  );
  const [displayed, setDisplayed] = useState<ReminderItem[]>([]);
  const [permission, setPermission] = useState<
    NotificationPermission | "unsupported"
  >(() => readPermission());
  const [announcement, setAnnouncement] = useState("");
  const [dataWarning, setDataWarning] = useState("");
  const [persistenceWarning, setPersistenceWarning] = useState("");
  const [sourceInfo, setSourceInfo] = useState<{
    start: string;
    end: string;
    zone: string;
  } | null>(null);

  const settingsRef = useRef(settings);
  const sourceRef = useRef<ReminderSource | null>(null);
  const sourceSessionRef = useRef<SyncSession | null>(null);
  const revisionRef = useRef(0);
  const lastCheckRef = useRef(0);
  const scanningRef = useRef(false);
  const dateCacheRef = useRef(new Map<string, number | null>());
  const memorySeenRef = useRef(new Map<string, number>());
  const notificationsRef = useRef(new Set<Notification>());

  useEffect(() => {
    settingsRef.current = settings;
    if (lastCheckRef.current === 0) lastCheckRef.current = Date.now();
  }, [settings]);

  const atNine = useCallback(
    async (date: string, zone: string, own: SyncSession) => {
      const key = `${date}|${zone}`;
      if (!dateCacheRef.current.has(key)) {
        const result = await io.api<ResolveTimeResponse>(
          "/calendar/resolve-time",
          "POST",
          { local: `${date}T09:00:00`, time_zone: zone },
        );
        if (own !== io.session) return null;
        const single = result.candidates[0];
        dateCacheRef.current.set(
          key,
          result.candidates.length === 1 && single
            ? Date.parse(single.instant)
            : null,
        );
      }
      return dateCacheRef.current.get(key) ?? null;
    },
    [io],
  );

  const claim = useCallback(
    async (
      due: ReminderItem[],
      own: SyncSession,
      ownRevision: number,
      now: number,
    ): Promise<ReminderItem[] | null> => {
      const run = (): ReminderItem[] => {
        if (
          !settingsRef.current.enabled ||
          own !== io.session ||
          ownRevision !== revisionRef.current
        ) {
          return [];
        }
        let seen: [string, number][] = [];
        try {
          const raw = localStorage.getItem(SEEN_KEY);
          const saved = raw ? (JSON.parse(raw) as unknown) : null;
          if (Array.isArray(saved)) {
            seen = saved.filter(
              (row): row is [string, number] =>
                Array.isArray(row) &&
                typeof row[0] === "string" &&
                Number.isFinite(row[1]) &&
                row[1] > now - 2 * 86_400_000,
            );
          }
        } catch {
          // In-page map remains effective when storage is unavailable.
        }
        const stored = new Map<string, number>(seen);
        const fresh: ReminderItem[] = [];
        for (const item of due) {
          const key = `${own.generation}|${item.key}`;
          if (stored.has(key) || memorySeenRef.current.has(key)) continue;
          fresh.push(item);
          stored.set(key, now);
          memorySeenRef.current.set(key, now);
        }
        try {
          localStorage.setItem(
            SEEN_KEY,
            JSON.stringify([...stored].slice(-5000)),
          );
        } catch {
          setPersistenceWarning("浏览器存储不可用，只能在本页去重");
        }
        for (const [key, at] of memorySeenRef.current) {
          if (at <= now - 2 * 86_400_000) memorySeenRef.current.delete(key);
        }
        while (memorySeenRef.current.size > 5000) {
          const first = memorySeenRef.current.keys().next().value;
          if (first !== undefined) memorySeenRef.current.delete(first);
          else break;
        }
        return fresh;
      };
      return navigator.locks
        ? navigator.locks.request(LOCK_NAME, { ifAvailable: true }, (lock) =>
            lock ? run() : null,
          )
        : run();
    },
    [io],
  );

  const show = useCallback(
    (items: ReminderItem[]) => {
      if (!items.length) return;
      setDisplayed((prev) => [...items.slice().reverse(), ...prev].slice(0, 50));
      setAnnouncement(`收到 ${items.length} 条日程提醒，可在提醒列表查看。`);
      if (readPermission() !== "granted") return;
      try {
        const first = items[0];
        const notification = new Notification("Personal Hub · 日程提醒", {
          body:
            items.length === 1 && first
              ? `${first.kind}：${first.title}`
              : `${items.length} 项日程提醒，请回到日程页查看。`,
          tag: "personal-hub-schedule",
          silent: false,
        });
        notificationsRef.current.add(notification);
        notification.onclose = () => notificationsRef.current.delete(notification);
        notification.onclick = () => {
          if (io.session) {
            window.focus();
            onRevealReminders();
          }
          notification.close();
        };
      } catch {
        setDataWarning("系统通知未能显示，已保留页内提醒");
      }
    },
    [io, onRevealReminders],
  );

  const tick = useCallback(async () => {
    const source = sourceRef.current;
    const currentSettings = settingsRef.current;
    if (
      scanningRef.current ||
      !currentSettings.enabled ||
      !io.session ||
      !source ||
      sourceSessionRef.current !== io.session
    ) {
      return;
    }
    const now = Date.now();
    const own = io.session;
    const ownRevision = revisionRef.current;
    scanningRef.current = true;
    try {
      const zone = source.zone;
      const earliest = time.parts(
        new Date(now - CATCH_UP_MS).toISOString(),
        zone,
      ).date;
      const latest = time.parts(
        new Date(now + Math.max(...currentSettings.offsets) * 60_000).toISOString(),
        zone,
      ).date;
      const items: RawProjectionItem[] = [];
      const add = (
        identity: (string | number)[],
        at: number,
        kind: string,
        title: string,
        target: Pick<RawProjectionItem, "event" | "todoId" | "occurrence">,
      ) => {
        if (Number.isFinite(at)) {
          items.push({ identity, at, kind, title, zone, ...target });
        }
      };
      const dateItem = async (
        date: string,
        identity: (string | number)[],
        kind: string,
        title: string,
        target: Pick<RawProjectionItem, "event" | "todoId" | "occurrence">,
      ) => {
        if (date < earliest || date > latest) return;
        try {
          const at = await atNine(date, zone, own);
          if (at !== null) {
            add(identity, at, kind, title, target);
          } else {
            setDataWarning("个别日期的当地 09:00 存在歧义，未为其推测提醒时间");
          }
        } catch (error) {
          if (own !== io.session) return;
          const code = (error as { code?: string })?.code;
          if (code === "nonexistent_local_time") {
            dateCacheRef.current.set(`${date}|${zone}`, null);
            setDataWarning("个别日期的当地 09:00 不存在，已跳过该提醒");
          } else {
            throw error;
          }
        }
      };

      for (const event of source.events) {
        const t = event.data.time;
        const identity = ["event", event.id];
        if (t.type === "all_day") {
          await dateItem(t.start_date, identity, "全天事件", event.data.title, {
            event,
          });
        } else if (t.type === "date") {
          await dateItem(t.date, identity, "关键节点", event.data.title, {
            event,
          });
        } else if (t.type === "instant") {
          add(identity, Date.parse(t.at), "关键节点", event.data.title, {
            event,
          });
        } else {
          add(identity, Date.parse(t.start_at), "事件开始", event.data.title, {
            event,
          });
        }
      }
      for (const todo of source.plans) {
        if (todo.completed || todo.skipped) continue;
        const plan = todo.execution_plan ?? todo.plan;
        if (!plan) continue;
        if (plan.date) {
          await dateItem(
            plan.date,
            ["todo-plan", todo.id, plan.date],
            "全天任务",
            todo.title,
            { todoId: todo.id },
          );
        } else if (plan.start_at && plan.end_at) {
          add(
            ["todo-plan", todo.id, plan.start_at, plan.end_at],
            Date.parse(plan.start_at),
            "任务计划",
            todo.title,
            { todoId: todo.id },
          );
        }
      }
      for (const todo of source.deadlines) {
        if (todo.completed || todo.skipped || !todo.deadline) continue;
        const d = todo.deadline;
        const identity = ["todo-deadline", todo.id];
        if (d.type === "date") {
          await dateItem(
            d.date,
            identity,
            "任务截止（当日 09:00 提醒）",
            todo.title,
            { todoId: todo.id },
          );
        } else {
          add(identity, Date.parse(d.at), "任务截止", todo.title, {
            todoId: todo.id,
          });
        }
      }
      for (const item of source.occurrences) {
        await dateItem(
          item.nominal_date,
          ["todo-deadline", item.todo_id],
          "重复待办（当日 09:00 提醒）",
          item.title,
          { occurrence: item },
        );
      }

      if (
        own !== io.session ||
        ownRevision !== revisionRef.current ||
        !settingsRef.current.enabled
      ) {
        return;
      }
      const due = dueReminders(
        items,
        settingsRef.current.offsets,
        lastCheckRef.current,
        now,
      );
      const fresh = await claim(due, own, ownRevision, now);
      if (fresh === null) return;
      if (
        own !== io.session ||
        ownRevision !== revisionRef.current ||
        !settingsRef.current.enabled
      ) {
        return;
      }
      lastCheckRef.current = now;
      show(fresh);
    } catch {
      if (own === io.session && ownRevision === revisionRef.current) {
        setDataWarning("提醒数据暂不可用；恢复后仅补查最近 5 分钟");
      }
    } finally {
      scanningRef.current = false;
    }
  }, [io, time, atNine, claim, show]);

  const persistSettings = useCallback((next: ReminderSettings) => {
    settingsRef.current = next;
    setSettings(next);
    lastCheckRef.current = Date.now();
    revisionRef.current++;
    try {
      localStorage.setItem(SETTINGS_KEY, JSON.stringify({ version: 1, ...next }));
      setPersistenceWarning("");
    } catch {
      setPersistenceWarning("浏览器存储不可用，设置仅在本页有效");
    }
  }, []);

  const toggleEnabled = useCallback(() => {
    const next = { ...settingsRef.current, enabled: !settingsRef.current.enabled };
    persistSettings(next);
    void tick();
  }, [persistSettings, tick]);

  const saveOffsets = useCallback(
    (rawInput: string) => {
      const offsets = parseReminderOffsets(rawInput);
      const next = { ...settingsRef.current, offsets };
      persistSettings(next);
      void tick();
      return offsets;
    },
    [persistSettings, tick],
  );

  const requestPermission = useCallback(async () => {
    if (typeof window === "undefined" || !("Notification" in window)) return;
    try {
      const result = await Notification.requestPermission();
      setPermission(result);
    } catch {
      setDataWarning("无法申请系统通知权限，页内提醒仍可使用");
    }
  }, []);

  const clearDisplayed = useCallback(() => {
    setDisplayed([]);
    setAnnouncement("已清除本页显示的提醒，去重记录保留。");
  }, []);

  const updateSource = useCallback(
    (next: ReminderSource | null) => {
      if (next && sourceSessionRef.current !== io.session) {
        lastCheckRef.current = Date.now();
      }
      const prev = sourceRef.current;
      if (
        next?.zone !== prev?.zone ||
        next?.start !== prev?.start ||
        next?.end !== prev?.end
      ) {
        dateCacheRef.current.clear();
      }
      sourceRef.current = next;
      if (next) {
        sourceSessionRef.current = io.session;
        setSourceInfo({ start: next.start, end: next.end, zone: next.zone });
      } else {
        setSourceInfo(null);
      }
      revisionRef.current++;
      setDataWarning("");
      void tick();
    },
    [io, tick],
  );

  const reset = useCallback(() => {
    sourceRef.current = null;
    sourceSessionRef.current = null;
    revisionRef.current++;
    lastCheckRef.current = Date.now();
    dateCacheRef.current.clear();
    for (const notification of notificationsRef.current) {
      notification.close();
    }
    notificationsRef.current.clear();
    setSourceInfo(null);
    setDisplayed([]);
    setDataWarning("");
    setAnnouncement("");
  }, []);

  useEffect(() => {
    const notifications = notificationsRef.current;
    const revision = revisionRef;
    return () => {
      revision.current++;
      for (const notification of notifications) notification.close();
      notifications.clear();
    };
  }, []);

  useEffect(() => {
    const onVisibility = () => {
      if (document.visibilityState === "visible") void tick();
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key !== SETTINGS_KEY) return;
      const next = readSettings();
      settingsRef.current = next;
      setSettings(next);
      lastCheckRef.current = Date.now();
      revisionRef.current++;
      void tick();
    };
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("storage", onStorage);
    const timer = window.setInterval(() => {
      void tick();
    }, 15_000);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("storage", onStorage);
      window.clearInterval(timer);
    };
  }, [tick]);

  return {
    settings,
    enabled: settings.enabled,
    displayed,
    permission,
    announcement,
    dataWarning,
    persistenceWarning,
    sourceInfo,
    toggleEnabled,
    saveOffsets,
    requestPermission,
    clearDisplayed,
    updateSource,
    reset,
  };
}
