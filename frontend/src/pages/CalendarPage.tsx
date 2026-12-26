import {
  Bell,
  CalendarDays,
  FolderKanban,
  ListTodo,
  RotateCw,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useRouter } from "@/app/router";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { StatusBanner } from "@/components/ui/toast";
import { useHub } from "@/core/hub-context";
import { useModuleRuntime } from "@/core/module-runtime";
import type {
  HubError,
  SyncSession,
  Todo,
  TodoListResponse,
  TodoOccurrence,
} from "@/core/types";
import { CalendarTab } from "@/modules/time/CalendarTab";
import {
  calendarRange,
  createTimeDisplay,
  readRememberedCalendarTab,
  readRememberedProjectId,
  readTimeDisplay,
  saveTimeDisplay,
  writeRememberedCalendarTab,
  writeRememberedProjectId,
} from "@/modules/time/dates";
import {
  createInitialEventDraft,
  EventEditorDialog,
} from "@/modules/time/EventEditorDialog";
import { EventSeriesDialog } from "@/modules/time/EventSeriesDialog";
import { ProjectEditorDialog } from "@/modules/time/ProjectEditorDialog";
import { ProjectsTab } from "@/modules/time/ProjectsTab";
import { syncWeeklyAnchorDate } from "@/modules/time/recurrence";
import { RemindersTab } from "@/modules/time/RemindersTab";
import {
  createInitialTodoDraft,
  TodoEditorDialog,
} from "@/modules/time/TodoEditorDialog";
import { TodoOccurrenceDialog } from "@/modules/time/TodoOccurrenceDialog";
import { TodoSeriesDialog } from "@/modules/time/TodoSeriesDialog";
import { TodosTab } from "@/modules/time/TodosTab";
import type {
  CalendarCategory,
  CalendarEventItem,
  CalendarEventsResponse,
  CalendarReference,
  CalendarTabKey,
  CalendarViewMode,
  EventDetailResponse,
  EventDraftState,
  EventSeriesDetailResponse,
  ProjectData,
  ProjectDetailResponse,
  ProjectsListResponse,
  ProjectSnapshot,
  TimeDisplayPreferences,
  TodoBackStackEntry,
  TodoDetailResponse,
  TodoDraftState,
  TodoDueFilter,
  TodoPlanFilter,
  TodoPlanProjection,
  TodoStatusFilter,
} from "@/modules/time/types";
import { useReminders } from "@/modules/time/useReminders";
import {
  isValidCalendarDate,
  safeInteger,
  timeErrorMessage,
  timeFailure,
  timeOffline,
  timeSync,
  validateProject,
  validateTodo,
  validateTodoOccurrence,
  validTimeId,
  validTimeReceipt,
} from "@/modules/time/validation";

type ActiveProject = ProjectSnapshot & { data: ProjectData };

const VALID_TABS = new Set<CalendarTabKey>([
  "calendar-panel",
  "todos-panel",
  "projects-panel",
  "reminders-panel",
]);

