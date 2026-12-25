import { isNetworkFailure, offlineChanged } from "./offline";
import type { AccessClient } from "./storage";
import type {
  ErrorFactory,
  SnapshotRecord,
  StoredAreaState,
  SyncChange,
  SyncPageResponse,
  SyncSession,
  WorkspaceIO,
} from "./types";

export interface ModuleSyncSchema {
  entities: Record<
    string,
    (
      item: SnapshotRecord,
      safeInteger: (n: number) => number,
      failure: ErrorFactory,
    ) => void
  >;
  linkValidators?: ((state: Map<string, SnapshotRecord>) => void)[];
}

// Stage the latest revision of each changed object. Sequence gaps and skipped versions
// are normal. Publish only complete pages together with their module cursor.
export async function activateModule(
  io: WorkspaceIO,
  access: AccessClient,
  saved: StoredAreaState,
  scope: string | null,
  schema: ModuleSyncSchema | null,
  failure: ErrorFactory,
): Promise<SyncSession> {
  const own: SyncSession = {
    clientId: saved.client!.id,
    generation: saved.generation!,
    controller: new AbortController(),
    offline: !!saved.offline,
    state: new Map(saved.snapshots),
    cursor: saved.cursor,
    cachedAt: saved.syncedAt ?? null,
    cacheAsOf: saved.syncedAt ?? null,
  };
  io.session?.controller.abort();
  io.session = own;
  offlineChanged(own, own.offline);
  if (!scope || !schema) return own;

  function safe(n: unknown): number {
    if (typeof n !== "number" || !Number.isSafeInteger(n) || n < 0) {
      throw failure("invalid_sequence");
    }
    return n;
  }

  let persistedCursor: number | null = saved.syncedAt ? saved.cursor : null;
  const saveWarning = "本机副本未能保存，在线数据仍可用。";

  async function read(): Promise<void> {
    const state = new Map(own.state);
    const changes: SyncChange[] = [];
    let cursor = own.cursor;
    while (true) {
      const page = await io.api<SyncPageResponse>(
        `/sync/modules/${scope}/changes?current=true&limit=200&after=${cursor}`,
      );
      if (
        page.scope !== scope ||
        !Array.isArray(page.changes) ||
        typeof page.has_more !== "boolean"
      ) {
        throw failure("invalid_response");
      }
      let last = cursor;
      for (const change of page.changes) {
        const kind = change.entity_type;
        const validator = Object.hasOwn(schema!.entities, kind)
          ? schema!.entities[kind]
          : undefined;
        const item = change[kind] as SnapshotRecord | undefined;
        if (
          !validator ||
          typeof item?.id !== "string" ||
          !/^[\w-]{1,64}$/.test(item.id) ||
          typeof item.deleted !== "boolean" ||
          safe(change.sequence) <= last ||
          safe(item.version) <= (state.get(`${kind}:${item.id}`)?.version || 0)
        ) {
          throw failure("invalid_response");
        }
        validator(item, safe, failure);
        state.set(`${kind}:${item.id}`, item);
        changes.push(change);
        last = change.sequence;
      }
      cursor = safe(page.next_cursor);
      const high = safe(page.high_watermark);
      if (
        cursor < last ||
        cursor > high ||
        (page.has_more
          ? !page.changes.length || cursor !== last || cursor === high
          : cursor !== high)
      ) {
        throw failure("invalid_response");
      }
      if (!page.has_more) break;
    }
    if (own !== io.session) throw failure("cancelled");
    for (const check of schema!.linkValidators || []) check(state);
    if (cursor === persistedCursor) return;
    own.state = state;
    own.cursor = cursor;
    const syncedAt = new Date().toISOString();
    if (changes.length) {
      io.snapshotsChanged?.(own);
      io.changesApplied?.(changes);
    }
    try {
      await access.save(
        { cursor, snapshots: [...state], syncedAt },
        own.clientId,
        own,
      );
      persistedCursor = cursor;
      own.cachedAt = own.cacheAsOf = syncedAt;
      if (own.cacheWarning === saveWarning) delete own.cacheWarning;
    } catch {
      own.cacheWarning = saveWarning;
    }
  }

  const required = scope === "mail";
  let reading: Promise<void> | null = null;
  io.sync = async () => {
    if (own !== io.session || own.offline) return;
    while (reading) await reading;
    if (own !== io.session || own.offline) return;
    reading = read();
    try {
      await reading;
    } catch (error) {
      if (
        required &&
        own === io.session &&
        isNetworkFailure(error) &&
        own.cachedAt
      ) {
        offlineChanged(own, true);
      }
      throw error;
    } finally {
      reading = null;
    }
  };
  if (required) {
    if (!own.offline) {
      try {
        await io.sync();
      } catch (error) {
        if (!own.offline) throw error;
      }
    }
  } else {
    io.refreshCache = () => {
      void io.sync?.().catch(() => {
        own.cacheWarning = "本机副本未能更新。";
      });
    };
    io.refreshCache();
  }
  return own;
}
