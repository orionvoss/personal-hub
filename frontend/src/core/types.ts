export class HubError extends Error {
  readonly code: string;
  readonly status: number;
  readonly data?: Record<string, unknown>;

  constructor(
    message: string,
    code: string,
    status = 0,
    data?: Record<string, unknown>,
  ) {
    super(message);
    this.name = "HubError";
    this.code = code;
    this.status = status;
    this.data = data;
  }
}

export type ErrorFactory = (
  code: string,
  status?: number,
  data?: Record<string, unknown>,
) => HubError;

export interface StoredClient {
  id: string;
}

export interface PendingWriteRecord {
  path: string;
  method: "POST" | "PUT" | "PATCH" | "DELETE";
  body: Record<string, unknown>;
  generation: string;
}

export interface StoredAreaState {
  format: 2;
  client: StoredClient | null;
  generation: string | null;
  cursor: number;
  snapshots: [string, SnapshotRecord][];
  pending: PendingWriteRecord | null;
  syncedAt?: string;
  localAccess?: boolean;
  logoutPending?: boolean;
  invalidReason?: string | null;
  offline?: boolean;
}

export interface AccessGate {
  format: 1;
  revision: number;
  blocked: boolean;
  logoutPending: boolean;
}

export interface CachedViewEntry {
  key: string;
  clientId: string;
  generation: string;
  savedAt: string;
  bytes: number;
  data: unknown;
}

export interface CachedMailBodyEntry {
  id: string;
  generation: string;
  version: number;
  bodyHash: string | null;
  bytes: number;
  content: { text: string; html: string };
}

export interface SnapshotRecord {
  id: string;
  version: number;
  deleted: boolean;
  kind?: string;
  title?: string;
  data?: Record<string, unknown> | null;
  body?: { hash?: string };
  [key: string]: unknown;
}

export interface AuthContext {
  receipt_namespace: string;
  sync_generation: string;
  sync_protocol?: number;
  time_zone?: string;
}

export interface SessionProof {
  authenticated: boolean;
  csrf: string;
  context?: AuthContext;
  time_zone?: string;
}

export interface OwnerSessionItem {
  id: string;
  program: boolean;
  created_at: number;
  last_seen: number;
  expires_at: number;
  current: boolean;
}

export interface OwnerSessionsResponse {
  sessions: OwnerSessionItem[];
}

export type ConnectionMode = "connecting" | "online" | "offline" | "failed" | "signed-out";

export type SearchKind =
  | "todo"
  | "project"
  | "event"
  | "finance"
  | "mail"
  | "material";

export interface SearchItem {
  kind: SearchKind;
  id: string;
  title: string;
  detail: string;
  href: string;
}

export interface SearchResponse {
  items: SearchItem[];
  has_more: boolean;
  sequence?: number;
  offline?: boolean;
}

export interface ReferenceResponse {
  item: SearchItem | null;
  sequence?: number;
}

export interface TodoDeadlineDate {
  type: "date";
  date: string;
}

export interface TodoDeadlineInstant {
  type: "instant";
  at: string;
  time_zone: string;
}

export type TodoDeadline = TodoDeadlineDate | TodoDeadlineInstant;

export interface TodoPlanSlot {
  date?: string;
  start_at?: string;
  end_at?: string;
  time_zone?: string;
}

export interface TodoSource {
  series_id: string;
  series_version: number;
  nominal_date: string;
}

export interface TodoRelations {
  parent_id: string | null;
  primary_project_id: string | null;
  project_ids: string[];
}

export interface Todo {
  id: string;
  version: number;
  deleted: boolean;
  title: string;
  completed: boolean;
  completed_at?: string | null;
  skipped?: boolean;
  deadline?: TodoDeadline | null;
  plan?: TodoPlanSlot | null;
  extra_plans?: TodoPlanSlot[];
  relations?: TodoRelations | null;
  source?: TodoSource | null;
}

export interface TodoOccurrence {
  virtual: true;
  todo_id: string;
  series_id: string;
  series_version: number;
  nominal_date: string;
  title: string;
  deadline?: TodoDeadlineDate;
  plan?: TodoPlanSlot | null;
  extra_plans?: TodoPlanSlot[];
  relations?: TodoRelations | null;
}

export interface TodoListResponse {
  todos: Todo[];
  occurrences?: TodoOccurrence[];
  reference: {
    as_of: string;
    today: string;
    time_zone: string;
  };
}

export interface FinanceLeg {
  endpoint: string;
  amount: string;
}

export interface FinanceTransactionData {
  type: "transaction";
  kind: "income" | "expense" | "transfer" | "adjustment";
  date: string;
  category: string;
  note?: string | null;
  from?: FinanceLeg | null;
  to?: FinanceLeg | null;
}

export interface FinanceTransactionEntry {
  id: string;
  version: number;
  deleted: boolean;
  kind: "transaction";
  data: FinanceTransactionData;
}

export interface FinanceRecentResponse {
  transactions: FinanceTransactionEntry[];
  currencies: Record<string, string>;
}

export interface SyncChange {
  sequence: number;
  entity_type: string;
  [entityKey: string]: unknown;
}

export interface SyncPageResponse {
  scope: string;
  changes: SyncChange[];
  has_more: boolean;
  next_cursor: number;
  high_watermark: number;
}

export interface SyncSession {
  clientId: string;
  generation: string;
  controller: AbortController;
  offline: boolean;
  state: Map<string, SnapshotRecord>;
  cursor: number;
  cachedAt?: string | null;
  cacheAsOf?: string | null;
  cacheWarning?: string;
}

export interface PendingWriteItem extends PendingWriteRecord {
  own: SyncSession;
  durable: boolean;
  phase?: "sending" | null;
  result?: Record<string, unknown>;
  success?: () => void | Promise<void>;
}

export type WriteSettlementStage = "receipt" | "sync" | "views";

export interface WriteCompletion {
  result: Record<string, unknown>;
  item: PendingWriteItem;
  stage: "sync" | "views";
  receiptApplied: boolean;
  errorMessage?: string;
}

export interface WorkspaceIO {
  session: SyncSession | null;
  pending: PendingWriteItem | null;
  completion?: WriteCompletion | null;
  busy: boolean;
  accessing: boolean;
  preparing: boolean;
  loading?: boolean;
  writeProgress?: string;
  lock: () => void;
  disconnect: (error?: HubError) => void;
  beforeLogout?: () => void;
  refresh?: (options?: { sync?: boolean }) => Promise<void>;
  sync?: () => Promise<void>;
  refreshCache?: () => void;
  snapshotsChanged?: (own: SyncSession) => void;
  changesApplied?: (changes: SyncChange[]) => void;
  api: <T = Record<string, unknown>>(
    path: string,
    method?: string,
    body?: unknown,
    own?: SyncSession | null,
    discovery?: boolean,
  ) => Promise<T>;
}

export type ToastTone = "info" | "success" | "warning" | "error";

export interface ToastItem {
  id: number;
  title: string;
  description?: string;
  tone: ToastTone;
}

export type ShellState =
  | "idle"
  | "unsupported"
  | "installing"
  | "ready"
  | "update-available"
  | "redundant"
  | "error";

export interface ShellStatus {
  state: ShellState;
  message: string;
  hasUpdate: boolean;
}