function hashToTab(hash: string): CalendarTabKey | null {
  try {
    const clean = decodeURIComponent(hash.replace(/^#/, ""));
    return VALID_TABS.has(clean as CalendarTabKey)
      ? (clean as CalendarTabKey)
      : null;
  } catch {
    return null;
  }
}

type PendingLaunch =
  | { kind: "create"; target: "todo" | "event" }
  | { kind: "open"; target: "todo" | "project" | "event"; id: string };

interface WriteMeta {
  onSuccess?: (result: Record<string, unknown>, own: SyncSession) => Promise<void> | void;
  source?: "event" | "series" | "todo" | "todo-series" | "occurrence" | "project" | "quick";
}

export function CalendarPage() {
  const { search, hash, locationKey, navigate } = useRouter();
  const { displayZone, notify } = useHub();

  const [initialPrefs] = useState<TimeDisplayPreferences>(() => readTimeDisplay());
  const [zone, setZone] = useState<string>(displayZone);
  const [view, setView] = useState<CalendarViewMode>(initialPrefs.view);
  const [categories, setCategories] = useState<CalendarCategory[]>(
    initialPrefs.categories,
  );
  const [keyword, setKeyword] = useState("");
  const [todoStatus, setTodoStatus] = useState<TodoStatusFilter>(
    initialPrefs.status,
  );
  const [todoDue, setTodoDue] = useState<TodoDueFilter>(initialPrefs.due);
  const [todoPlan, setTodoPlan] = useState<TodoPlanFilter>(initialPrefs.plan);
  const [includeRecurring, setIncludeRecurring] = useState<"true" | "false">(
    initialPrefs.recurring,
  );

  const [activeTab, setActiveTab] = useState<CalendarTabKey>(() => {
    const fromHash = hashToTab(window.location.hash);
    if (fromHash) return fromHash;
    return readRememberedCalendarTab();
  });

  const zoneRef = useRef(zone);
  const time = useMemo(() => createTimeDisplay(() => zone), [zone]);

  const [selectedDate, setSelectedDate] = useState<string>(() =>
    time.parts(new Date().toISOString(), displayZone).date,
  );
  const [reference, setReference] = useState<CalendarReference | null>(null);

  // Calendar & Todo data
  const [events, setEvents] = useState<CalendarEventItem[]>([]);
  const [calendarTodos, setCalendarTodos] = useState<Todo[]>([]);
  const [calendarPlans, setCalendarPlans] = useState<TodoPlanProjection[]>([]);
  const [calendarOccurrences, setCalendarOccurrences] = useState<TodoOccurrence[]>([]);
  const [calendarLoaded, setCalendarLoaded] = useState(false);

  const [todos, setTodos] = useState<Todo[]>([]);
  const [listOccurrences, setListOccurrences] = useState<TodoOccurrence[]>([]);
  const [todosLoaded, setTodosLoaded] = useState(false);
  const [loadingView, setLoadingView] = useState(false);
  const [statusNotice, setStatusNotice] = useState("");
  const [statusIsError, setStatusIsError] = useState(false);

  // Projects directory
  const [projects, setProjects] = useState<ActiveProject[]>([]);
  const [allTasks, setAllTasks] = useState<Todo[]>([]);
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const restoreProjectPrefRef = useRef(true);
  const directoryLoadingRef = useRef<{ own: SyncSession; promise: Promise<void> } | null>(null);

  // Dialog states
  const [eventDialogOpen, setEventDialogOpen] = useState(false);
  const [eventDraft, setEventDraft] = useState<EventDraftState | null>(null);
  const [eventError, setEventError] = useState<string | null>(null);
  const [eventConflict, setEventConflict] = useState(false);

  const [seriesDialogOpen, setSeriesDialogOpen] = useState(false);
  const [seriesError, setSeriesError] = useState<string | null>(null);
  const [seriesReloadNonce, setSeriesReloadNonce] = useState(0);

  const [todoDialogOpen, setTodoDialogOpen] = useState(false);
  const [todoDraft, setTodoDraft] = useState<TodoDraftState | null>(null);
  const [todoBackStack, setTodoBackStack] = useState<TodoBackStackEntry[]>([]);
  const [todoError, setTodoError] = useState<string | null>(null);
  const [todoConflict, setTodoConflict] = useState(false);

  const [todoSeriesOpen, setTodoSeriesOpen] = useState(false);
  const [todoSeriesInitialId, setTodoSeriesInitialId] = useState<string | null>(null);
  const [todoSeriesReloadNonce, setTodoSeriesReloadNonce] = useState(0);
  const [todoSeriesLastId, setTodoSeriesLastId] = useState<string | null>(null);
  const [todoSeriesLastDeleted, setTodoSeriesLastDeleted] = useState(false);
  const [todoSeriesConflict, setTodoSeriesConflict] = useState(false);
  const [todoSeriesError, setTodoSeriesError] = useState<string | null>(null);

  const [occurrenceTarget, setOccurrenceTarget] = useState<TodoOccurrence | null>(null);
  const [occurrenceError, setOccurrenceError] = useState<string | null>(null);

  const [projectDialogOpen, setProjectDialogOpen] = useState(false);
  const [projectDialogKey, setProjectDialogKey] = useState(0);
  const [projectEditing, setProjectEditing] = useState<ActiveProject | null>(null);
  const [projectDefaultParent, setProjectDefaultParent] = useState<string | null>(null);
  const [projectConflict, setProjectConflict] = useState(false);
  const [projectError, setProjectError] = useState<string | null>(null);

  // Paired Event <-> Todo creation drafts
  const pairedDraftsRef = useRef<{
    event: EventDraftState | null;
    todo: TodoDraftState | null;
  }>({ event: null, todo: null });

  // Return-to-task callback installed when jumping from TodoEditorDialog to ProjectsTab
  const returnToTaskRef = useRef<(() => void) | null>(null);
  const [hasReturnToTask, setHasReturnToTask] = useState(false);

  // Refs to avoid stale closures in callbacks/intervals
  const activeTabRef = useRef(activeTab);
  const viewRef = useRef(view);
  const selectedDateRef = useRef(selectedDate);
  const categoriesRef = useRef(categories);
  const keywordRef = useRef(keyword);
  const todoStatusRef = useRef(todoStatus);
  const todoDueRef = useRef(todoDue);
  const todoPlanRef = useRef(todoPlan);
  const includeRecurringRef = useRef(includeRecurring);
  const referenceRef = useRef(reference);
  const calendarLoadedRef = useRef(calendarLoaded);
  const todosLoadedRef = useRef(todosLoaded);
  const projectsRef = useRef(projects);
  const allTasksRef = useRef(allTasks);
  const selectedProjectIdRef = useRef(selectedProjectId);
  const loadingViewRef = useRef(loadingView);
  const loadSerialRef = useRef(0);
  const editSerialRef = useRef(0);
  const dateInputFocusedRef = useRef(false);
  const pendingPanelRef = useRef<CalendarTabKey | null>(null);
  const pendingLaunchRef = useRef<PendingLaunch | null>(null);
  const lastConsumedLocationRef = useRef<number>(-1);
  const pendingWriteMetaRef = useRef<WriteMeta | null>(null);
  const anyDialogOpenRef = useRef(false);

  const anyDialogOpen =
    eventDialogOpen ||
    seriesDialogOpen ||
    todoDialogOpen ||
    todoSeriesOpen ||
    Boolean(occurrenceTarget) ||
    projectDialogOpen;

  useEffect(() => {
    zoneRef.current = zone;
    activeTabRef.current = activeTab;
    viewRef.current = view;
    selectedDateRef.current = selectedDate;
    categoriesRef.current = categories;
    keywordRef.current = keyword;
    todoStatusRef.current = todoStatus;
    todoDueRef.current = todoDue;
    todoPlanRef.current = todoPlan;
    includeRecurringRef.current = includeRecurring;
    referenceRef.current = reference;
    calendarLoadedRef.current = calendarLoaded;
    todosLoadedRef.current = todosLoaded;
    projectsRef.current = projects;
    allTasksRef.current = allTasks;
    selectedProjectIdRef.current = selectedProjectId;
    loadingViewRef.current = loadingView;
    anyDialogOpenRef.current = anyDialogOpen;
  });

  const getToday = useCallback(
    (z = zoneRef.current) =>
      (z === zoneRef.current && referenceRef.current?.today) ||
      time.parts(new Date().toISOString(), z).date,
    [time],
  );

  const showNotice = useCallback((text: string, isError = false) => {
    setStatusNotice(text);
    setStatusIsError(isError);
  }, []);

  const persistDisplay = useCallback(
    (overrides?: Partial<TimeDisplayPreferences>) => {
      saveTimeDisplay({
        view: overrides?.view ?? viewRef.current,
        categories: overrides?.categories ?? categoriesRef.current,
        status: overrides?.status ?? todoStatusRef.current,
        due: overrides?.due ?? todoDueRef.current,
        plan: overrides?.plan ?? todoPlanRef.current,
        recurring: overrides?.recurring ?? includeRecurringRef.current,
      });
    },
    [],
  );

  const refreshViewRef = useRef<
    (options?: {
      sync?: boolean;
      reuse?: boolean;
      overrideTab?: CalendarTabKey;
      overrideDate?: string;
      overrideView?: CalendarViewMode;
      overrideZone?: string;
      overrideCategories?: CalendarCategory[];
      overrideKeyword?: string;
      overrideTodoStatus?: TodoStatusFilter;
      overrideTodoDue?: TodoDueFilter;
      overrideTodoPlan?: TodoPlanFilter;
      overrideIncludeRecurring?: "true" | "false";
    }) => Promise<boolean>
  >(async () => false);

  const remindersRef = useRef<{
    enabled: boolean;
    updateSource: (source: Parameters<ReturnType<typeof useReminders>["updateSource"]>[0]) => void;
    reset: () => void;
  } | null>(null);

  const { runtime, state: moduleState } = useModuleRuntime({
    area: "time",
    scope: "time",
    schema: timeSync,
    offlinePolicy: timeOffline,
    failure: timeFailure,
    onlineStatusMessage: "已接入日程工作台。",
    offlineStatusMessage:
      "离线视图 · 仅显示此浏览器已缓存的结果，筛选与分类沿用当时快照。",
    pendingStatusMessage: "上次日程保存结果尚未确认，请先原样重试。",
    signedOutMessage: "已退出登录，日程内容已隐藏。",
    pendingWrites: {
      validReceipt: validTimeReceipt,
      async confirmed(result, item, reload) {
        const meta = pendingWriteMetaRef.current;
        pendingWriteMetaRef.current = null;
        if (meta?.onSuccess) {
          await meta.onSuccess(result, item.own);
        } else {
          await reload();
        }
        if (runtime.io.session === item.own) {
          showNotice("已保存到服务器。", false);
          notify("success", "已保存到服务器");
        }
      },
      rejected(error, item, setStatus) {
        const meta = pendingWriteMetaRef.current;
        pendingWriteMetaRef.current = null;
        const msg = timeErrorMessage(error);
        setStatus(msg, true);
        showNotice(msg, true);
        notify("error", "操作未完成", msg);

        if (
          error.code === "version_conflict" &&
          (item.path.startsWith("/events/") ||
            item.path.startsWith("/event-series/"))
        ) {
          setEventConflict(true);
          setEventError(msg);
        }
        if (
          item.path.startsWith("/event-series/") &&
          (error.code === "version_conflict" ||
            error.code === "exception_not_found")
        ) {
          setSeriesError(`${msg} 请点击载入最新系列与例外。`);
        }
        if (error.code === "version_conflict" && item.path.startsWith("/todos/")) {
          setTodoConflict(true);
          setTodoError(msg);
        }
        if (
          item.path.startsWith("/todo-series") &&
          (error.code === "version_conflict" ||
            error.code === "todo_series_rule_locked")
        ) {
          setTodoSeriesConflict(true);
          setTodoSeriesError(msg);
        }
        if (
          error.code === "version_conflict" &&
          item.path.startsWith("/projects/")
        ) {
          setProjectConflict(true);
          setProjectError(msg);
        }
        if (meta?.source === "event") setEventError(msg);
        if (meta?.source === "series") setSeriesError(msg);
        if (meta?.source === "todo") setTodoError(msg);
        if (meta?.source === "todo-series") setTodoSeriesError(msg);
        if (meta?.source === "occurrence") setOccurrenceError(msg);
        if (meta?.source === "project") setProjectError(msg);
      },
      show(error, _item, setStatus) {
        const msg = timeErrorMessage(error);
        setStatus(msg, true);
        showNotice(msg, true);
        notify("error", "日程请求状态", msg);
      },
    },
    async onActivated() {
      await refreshViewRef.current({ sync: false });
    },
    async onRefreshed() {
      await refreshViewRef.current({ sync: true });
    },
    onDisconnected() {
      loadSerialRef.current++;
      editSerialRef.current++;
      setEvents([]);
      setCalendarTodos([]);
      setCalendarPlans([]);
      setCalendarOccurrences([]);
      setCalendarLoaded(false);
      setTodos([]);
      setListOccurrences([]);
      setTodosLoaded(false);
      setReference(null);
      setProjects([]);
      setAllTasks([]);
      setSelectedProjectId(null);
      restoreProjectPrefRef.current = true;
      setEventDialogOpen(false);
      setEventDraft(null);
      setSeriesDialogOpen(false);
      setTodoDialogOpen(false);
      setTodoDraft(null);
      setTodoBackStack([]);
      setTodoSeriesOpen(false);
      setOccurrenceTarget(null);
      setProjectDialogOpen(false);
      pairedDraftsRef.current = { event: null, todo: null };
      returnToTaskRef.current = null;
      setHasReturnToTask(false);
      remindersRef.current?.reset();
    },
  });

  const io = runtime.io;

  const onRevealReminders = useCallback(() => {
    setActiveTab("reminders-panel");
    writeRememberedCalendarTab("reminders-panel");
  }, []);
  const reminders = useReminders({ io, time, onRevealReminders });

  useEffect(() => {
    remindersRef.current = reminders;
  }, [reminders]);

  const loadDirectory = useCallback(async (own = io.session): Promise<void> => {
    if (!own) return;
    if (directoryLoadingRef.current?.own === own) {
      return directoryLoadingRef.current.promise;
    }
    const run = (async () => {
      let pRes: ProjectsListResponse;
      let tRes: { todos: Todo[] };
      if (own.offline) {
        const entries = [...own.state.entries()]
          .filter(
            ([key, snap]) =>
              !snap.deleted &&
              (key.startsWith("project:") || key.startsWith("todo:")),
          )
          .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
        pRes = {
          projects: entries
            .filter(([key]) => key.startsWith("project:"))
            .map(([, snap]) => snap as unknown as ActiveProject),
        };
        tRes = {
          todos: entries
            .filter(([key]) => key.startsWith("todo:"))
            .map(([, snap]) => snap as unknown as Todo),
        };
      } else {
        [pRes, tRes] = await Promise.all([
          io.api<ProjectsListResponse>("/projects"),
          io.api<{ todos: Todo[] }>("/todos"),
        ]);
      }
      if (own !== io.session) return;
      pRes.projects.forEach((p) =>
        validateProject(p as unknown as Record<string, unknown>, safeInteger, timeFailure),
      );
      tRes.todos.forEach((t) =>
        validateTodo(t as unknown as Record<string, unknown>, safeInteger, timeFailure),
      );
      setProjects(pRes.projects);
      setAllTasks(tRes.todos);
      projectsRef.current = pRes.projects;
      allTasksRef.current = tRes.todos;

      let nextSelected = selectedProjectIdRef.current;
      if (restoreProjectPrefRef.current) {
        nextSelected = readRememberedProjectId();
        restoreProjectPrefRef.current = false;
      }
      if (nextSelected && !pRes.projects.some((p) => p.id === nextSelected)) {
        nextSelected = null;
        writeRememberedProjectId(null);
      }
      setSelectedProjectId(nextSelected);
      selectedProjectIdRef.current = nextSelected;
    })();
    const record = {
      own,
      promise: run.finally(() => {
        if (directoryLoadingRef.current === record) {
          directoryLoadingRef.current = null;
        }
      }),
    };
    directoryLoadingRef.current = record;
    return record.promise;
  }, [io]);

  const refreshView = useCallback(
    async ({
      sync = true,
      reuse = false,
      overrideTab,
      overrideDate,
      overrideView,
      overrideZone,
      overrideCategories,
      overrideKeyword,
      overrideTodoStatus,
      overrideTodoDue,
      overrideTodoPlan,
      overrideIncludeRecurring,
    }: {
      sync?: boolean;
      reuse?: boolean;
      overrideTab?: CalendarTabKey;
      overrideDate?: string;
      overrideView?: CalendarViewMode;
      overrideZone?: string;
      overrideCategories?: CalendarCategory[];
      overrideKeyword?: string;
      overrideTodoStatus?: TodoStatusFilter;
      overrideTodoDue?: TodoDueFilter;
      overrideTodoPlan?: TodoPlanFilter;
      overrideIncludeRecurring?: "true" | "false";
    } = {}): Promise<boolean> => {
      const own = io.session;
      const ticket = ++loadSerialRef.current;
      if (!own) return false;

      const panel = overrideTab ?? activeTabRef.current;
      const curDate = overrideDate ?? selectedDateRef.current;
      const curView = overrideView ?? viewRef.current;
      const curZone = overrideZone ?? zoneRef.current;
      const curCats = overrideCategories ?? categoriesRef.current;
      const curKeyword = overrideKeyword ?? keywordRef.current;
      const curStatus = overrideTodoStatus ?? todoStatusRef.current;
      const curDue = overrideTodoDue ?? todoDueRef.current;
      const curPlan = overrideTodoPlan ?? todoPlanRef.current;
      const curRecurring = overrideIncludeRecurring ?? includeRecurringRef.current;

      const [start, end] = calendarRange(curDate, curView);
      const catsParam = curCats.length ? curCats.join(",") : "none";

      setLoadingView(true);
      loadingViewRef.current = true;
      showNotice("正在加载日程…", false);
      if (!reuse) {
        setCalendarLoaded(false);
        setTodosLoaded(false);
        calendarLoadedRef.current = false;
        todosLoadedRef.current = false;
      }

      const loadCalendar = async () => {
        const res = await io.api<CalendarEventsResponse>(
          `/events?${new URLSearchParams({
            start_date: start,
            end_date: end,
            time_zone: curZone,
            categories: catsParam,
            q: curKeyword,
          })}`,
        );
        if (ticket !== loadSerialRef.current || own !== io.session) return;
        res.events.forEach((e) => safeInteger(e.version));
        res.todos.forEach((t) =>
          validateTodo(t as unknown as Record<string, unknown>, safeInteger, timeFailure),
        );
        res.todo_plans.forEach((t) =>
          validateTodo(t as unknown as Record<string, unknown>, safeInteger, timeFailure),
        );
        res.todo_occurrences.forEach((occ) =>
          validateTodoOccurrence(
            occ as unknown as Record<string, unknown>,
            safeInteger,
            timeFailure,
          ),
        );
        setEvents(res.events);
        setCalendarTodos(res.todos);
        setCalendarPlans(res.todo_plans);
        setCalendarOccurrences(res.todo_occurrences);
        setCalendarLoaded(true);
        calendarLoadedRef.current = true;
        remindersRef.current?.updateSource({
          events: res.events,
          plans: res.todo_plans,
          deadlines: res.todos,
          occurrences: res.todo_occurrences,
          zone: curZone,
          start,
          end,
        });
        return res;
      };

      const loadTodos = async () => {
        const res = await io.api<TodoListResponse>(
          `/todos?${new URLSearchParams({
            status: curStatus,
            due: curDue,
            plan: curPlan,
            time_zone: curZone,
            include_recurring: curRecurring,
            start_date: start,
            end_date: end,
          })}`,
        );
        if (ticket !== loadSerialRef.current || own !== io.session) return;
        res.todos.forEach((t) =>
          validateTodo(t as unknown as Record<string, unknown>, safeInteger, timeFailure),
        );
        (res.occurrences ?? []).forEach((occ) =>
          validateTodoOccurrence(
            occ as unknown as Record<string, unknown>,
            safeInteger,
            timeFailure,
          ),
        );
        setTodos(res.todos);
        setListOccurrences(res.occurrences ?? []);
        setReference(res.reference);
        referenceRef.current = res.reference;
        setTodosLoaded(true);
        todosLoadedRef.current = true;
        return res;
      };

      try {
        if (sync) io.refreshCache?.();
        if (ticket !== loadSerialRef.current || own !== io.session) return false;
        time.clear();
        let calRes: CalendarEventsResponse | undefined;
        let todoRes: TodoListResponse | undefined;
        if (
          (!reuse || !calendarLoadedRef.current) &&
          (panel === "calendar-panel" || panel === "reminders-panel")
        ) {
          calRes = await loadCalendar();
        } else if (!calendarLoadedRef.current && remindersRef.current?.enabled) {
          void loadCalendar().catch(() => {
            if (ticket === loadSerialRef.current) {
              remindersRef.current?.updateSource(null);
            }
          });
        }
        if (panel === "todos-panel" && (!reuse || !todosLoadedRef.current)) {
          todoRes = await loadTodos();
        }
        if (panel === "projects-panel" || panel === "todos-panel") {
          void loadDirectory(own).catch((err) => {
            if (own === io.session && panel === "projects-panel") {
              showNotice(timeErrorMessage(err), true);
            }
          });
        }
        if (ticket !== loadSerialRef.current || own !== io.session) return false;
        if (own.offline) {
          showNotice(
            "离线视图 · 仅显示此浏览器已缓存的结果，筛选与分类沿用当时快照。",
            false,
          );
        } else if (panel === "todos-panel" && todoRes) {
          showNotice(
            `已更新 · ${todoRes.todos.length} 项已建待办 · ${(todoRes.occurrences ?? []).length} 项未生成的重复待办`,
            false,
          );
        } else if (panel === "calendar-panel" && calRes) {
          showNotice(
            `已更新 · ${calRes.events.length} 个可见事件 · ${calRes.todos.length} 项待办截止 · ${calRes.todo_plans.length} 项待办计划`,
            false,
          );
        } else {
          showNotice("已更新日程。", false);
        }
        return true;
      } catch (error) {
        if (ticket === loadSerialRef.current && own === io.session) {
          setEvents([]);
          setCalendarTodos([]);
          setCalendarPlans([]);
          setCalendarOccurrences([]);
          setTodos([]);
          setListOccurrences([]);
          setCalendarLoaded(false);
          setTodosLoaded(false);
          calendarLoadedRef.current = false;
          todosLoadedRef.current = false;
          remindersRef.current?.updateSource(null);
          showNotice(timeErrorMessage(error), true);
        }
        return false;
      } finally {
        if (ticket === loadSerialRef.current) {
          setLoadingView(false);
          loadingViewRef.current = false;
        }
      }
    },
    [io, time, loadDirectory, showNotice],
  );

  useEffect(() => {
    refreshViewRef.current = refreshView;
  }, [refreshView]);

  // Helper to commit a write with meta tracking
  const commitWrite = useCallback(
    (
      path: string,
      method: "POST" | "PUT" | "PATCH" | "DELETE",
      body: Record<string, unknown>,
      meta: WriteMeta,
    ) => {
      pendingWriteMetaRef.current = meta;
      void runtime.commit(path, method, body);
    },
    [runtime],
  );

  // Open helpers
  const openNewEvent = useCallback(() => {
    pairedDraftsRef.current = { event: null, todo: null };
    setEventError(null);
    setEventConflict(false);
    setEventDraft(
      createInitialEventDraft({
        editing: null,
        selectedDate: selectedDateRef.current,
        calendarZone: zoneRef.current,
        time,
      }),
    );
    setEventDialogOpen(true);
  }, [time]);

  const openEvent = useCallback(
    async (target: CalendarEventItem | string) => {
      if (io.pending) {
        notify("warning", "请先重试", "请先重试上次保存，再打开其他事件。");
        return;
      }
      const own = io.session;
      if (!own) return;
      const ticket = ++editSerialRef.current;
      runtime.setPreparing(true);
      try {
        const path =
          typeof target !== "string" && target.series_id
            ? `/event-series/${target.series_id}/instances/${target.position}`
            : `/events/${typeof target === "string" ? target : target.id}`;
        const result = await io.api<EventDetailResponse>(path);
        const event = result.instance ?? result.event;
        if (!event || own !== io.session || ticket !== editSerialRef.current) {
          return;
        }
        safeInteger(event.version);
        pairedDraftsRef.current = { event: null, todo: null };
        setEventError(null);
        setEventConflict(false);
        setEventDraft(
          createInitialEventDraft({
            editing: event,
            selectedDate: selectedDateRef.current,
            calendarZone: zoneRef.current,
            time,
          }),
        );
        setEventDialogOpen(true);
      } catch (error) {
        const msg =
          (error as HubError)?.code === "event_deleted" ||
          (error as HubError)?.status === 404
            ? "这个日程对象已删除，原引用仍保留。"
            : timeErrorMessage(error);
        showNotice(msg, true);
        notify("error", "无法打开事件", msg);
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, time, notify, showNotice],
  );

  const handleChangeEventScope = useCallback(
    async (editing: CalendarEventItem, scope: "instance" | "series") => {
      if (!editing.series_id || io.pending || io.busy || io.preparing) return;
      const own = io.session;
      if (!own) return;
      const ticket = ++editSerialRef.current;
      runtime.setPreparing(true);
      setEventError(null);
      setEventConflict(false);
      try {
        if (scope === "series") {
          const result = await io.api<EventSeriesDetailResponse>(
            `/event-series/${editing.series_id}`,
          );
          if (own !== io.session || ticket !== editSerialRef.current) return;
          safeInteger(result.series.version);
          setEventDraft(
            createInitialEventDraft({
              editing: {
                ...editing,
                version: result.series.version,
                data: result.series.data.event,
                rule: result.series.data.rule,
                exceptions: result.series.data.exceptions,
                scope: "series",
              },
              selectedDate: selectedDateRef.current,
              calendarZone: zoneRef.current,
              time,
            }),
          );
        } else {
          await openEvent(editing);
        }
      } catch (error) {
        setEventError(timeErrorMessage(error));
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, time, openEvent],
  );

  const openNewTodo = useCallback(
    async (
      defaults: { parent_id?: string | null; primary_project_id?: string | null } = {},
      fromDraft?: TodoDraftState,
    ) => {
      const own = io.session;
      if (!own || io.pending || io.busy || io.preparing) return;
      const ticket = ++editSerialRef.current;
      runtime.setPreparing(true);
      try {
        await loadDirectory(own);
        if (own !== io.session || ticket !== editSerialRef.current) return;
        if (fromDraft) {
          setTodoBackStack((prev) => [...prev, { draft: fromDraft }]);
        } else {
          setTodoBackStack([]);
          pairedDraftsRef.current = { event: null, todo: null };
        }
        setTodoError(null);
        setTodoConflict(false);
        setTodoDraft(
          createInitialTodoDraft({
            editing: null,
            defaults,
            selectedDate: selectedDateRef.current,
            calendarZone: zoneRef.current,
            time,
          }),
        );
        setTodoDialogOpen(true);
      } catch (error) {
        const msg = timeErrorMessage(error);
        showNotice(msg, true);
        notify("error", "无法新建任务", msg);
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, loadDirectory, time, showNotice, notify],
  );

  const openTodo = useCallback(
    async (id: string, fromDraft?: TodoDraftState, reload = false) => {
      const own = io.session;
      if (!own || io.pending || io.busy || io.preparing) return;
      const ticket = ++editSerialRef.current;
      runtime.setPreparing(true);
      try {
        const [result] = await Promise.all([
          io.api<TodoDetailResponse>(`/todos/${id}`),
          loadDirectory(own),
        ]);
        if (own !== io.session || ticket !== editSerialRef.current) return;
        validateTodo(
          result.todo as unknown as Record<string, unknown>,
          safeInteger,
          timeFailure,
        );
        if (fromDraft) {
          setTodoBackStack((prev) => [...prev, { draft: fromDraft }]);
        } else if (!reload) {
          setTodoBackStack([]);
          pairedDraftsRef.current = { event: null, todo: null };
        }
        setTodoError(null);
        setTodoConflict(false);
        setTodoDraft(
          createInitialTodoDraft({
            editing: result.todo,
            selectedDate: selectedDateRef.current,
            calendarZone: zoneRef.current,
            time,
          }),
        );
        setTodoDialogOpen(true);
      } catch (error) {
        const msg =
          (error as HubError)?.code === "todo_deleted" ||
          (error as HubError)?.status === 404
            ? "这个日程对象已删除，原引用仍保留。"
            : timeErrorMessage(error);
        showNotice(msg, true);
        notify("error", "无法打开待办", msg);
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, loadDirectory, time, showNotice, notify],
  );

  const openProjectEditor = useCallback(
    async (
      editing: ActiveProject | null,
      defaultParentId: string | null = null,
    ) => {
      const own = io.session;
      if (!own || io.pending || io.busy || io.preparing) return;
      const ticket = ++editSerialRef.current;
      runtime.setPreparing(true);
      try {
        let latestEditing = editing;
        if (editing) {
          const [detail] = await Promise.all([
            io.api<ProjectDetailResponse>(`/projects/${editing.id}`),
            loadDirectory(own),
          ]);
          validateProject(
            detail.project as unknown as Record<string, unknown>,
            safeInteger,
            timeFailure,
          );
          latestEditing = detail.project;
        } else {
          await loadDirectory(own);
        }
        if (own !== io.session || ticket !== editSerialRef.current) return;
        setProjectEditing(latestEditing);
        setProjectDefaultParent(defaultParentId);
        setProjectConflict(false);
        setProjectError(null);
        setProjectDialogKey((k) => k + 1);
        setProjectDialogOpen(true);
      } catch (error) {
        const msg =
          (error as HubError)?.code === "project_deleted" ||
          (error as HubError)?.status === 404
            ? "这个日程对象已删除，原引用仍保留。"
            : timeErrorMessage(error);
        showNotice(msg, true);
        notify("error", "无法打开项目／时期", msg);
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, loadDirectory, showNotice, notify],
  );

  const openProjectById = useCallback(
    async (id: string) => {
      const own = io.session;
      if (!own) return;
      runtime.setPreparing(true);
      try {
        const [detail] = await Promise.all([
          io.api<ProjectDetailResponse>(`/projects/${id}`),
          loadDirectory(own),
        ]);
        validateProject(
          detail.project as unknown as Record<string, unknown>,
          safeInteger,
          timeFailure,
        );
        setSelectedProjectId(detail.project.id);
        writeRememberedProjectId(detail.project.id);
        setProjectEditing(detail.project);
        setProjectDefaultParent(null);
        setProjectConflict(false);
        setProjectError(null);
        setProjectDialogKey((k) => k + 1);
        setProjectDialogOpen(true);
      } catch (error) {
        const msg =
          (error as HubError)?.code === "project_deleted" ||
          (error as HubError)?.status === 404
            ? "这个日程对象已删除，原引用仍保留。"
            : timeErrorMessage(error);
        showNotice(msg, true);
        notify("error", "无法打开项目／时期", msg);
      } finally {
        if (own === io.session) runtime.setPreparing(false);
      }
    },
    [io, runtime, loadDirectory, showNotice, notify],
  );

  // Paired Event <-> Todo create-mode switching
  const handleSwitchEventToTodo = useCallback(
    async (currentEventDraft: EventDraftState) => {
      if (io.pending || io.busy || io.preparing || !io.session) return;
      pairedDraftsRef.current.event = currentEventDraft;
      const savedTodo = pairedDraftsRef.current.todo;
      if (savedTodo) {
        const repeat = savedTodo.quickRepeat;
        const synced = syncWeeklyAnchorDate({
          newDate: currentEventDraft.startDate || savedTodo.planStartDate,
          isWeekly: repeat.frequency === "weekly",
          suggested: repeat.suggested,
          currentDays: repeat.weekdays,
        });
        const syncedDate = synced.alignedDate;
        const nextTodo: TodoDraftState = {
          ...savedTodo,
          title: currentEventDraft.title,
          planStartDate: syncedDate || savedTodo.planStartDate,
          planLastDate: syncedDate || savedTodo.planLastDate,
          planStartChoice: null,
          planEndChoice: null,
          quickRepeat: {
            ...repeat,
            anchor: synced.anchor,
            weekdays: synced.weekdays,
            suggested: synced.suggested,
            until: repeat.ending === "until" && repeat.until < syncedDate ? syncedDate : repeat.until,
          },
        };
        setEventDialogOpen(false);
        setTodoError(null);
        setTodoConflict(false);
        setTodoDraft(nextTodo);
        setTodoDialogOpen(true);
        return;
      }
      runtime.setPreparing(true);
      try {
        await loadDirectory(io.session);
        const created = createInitialTodoDraft({
          editing: null,
          selectedDate: currentEventDraft.startDate || selectedDateRef.current,
          calendarZone: zoneRef.current,
          time,
        });
        created.title = currentEventDraft.title;
        created.fromEventPaired = true;
        pairedDraftsRef.current.todo = created;
        setEventDialogOpen(false);
        setTodoError(null);
        setTodoConflict(false);
        setTodoDraft(created);
        setTodoDialogOpen(true);
      } catch (error) {
        setEventError(timeErrorMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [io, runtime, loadDirectory, time],
  );

  const handleSwitchTodoToEvent = useCallback(
    (currentTodoDraft: TodoDraftState, milestone: boolean) => {
      if (io.pending || io.busy || io.preparing) return;
      pairedDraftsRef.current.todo = currentTodoDraft;
      const baseEvent =
        pairedDraftsRef.current.event ??
        createInitialEventDraft({
          editing: null,
          selectedDate: selectedDateRef.current,
          calendarZone: zoneRef.current,
          time,
        });
      const day =
        currentTodoDraft.planKind === "none"
          ? ""
          : currentTodoDraft.planStartDate;
      let nextStart = baseEvent.startDate;
      let nextLast = baseEvent.lastDate;
      let nextWeekdays = baseEvent.repeatWeekdays;
      let nextAnchor = baseEvent.weeklyAnchor;
      let nextSuggested = baseEvent.weeklySuggested;
      if (day && day !== baseEvent.startDate) {
        nextLast = baseEvent.explicitEnd ? baseEvent.lastDate : day;
        const synced = syncWeeklyAnchorDate({
          newDate: day,
          isWeekly: baseEvent.repeatFrequency === "weekly",
          suggested: baseEvent.weeklySuggested,
          currentDays: baseEvent.repeatWeekdays,
        });
        nextStart = synced.alignedDate;
        nextWeekdays = synced.weekdays;
        nextAnchor = synced.anchor;
        nextSuggested = synced.suggested;
      }
      const nextEvent: EventDraftState = {
        ...baseEvent,
        title: currentTodoDraft.title,
        kind: milestone ? "milestone" : "timed",
        startDate: nextStart,
        lastDate: nextLast,
        repeatWeekdays: nextWeekdays,
        weeklyAnchor: nextAnchor,
        weeklySuggested: nextSuggested,
      };
      pairedDraftsRef.current.event = nextEvent;
      setTodoDialogOpen(false);
      setEventError(null);
      setEventConflict(false);
      setEventDraft(nextEvent);
      setEventDialogOpen(true);
    },
    [io, time],
  );

  // URL hash & deep link handling (?day=, ?create=, ?open=&id=)
  useEffect(() => {
    const hashTab = hashToTab(hash);
    if (hashTab) {
      pendingPanelRef.current = hashTab;
      queueMicrotask(() => {
        setActiveTab(hashTab);
        activeTabRef.current = hashTab;
      });
    }
    if (lastConsumedLocationRef.current === locationKey) return;
    lastConsumedLocationRef.current = locationKey;

    const params = new URLSearchParams(search);
    const hasDay = params.has("day");
    const hasCreate = params.has("create");
    const hasOpen = params.has("open");
    if (!hasDay && !hasCreate && !hasOpen) return;

    let strip = false;
    let nextDate: string | null = null;
    let nextTab: CalendarTabKey | null = null;
    let invalidMessage: string | null = null;

    if (hasDay) {
      strip = true;
      const dayVal = params.get("day");
      if (params.getAll("day").length === 1 && isValidCalendarDate(dayVal)) {
        nextDate = dayVal;
        nextTab = "todos-panel";
      } else {
        invalidMessage = "日程入口的日期无效，请重新选择日期。";
      }
      params.delete("day");
    }

    if (hasCreate) {
      strip = true;
      const createVal = params.get("create");
      const validCreate =
        (createVal === "todo" || createVal === "event") &&
        params.getAll("create").length === 1 &&
        !hasOpen;
      if (validCreate) {
        nextTab = createVal === "todo" ? "todos-panel" : "calendar-panel";
        pendingLaunchRef.current = { kind: "create", target: createVal };
      }
      params.delete("create");
    }

    if (hasOpen) {
      strip = true;
      const openVal = params.get("open");
      const idVal = params.get("id");
      const validOpen =
        (openVal === "todo" || openVal === "project" || openVal === "event") &&
        params.getAll("open").length === 1 &&
        params.getAll("id").length === 1 &&
        validTimeId(idVal);
      if (validOpen) {
        nextTab =
          openVal === "event"
            ? "calendar-panel"
            : openVal === "project"
              ? "projects-panel"
              : "todos-panel";
        pendingLaunchRef.current = {
          kind: "open",
          target: openVal,
          id: idVal,
        };
      } else {
        invalidMessage = "关联入口的对象身份无效。";
      }
      params.delete("open");
      params.delete("id");
    }

    if (nextTab) pendingPanelRef.current = nextTab;
    if (strip) {
      const qs = params.toString();
      const targetHash = nextTab ? `#${nextTab}` : hash;
      navigate(`/calendar${qs ? `?${qs}` : ""}${targetHash}`, {
        replace: true,
      });
    }

    queueMicrotask(() => {
      if (nextDate) {
        setSelectedDate(nextDate);
        selectedDateRef.current = nextDate;
      }
      if (nextTab) {
        setActiveTab(nextTab);
        activeTabRef.current = nextTab;
      }
      if (invalidMessage) {
        showNotice(invalidMessage, true);
        notify("warning", "日程入口提示", invalidMessage);
      }
    });
  }, [search, hash, locationKey, navigate, showNotice, notify]);

  // Execute queued deep link once session is available and unlocked.
  useEffect(() => {
    const launch = pendingLaunchRef.current;
    if (!moduleState.session || !moduleState.available || loadingView) return;
    const panel = pendingPanelRef.current;
    if (panel && activeTab !== panel) return;
    pendingPanelRef.current = null;
    if (panel && ((panel === "todos-panel" && !todosLoadedRef.current) ||
        ((panel === "calendar-panel" || panel === "reminders-panel") && !calendarLoadedRef.current) ||
        (panel === "projects-panel" && !launch))) {
      queueMicrotask(() => void refreshView({ sync: false, reuse: true, overrideTab: panel }));
      return;
    }
    if (!launch) return;
    pendingLaunchRef.current = null;
    if (launch.kind === "create" && (moduleState.session.offline || !navigator.onLine)) {
      notify("warning", "暂时无法新建", "请联网后重试。");
      return;
    }
    const own = moduleState.session;
    queueMicrotask(() => {
      if (own !== io.session) return;
      if (launch.kind === "create") {
        if (launch.target === "event") openNewEvent();
        else void openNewTodo();
        return;
      }
      const key = `${launch.target}:${launch.id}`;
      if (own.state.get(key)?.deleted) {
        const msg = "这个日程对象已删除，原引用仍保留。";
        showNotice(msg, true);
        notify("warning", "日程对象已删除", msg);
        return;
      }
      if (launch.target === "event") {
        void openEvent(launch.id);
      } else if (launch.target === "project") {
        void openProjectById(launch.id);
      } else {
        void openTodo(launch.id);
      }
    });
  }, [
    locationKey,
    activeTab,
    refreshView,
    moduleState.session,
    moduleState.available,
    loadingView,
    io,
    openNewEvent,
    openNewTodo,
    openEvent,
    openTodo,
    openProjectById,
    showNotice,
    notify,
  ]);

  // Deferred workbench timezone sync: never interrupts open dialogs or pending writes.
  useEffect(() => {
    if (zone === displayZone) return;
    if (
      anyDialogOpen ||
      moduleState.isPendingWrite ||
      moduleState.busy ||
      moduleState.preparing ||
      loadingView
    ) {
      return;
    }
    const wasToday = selectedDateRef.current === getToday(zone);
    const nextDate = wasToday
      ? getToday(displayZone)
      : selectedDateRef.current;
    queueMicrotask(() => {
      setZone(displayZone);
      zoneRef.current = displayZone;
      setReference(null);
      referenceRef.current = null;
      remindersRef.current?.updateSource(null);
      setSelectedDate(nextDate);
      selectedDateRef.current = nextDate;
      setCalendarLoaded(false);
      setTodosLoaded(false);
      calendarLoadedRef.current = false;
      todosLoadedRef.current = false;
      if (io.session) {
        void refreshViewRef.current({
          sync: false,
          overrideZone: displayZone,
          overrideDate: nextDate,
        });
      }
    });
  }, [
    displayZone,
    zone,
    anyDialogOpen,
    moduleState.isPendingWrite,
    moduleState.busy,
    moduleState.preparing,
    loadingView,
    getToday,
    io,
  ]);

  // 1-minute auto-refresh when visible, authenticated, idle, and no dialog open.
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (
        !io.session?.generation ||
        io.pending ||
        io.busy ||
        io.preparing ||
        loadingViewRef.current ||
        dateInputFocusedRef.current ||
        anyDialogOpenRef.current ||
        document.querySelector("dialog[open]") ||
        document.visibilityState !== "visible"
      ) {
        return;
      }
      void refreshViewRef.current({ sync: true });
    }, 60_000);
    return () => window.clearInterval(timer);
  }, [io]);

  const handleTabChange = (value: string) => {
    const nextTab = value as CalendarTabKey;
    setActiveTab(nextTab);
    activeTabRef.current = nextTab;
    writeRememberedCalendarTab(nextTab);
    if (io.session && !loadingView && !io.busy && !io.pending) {
      if (
        (nextTab === "todos-panel" && !todosLoadedRef.current) ||
        ((nextTab === "calendar-panel" || nextTab === "reminders-panel") &&
          !calendarLoadedRef.current)
      ) {
        void refreshView({ sync: false, reuse: true, overrideTab: nextTab });
      } else if (nextTab === "projects-panel") {
        void loadDirectory(io.session).catch((err) =>
          showNotice(timeErrorMessage(err), true),
        );
      }
    }
  };

  const handleSelectDay = (day: string) => {
    if (!isValidCalendarDate(day)) {
      showNotice("页面支持 1900–9998 年，请选择范围内日期。", true);
      return;
    }
    const [prevStart] = calendarRange(selectedDateRef.current, viewRef.current);
    const [nextStart] = calendarRange(day, viewRef.current);
    setSelectedDate(day);
    selectedDateRef.current = day;
    if (calendarLoadedRef.current && prevStart === nextStart) return;
    if (io.session) {
      void refreshView({ sync: false, overrideDate: day });
    }
  };

  const handleNavigatePeriod = (direction: -1 | 1) => {
    const cur = selectedDateRef.current;
    if (viewRef.current === "week") {
      const d = new Date(`${cur}T12:00:00Z`);
      d.setUTCDate(d.getUTCDate() + direction * 7);
      handleSelectDay(d.toISOString().slice(0, 10));
      return;
    }
    const d = new Date(`${cur.slice(0, 8)}01T12:00:00Z`);
    d.setUTCMonth(d.getUTCMonth() + direction);
    handleSelectDay(d.toISOString().slice(0, 10));
  };

  const handleSwitchView = (nextView: CalendarViewMode) => {
    setView(nextView);
    viewRef.current = nextView;
    persistDisplay({ view: nextView });
    if (io.session) {
      void refreshView({ sync: false, overrideView: nextView });
    }
  };

  const handleApplyCalendarFilter = (
    nextCategories: CalendarCategory[],
    nextKeyword: string,
  ) => {
    setCategories(nextCategories);
    setKeyword(nextKeyword);
    categoriesRef.current = nextCategories;
    keywordRef.current = nextKeyword;
    persistDisplay({ categories: nextCategories });
    if (io.session) {
      void refreshView({
        sync: false,
        overrideCategories: nextCategories,
        overrideKeyword: nextKeyword,
      });
    }
  };

  const handleTodoFilterChange = (next: {
    status: TodoStatusFilter;
    due: TodoDueFilter;
    plan: TodoPlanFilter;
    recurring: "true" | "false";
  }) => {
    setTodoStatus(next.status);
    setTodoDue(next.due);
    setTodoPlan(next.plan);
    setIncludeRecurring(next.recurring);
    todoStatusRef.current = next.status;
    todoDueRef.current = next.due;
    todoPlanRef.current = next.plan;
    includeRecurringRef.current = next.recurring;
    persistDisplay(next);
    if (io.session) {
      void refreshView({
        sync: false,
        overrideTodoStatus: next.status,
        overrideTodoDue: next.due,
        overrideTodoPlan: next.plan,
        overrideIncludeRecurring: next.recurring,
      });
    }
  };

  const handleEnsureDirectory = useCallback(async () => {
    if (io.session) await loadDirectory(io.session);
  }, [io, loadDirectory]);

  const handleQuickToggleTodo = (todo: Todo) => {
    if (todo.skipped || !io.session || io.session.offline || io.pending || io.busy) {
      return;
    }
    commitWrite(
      `/todos/${todo.id}`,
      "PATCH",
      {
        request_id: crypto.randomUUID(),
        base_version: todo.version,
        completed: !todo.completed,
        completed_at: todo.completed ? null : new Date().toISOString(),
      },
      {
        source: "quick",
        async onSuccess() {
          await refreshView({ sync: false });
          if (io.session) void loadDirectory(io.session);
        },
      },
    );
  };

  const handleQuickCompleteOccurrence = (item: TodoOccurrence) => {
    if (!io.session || io.session.offline || io.pending || io.busy) return;
    commitWrite(
      `/todo-series/${item.series_id}/occurrences/${item.nominal_date}/materialize`,
      "POST",
      {
        request_id: crypto.randomUUID(),
        series_version: item.series_version,
        action: "complete",
        completed_at: new Date().toISOString(),
      },
      {
        source: "quick",
        async onSuccess() {
          await refreshView({ sync: false });
          if (io.session) void loadDirectory(io.session);
        },
      },
    );
  };

  const [rangeStart, rangeEnd] = useMemo(
    () => calendarRange(selectedDate, view),
    [selectedDate, view],
  );

  const todayDisplay = useMemo(
    () => reference?.today ?? time.parts(new Date().toISOString(), zone).date,
    [reference, time, zone],
  );

  const projectTitle = useCallback(
    (id: string) => projects.find((p) => p.id === id)?.data.title ?? id,
    [projects],
  );
  const taskTitle = useCallback(
    (id: string) => allTasks.find((t) => t.id === id)?.title ?? id,
    [allTasks],
  );

  const controlsLocked =
    !moduleState.session ||
    loadingView ||
    moduleState.busy ||
    moduleState.preparing ||
    moduleState.accessing;
  const filterLocked = controlsLocked || moduleState.isPendingWrite;
  const writeLocked = filterLocked;
  const offline = Boolean(moduleState.session?.offline);
  const unavailableText = !moduleState.session
    ? "登录后查看日程。"
    : loadingView
      ? "正在加载日程…"
      : "未能读取日程，请刷新重试。";

  return (
    <div className="space-y-5">
      <div className="flex flex-col gap-2 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">
            日程
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-ink-secondary tabular-nums">
            <span>工作台时区 {zone}</span>
            {offline ? <Badge variant="warning">离线副本</Badge> : null}
          </p>
        </div>
        {statusNotice ? (
          <p
            role={statusIsError ? "alert" : "status"}
            aria-live="polite"
            className={`text-xs ${statusIsError ? "text-danger" : "text-ink-muted"}`}
          >
            {statusNotice}
          </p>
        ) : null}
      </div>

      {moduleState.isPendingWrite ? (
        <StatusBanner
          tone="warning"
          action={
            <Button
              variant="primary"
              size="sm"
              disabled={moduleState.busy || offline}
              onClick={() => void runtime.sendPending()}
            >
              <RotateCw />
              <span>重试原请求</span>
            </Button>
          }
        >
          上次日程保存结果尚未确认，原请求已冻结；请原样重试。
        </StatusBanner>
      ) : null}

      <Tabs value={activeTab} onValueChange={handleTabChange}>
        <TabsList
          aria-label="日程视图"
          className="w-full justify-start overflow-x-auto sm:w-auto"
        >
          <TabsTrigger value="calendar-panel">
            <CalendarDays className="size-3.5" />
            <span>日历</span>
          </TabsTrigger>
          <TabsTrigger value="todos-panel">
            <ListTodo className="size-3.5" />
            <span>待办</span>
          </TabsTrigger>
          <TabsTrigger value="projects-panel">
            <FolderKanban className="size-3.5" />
            <span>项目／时期</span>
          </TabsTrigger>
          <TabsTrigger value="reminders-panel">
            <Bell className="size-3.5" />
            <span>提醒</span>
          </TabsTrigger>
        </TabsList>

        <TabsContent value="calendar-panel">
          <CalendarTab
            start={rangeStart}
            end={rangeEnd}
            selected={selectedDate}
            today={todayDisplay}
            view={view}
            zone={zone}
            loaded={calendarLoaded}
            unavailableText={unavailableText}
            categories={categories}
            keyword={keyword}
            events={calendarLoaded ? events : []}
            calendarTodos={calendarLoaded ? calendarTodos : []}
            calendarPlans={calendarLoaded ? calendarPlans : []}
            calendarOccurrences={calendarLoaded ? calendarOccurrences : []}
            time={time}
            controlsLocked={controlsLocked}
            filterLocked={filterLocked}
            writeLocked={writeLocked}
            offline={offline}
            onSelectDay={handleSelectDay}
            onNavigate={handleNavigatePeriod}
            onGoToday={() => handleSelectDay(todayDisplay)}
            onSwitchView={handleSwitchView}
            onDateInvalid={(msg) => showNotice(msg, true)}
            onApplyFilter={handleApplyCalendarFilter}
            onOpenEvent={(event) => void openEvent(event)}
            onOpenTodo={(id) => void openTodo(id)}
            onOpenOccurrence={(item) => {
              setOccurrenceError(null);
              setOccurrenceTarget(item);
            }}
            onNewEvent={openNewEvent}
            onManageSeries={() => {
              setSeriesError(null);
              setSeriesDialogOpen(true);
            }}
            onDateInputFocusChange={(focused) => {
              dateInputFocusedRef.current = focused;
            }}
          />
        </TabsContent>

        <TabsContent value="todos-panel">
          <TodosTab
            todos={todosLoaded ? todos : []}
            occurrences={todosLoaded ? listOccurrences : []}
            reference={reference}
            loaded={todosLoaded}
            zone={zone}
            statusFilter={todoStatus}
            dueFilter={todoDue}
            planFilter={todoPlan}
            includeRecurring={includeRecurring}
            controlsLocked={controlsLocked}
            writeLocked={writeLocked}
            offline={offline}
            time={time}
            projectTitle={projectTitle}
            taskTitle={taskTitle}
            onFilterChange={handleTodoFilterChange}
            onOpenTodo={(id) => void openTodo(id)}
            onQuickToggleTodo={handleQuickToggleTodo}
            onOpenOccurrence={(item) => {
              setOccurrenceError(null);
              setOccurrenceTarget(item);
            }}
            onQuickCompleteOccurrence={handleQuickCompleteOccurrence}
            onNewTodo={() => void openNewTodo()}
            onManageTodoSeries={() => {
              setTodoSeriesInitialId(null);
              setTodoSeriesError(null);
              setTodoSeriesConflict(false);
              setTodoSeriesOpen(true);
            }}
          />
        </TabsContent>

        <TabsContent value="projects-panel">
          <ProjectsTab
            projects={projects}
            tasks={allTasks}
            selectedId={selectedProjectId}
            hasSession={Boolean(moduleState.session)}
            controlsLocked={controlsLocked}
            writeLocked={writeLocked}
            offline={offline}
            hasReturnToTask={hasReturnToTask}
            onSelect={(id) => {
              setSelectedProjectId(id);
              selectedProjectIdRef.current = id;
              writeRememberedProjectId(id);
            }}
            onNewProject={(parentId) => void openProjectEditor(null, parentId)}
            onEditProject={(project) => void openProjectEditor(project)}
            onNewTaskInProject={(projectId) =>
              void openNewTodo({ primary_project_id: projectId })
            }
            onOpenTodo={(id) => void openTodo(id)}
            onQuickToggleTodo={handleQuickToggleTodo}
            onReturnToTask={() => {
              const fn = returnToTaskRef.current;
              returnToTaskRef.current = null;
              setHasReturnToTask(false);
              fn?.();
            }}
          />
        </TabsContent>

        <TabsContent value="reminders-panel">
          <RemindersTab
            settings={reminders.settings}
            hasSession={Boolean(moduleState.session)}
            permission={reminders.permission}
            displayed={reminders.displayed}
            sourceInfo={reminders.sourceInfo}
            announcement={reminders.announcement}
            dataWarning={reminders.dataWarning}
            persistenceWarning={reminders.persistenceWarning}
            time={time}
            onToggleEnabled={reminders.toggleEnabled}
            onSaveOffsets={reminders.saveOffsets}
            onRequestPermission={() => void reminders.requestPermission()}
            onClearDisplayed={reminders.clearDisplayed}
            onOpenEvent={(event) => void openEvent(event)}
            onOpenTodo={(id) => void openTodo(id)}
            onOpenOccurrence={(item) => {
              setOccurrenceError(null);
              setOccurrenceTarget(item);
            }}
          />
        </TabsContent>
      </Tabs>

      {/* Event Editor Dialog */}
      {eventDialogOpen && eventDraft ? (
        <EventEditorDialog
          key={[eventDraft.editing?.id, eventDraft.editing?.position, eventDraft.editing?.version].join(":")}
          open={eventDialogOpen}
          draft={eventDraft}
          calendarZone={zone}
          io={io}
          time={time}
          busy={moduleState.busy || moduleState.preparing || loadingView}
          isPendingWrite={moduleState.isPendingWrite}
          offline={offline}
          conflictVisible={eventConflict}
          externalError={eventError}
          onDraftChange={setEventDraft}
          onClose={() => {
            editSerialRef.current++;
            setEventDialogOpen(false);
            pairedDraftsRef.current = { event: null, todo: null };
          }}
          onCommit={(path, method, body) =>
            commitWrite(path, method, body, {
              source: "event",
              async onSuccess() {
                setEventDialogOpen(false);
                pairedDraftsRef.current = { event: null, todo: null };
                await refreshView({ sync: false });
              },
            })
          }
          onRetryPending={() => void runtime.sendPending()}
          onReload={(editing) =>
            editing.scope === "series"
              ? void handleChangeEventScope(editing, "series")
              : void openEvent(editing)
          }
          onChangeScope={handleChangeEventScope}
          onSwitchToTodo={(d) => void handleSwitchEventToTodo(d)}
          onSetPreparing={(p) => runtime.setPreparing(p)}
        />
      ) : null}

      {/* Recurring Event Series Management Dialog */}
      <EventSeriesDialog
        key={String(seriesDialogOpen)}
        open={seriesDialogOpen}
        io={io}
        time={time}
        busy={moduleState.busy || moduleState.preparing || loadingView}
        isPendingWrite={moduleState.isPendingWrite}
        offline={offline}
        reloadNonce={seriesReloadNonce}
        externalError={seriesError}
        onClose={() => setSeriesDialogOpen(false)}
        onEditSeries={(series) => {
          setSeriesDialogOpen(false);
          setEventError(null);
          setEventConflict(false);
          setEventDraft(
            createInitialEventDraft({
              editing: series,
              selectedDate: selectedDateRef.current,
              calendarZone: zoneRef.current,
              time,
            }),
          );
          setEventDialogOpen(true);
        }}
        onCommitRestore={(path, body, _seriesId, hasDefaultTime) =>
          commitWrite(path, "POST", body, {
            source: "series",
            async onSuccess() {
              await refreshView({ sync: false });
              setSeriesReloadNonce((n) => n + 1);
              showNotice(
                hasDefaultTime
                  ? "已恢复该次原安排，稳定身份保持。"
                  : "已撤销该次例外；默认规则在该位置没有实例（DST 缺口），未制造新实例。",
                false,
              );
            },
          })
        }
        onRetryPending={() => void runtime.sendPending()}
      />

      {/* Todo Editor Dialog */}
      {todoDialogOpen && todoDraft ? (
        <TodoEditorDialog
          key={[todoDraft.editing?.id, todoDraft.editing?.version, todoBackStack.length].join(":")}
          open={todoDialogOpen}
          draft={todoDraft}
          calendarZone={zone}
          projects={projects}
          allTasks={allTasks}
          canGoBack={todoBackStack.length > 0}
          io={io}
          time={time}
          busy={moduleState.busy || moduleState.preparing || loadingView}
          isPendingWrite={moduleState.isPendingWrite}
          offline={offline}
          conflictVisible={todoConflict}
          externalError={todoError}
          onDraftChange={setTodoDraft}
          onClose={() => {
            editSerialRef.current++;
            setTodoDialogOpen(false);
            setTodoBackStack([]);
            pairedDraftsRef.current = { event: null, todo: null };
          }}
          onBack={() => {
            setTodoBackStack((prev) => {
              const last = prev[prev.length - 1];
              if (!last) return prev;
              setTodoError(null);
              setTodoConflict(false);
              setTodoDraft(last.draft);
              return prev.slice(0, -1);
            });
          }}
          onCommit={(path, method, body, options) =>
            commitWrite(path, method, body, {
              source: "todo",
              async onSuccess(result) {
                const updated = result.todo as Todo | undefined;
                if (options?.keepOpenWithTodo && updated) {
                  await refreshView({ sync: false });
                  setTodoDraft(
                    createInitialTodoDraft({
                      editing: updated,
                      selectedDate: selectedDateRef.current,
                      calendarZone: zoneRef.current,
                      time,
                    }),
                  );
                } else {
                  setTodoDialogOpen(false);
                  setTodoBackStack([]);
                  pairedDraftsRef.current = { event: null, todo: null };
                  await refreshView({ sync: false });
                  if (io.session) void loadDirectory(io.session);
                }
              },
            })
          }
          onRetryPending={() => void runtime.sendPending()}
          onReload={(id) => void openTodo(id, undefined, true)}
          onOpenParent={(parentId, currentDraft) =>
            void openTodo(parentId, currentDraft)
          }
          onOpenChild={(childId, currentDraft) =>
            void openTodo(childId, currentDraft)
          }
          onNewSubtask={(parentId, currentDraft) =>
            void openNewTodo({ parent_id: parentId }, currentDraft)
          }
          onOpenPrimaryProject={(projectId, currentDraft) => {
            if (!projects.some((p) => p.id === projectId)) {
              setTodoError("此项目／时期已不可用。");
              return;
            }
            const previousTab = activeTabRef.current;
            const savedStack = [...todoBackStack];
            setTodoDialogOpen(false);
            setSelectedProjectId(projectId);
            selectedProjectIdRef.current = projectId;
            writeRememberedProjectId(projectId);
            setActiveTab("projects-panel");
            activeTabRef.current = "projects-panel";
            void loadDirectory(io.session);
            returnToTaskRef.current = () => {
              setActiveTab(previousTab);
              activeTabRef.current = previousTab;
              setTodoBackStack(savedStack);
              setTodoDraft(currentDraft);
              setTodoError(null);
              setTodoConflict(false);
              setTodoDialogOpen(true);
            };
            setHasReturnToTask(true);
          }}
          onOpenSourceSeries={(seriesId) => {
            setTodoDialogOpen(false);
            setTodoSeriesInitialId(seriesId);
            setTodoSeriesError(null);
            setTodoSeriesConflict(false);
            setTodoSeriesOpen(true);
          }}
          onSwitchToEvent={handleSwitchTodoToEvent}
          onSetPreparing={(p) => runtime.setPreparing(p)}
        />
      ) : null}

      {/* Todo Series Management Dialog */}
      <TodoSeriesDialog
        key={String(todoSeriesOpen)}
        open={todoSeriesOpen}
        initialSeriesId={todoSeriesInitialId}
        defaultDate={reference?.today ?? selectedDate}
        io={io}
        projects={projects}
        allTasks={allTasks}
        busy={moduleState.busy || moduleState.preparing || loadingView}
        isPendingWrite={moduleState.isPendingWrite}
        offline={offline}
        reloadNonce={todoSeriesReloadNonce}
        lastSavedSeriesId={todoSeriesLastId}
        lastSavedDeleted={todoSeriesLastDeleted}
        conflictVisible={todoSeriesConflict}
        externalError={todoSeriesError}
        onClose={() => {
          setTodoSeriesOpen(false);
          setTodoSeriesInitialId(null);
        }}
        onEnsureDirectory={handleEnsureDirectory}
        onCommit={(path, method, body) =>
          commitWrite(path, method, body, {
            source: "todo-series",
            async onSuccess(result) {
              const saved = result.todo_series as
                | { id: string; deleted?: boolean }
                | undefined;
              setTodoSeriesLastId(saved?.id ?? null);
              setTodoSeriesLastDeleted(Boolean(saved?.deleted));
              setTodoSeriesConflict(false);
              setTodoSeriesError(null);
              await refreshView({ sync: false });
              setTodoSeriesReloadNonce((n) => n + 1);
            },
          })
        }
        onRetryPending={() => void runtime.sendPending()}
      />

      {/* Unmaterialized Todo Occurrence Dialog */}
      <TodoOccurrenceDialog
        occurrence={occurrenceTarget}
        busy={moduleState.busy || moduleState.preparing || loadingView}
        isPendingWrite={moduleState.isPendingWrite}
        offline={offline}
        externalError={occurrenceError}
        onClose={() => setOccurrenceTarget(null)}
        onMaterialize={(item, action) => {
          setOccurrenceError(null);
          commitWrite(
            `/todo-series/${item.series_id}/occurrences/${item.nominal_date}/materialize`,
            "POST",
            {
              request_id: crypto.randomUUID(),
              series_version: item.series_version,
              action,
              completed_at:
                action === "complete" ? new Date().toISOString() : null,
            },
            {
              source: "occurrence",
              async onSuccess(result) {
                const createdTodo = result.todo as Todo | undefined;
                setOccurrenceTarget(null);
                await refreshView({ sync: false });
                if (io.session) void loadDirectory(io.session);
                if (action === "open" && createdTodo && io.session) {
                  await openTodo(createdTodo.id);
                }
              },
            },
          );
        }}
        onOpenSeries={(seriesId) => {
          setOccurrenceTarget(null);
          setTodoSeriesInitialId(seriesId);
          setTodoSeriesError(null);
          setTodoSeriesConflict(false);
          setTodoSeriesOpen(true);
        }}
        onRetryPending={() => void runtime.sendPending()}
      />

      {/* Project / Period Editor Dialog */}
      {projectDialogOpen ? (
        <ProjectEditorDialog
          key={projectDialogKey}
          open={projectDialogOpen}
          editing={projectEditing}
          defaultParentId={projectDefaultParent}
          projects={projects}
          busy={moduleState.busy || moduleState.preparing || loadingView}
          isPendingWrite={moduleState.isPendingWrite}
          offline={offline}
          conflictVisible={projectConflict}
          externalError={projectError}
          onClose={() => setProjectDialogOpen(false)}
          onCommit={(path, method, body) =>
            commitWrite(path, method, body, {
              source: "project",
              async onSuccess(result) {
                const saved = result.project as ActiveProject | undefined;
                if (saved && !saved.deleted) {
                  setSelectedProjectId(saved.id);
                  selectedProjectIdRef.current = saved.id;
                  writeRememberedProjectId(saved.id);
                }
                setProjectDialogOpen(false);
                if (io.session) await loadDirectory(io.session);
                await refreshView({ sync: false });
              },
            })
          }
          onRetryPending={() => void runtime.sendPending()}
          onReload={(id) => void openProjectById(id)}
        />
      ) : null}
    </div>
  );
}
