import type {
  Todo,
  TodoDeadline,
  TodoOccurrence,
  TodoPlanSlot,
  TodoRelations,
} from "@/core/types";

export type CalendarTabKey =
  | "calendar-panel"
  | "todos-panel"
  | "projects-panel"
  | "reminders-panel";

export type CalendarViewMode = "month" | "week";

export type CalendarCategory = "events" | "todo_plans" | "todo_deadlines";

export type TodoStatusFilter = "all" | "incomplete" | "completed" | "skipped";

export type TodoDueFilter = "all" | "today" | "overdue" | "future" | "none";

export type TodoPlanFilter = "all" | "today" | "none";

export type RecurrenceFrequency = "daily" | "weekly" | "monthly" | "yearly";

export type RecurrenceEnding =
  | { type: "never" }
  | { type: "count"; count: number }
  | { type: "until"; date: string };

export interface RecurrenceRule {
  frequency: RecurrenceFrequency;
  interval: number;
  weekdays: number[];
  ending: RecurrenceEnding;
}

export type EventTime =
  | {
      type: "timed";
      start_at: string;
      end_at: string;
      time_zone: string;
    }
  | {
      type: "instant";
      at: string;
      time_zone: string;
    }
  | {
      type: "date";
      date: string;
    }
  | {
      type: "all_day";
      start_date: string;
      end_date: string;
    };

export interface EventData {
  title: string;
  description: string | null;
  location: string | null;
  time: EventTime;
}

export interface EventSnapshot {
  id: string;
  version: number;
  deleted: boolean;
  data: EventData | null;
}

export interface EventSeriesException {
  position: number;
  cancelled: boolean;
  data: EventData | null;
}

export interface EventSeriesData {
  event: EventData;
  rule: RecurrenceRule;
  exceptions: EventSeriesException[];
}

export interface EventSeriesSnapshot {
  id: string;
  version: number;
  deleted: boolean;
  data: EventSeriesData | null;
}

export interface EventSeriesSummary {
  id: string;
  version: number;
  title: string;
  rule: RecurrenceRule;
  exception_count: number;
}

export interface EventSeriesListResponse {
  series: EventSeriesSummary[];
  next_after: string;
  has_more: boolean;
}

export interface EventSeriesPosition {
  position: number;
  nominal_date: string;
  default_time: EventTime | null;
}

export interface EventSeriesExceptionsResponse {
  series: EventSeriesSnapshot & { data: EventSeriesData };
  positions: EventSeriesPosition[];
}

export interface EventSeriesDetailResponse {
  series: EventSeriesSnapshot & { data: EventSeriesData };
}

export interface CalendarEventItem {
  id: string;
  version: number;
  deleted?: boolean;
  data: EventData;
  series_id?: string;
  position?: number;
  nominal_date?: string;
  rule?: RecurrenceRule;
  exception?: boolean;
  scope?: "instance" | "series";
  exceptions?: EventSeriesException[];
}

export interface EventDetailResponse {
  event?: CalendarEventItem;
  instance?: CalendarEventItem;
}

export type ProjectKind = "project" | "period";

export interface ProjectData {
  kind: ProjectKind;
  title: string;
  description: string | null;
  start_date: string | null;
  end_date: string | null;
  parent_id: string | null;
}

export interface ProjectSnapshot {
  id: string;
  version: number;
  deleted: boolean;
  data: ProjectData | null;
}

export interface ProjectsListResponse {
  projects: (ProjectSnapshot & { data: ProjectData })[];
}

export interface ProjectDetailResponse {
  project: ProjectSnapshot & { data: ProjectData };
}

export interface TodoPlanProjection extends Todo {
  plan_index?: number;
  execution_plan?: TodoPlanSlot;
}

export interface CalendarReference {
  as_of: string;
  today: string;
  time_zone: string;
}

export interface CalendarEventsResponse {
  events: CalendarEventItem[];
  todos: Todo[];
  todo_plans: TodoPlanProjection[];
  todo_occurrences: TodoOccurrence[];
}

export interface TodoDetailResponse {
  todo: Todo;
}

export interface TodoSeriesData {
  title: string;
  start_date: string;
  ended_on: string | null;
  rule: RecurrenceRule;
  relations: TodoRelations | null;
}

export interface TodoSeriesSnapshot {
  id: string;
  version: number;
  deleted: boolean;
  data: TodoSeriesData | null;
}

export interface TodoSeriesListResponse {
  todo_series: (TodoSeriesSnapshot & { data: TodoSeriesData })[];
  next_after: string;
  has_more: boolean;
}

export interface TodoSeriesDetailResponse {
  todo_series: TodoSeriesSnapshot & { data: TodoSeriesData };
  rule_locked: boolean;
}

export interface ResolveTimeCandidate {
  instant: string;
  offset_time: string;
}

export interface ResolveTimeResponse {
  candidates: ResolveTimeCandidate[];
}

export interface DstChoiceState {
  key: string;
  value: string;
  options: { label: string; value: string }[];
}

export interface ReminderSettings {
  enabled: boolean;
  offsets: number[];
}

export interface ReminderSource {
  events: CalendarEventItem[];
  plans: TodoPlanProjection[];
  deadlines: Todo[];
  occurrences: TodoOccurrence[];
  zone: string;
  start: string;
  end: string;
}

export interface ReminderItem {
  identity: (string | number)[];
  at: number;
  kind: string;
  title: string;
  zone: string;
  lead: number;
  due: number;
  key: string;
  event?: CalendarEventItem;
  todoId?: string;
  occurrence?: TodoOccurrence;
}

export interface TimeDisplayPreferences {
  view: CalendarViewMode;
  categories: CalendarCategory[];
  status: TodoStatusFilter;
  due: TodoDueFilter;
  plan: TodoPlanFilter;
  recurring: "true" | "false";
}

export interface OriginalLocalInstant {
  local: string;
  zone: string;
  at: string;
}

export interface EventDraftState {
  editing: CalendarEventItem | null;
  createId: string;
  title: string;
  location: string;
  description: string;
  kind: "timed" | "milestone";
  activityAllDay: boolean;
  milestoneAllDay: boolean;
  zone: string;
  startDate: string;
  lastDate: string;
  explicitEnd: boolean;
  autoDuration: number;
  startClock: string;
  endClock: string;
  startHasSeconds: boolean;
  endHasSeconds: boolean;
  startChoice: DstChoiceState | null;
  endChoice: DstChoiceState | null;
  originalStart: OriginalLocalInstant | null;
  originalEnd: OriginalLocalInstant | null;
  repeatFrequency: "none" | RecurrenceFrequency;
  repeatInterval: string;
  repeatEnding: "never" | "count" | "until";
  repeatCount: string;
  repeatUntil: string;
  repeatWeekdays: number[];
  weeklyAnchor: string;
  weeklySuggested: boolean;
  repeatOptionsOpen: boolean;
}

export interface TodoEndpointDraft {
  value: string;
  original: OriginalLocalInstant | null;
  choice: DstChoiceState | null;
}

export interface TodoExtraPlanDraft {
  id: number;
  zone: string;
  savedZone?: string;
  start: TodoEndpointDraft;
  end: TodoEndpointDraft;
}

export interface TodoQuickRepeatDraft {
  frequency: "" | RecurrenceFrequency;
  interval: string;
  ending: "never" | "count" | "until";
  count: string;
  until: string;
  weekdays: number[];
  anchor: string;
  suggested: boolean;
  optionsOpen: boolean;
}

export interface TodoDraftState {
  editing: Todo | null;
  createId: string;
  title: string;
  defaults: {
    parent_id?: string | null;
    primary_project_id?: string | null;
  };
  planKind: "none" | "all_day" | "timed";
  planZone: string;
  planStartDate: string;
  planLastDate: string;
  planExplicitEnd: boolean;
  planAutoDuration: number;
  planStartClock: string;
  planEndClock: string;
  planStartHasSeconds: boolean;
  planEndHasSeconds: boolean;
  planStartOriginal: OriginalLocalInstant | null;
  planEndOriginal: OriginalLocalInstant | null;
  planStartChoice: DstChoiceState | null;
  planEndChoice: DstChoiceState | null;
  extraPlans: TodoExtraPlanDraft[];
  nextExtraId: number;
  deadlineKind: "none" | "date" | "instant";
  deadlineDate: string;
  deadlineZone: string;
  deadlineLocal: string;
  deadlineOriginal: { local: string; zone: string; deadline: TodoDeadline } | null;
  deadlineChoice: DstChoiceState | null;
  completed: boolean;
  completedZone: string;
  completedAtLocal: string;
  completedOriginal: OriginalLocalInstant | null;
  completedChoice: DstChoiceState | null;
  parentId: string;
  primaryProjectId: string;
  projectIds: string[];
  projectSearch: string;
  quickRepeat: TodoQuickRepeatDraft;
  advancedOpen: boolean;
  relationsOpen: boolean;
  fromEventPaired: boolean;
}

export interface TodoBackStackEntry {
  draft: TodoDraftState;
  backStackSnapshot?: TodoBackStackEntry[];
}
