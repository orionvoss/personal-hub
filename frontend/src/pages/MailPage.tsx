import {
  AlertTriangle,
  KeyRound,
  Mail,
  RefreshCw,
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
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { StatusBanner } from "@/components/ui/toast";
import { useHub } from "@/core/hub-context";
import { useModuleRuntime } from "@/core/module-runtime";
import { offlineChanged } from "@/core/offline";
import type { CachedMailBodyEntry, HubError, SyncSession } from "@/core/types";
import { fetchMailContent, loadCachedMailBodies, readSafeHtml } from "@/modules/mail/content";
import { MailAccountDialog } from "@/modules/mail/MailAccountDialog";
import { MailFoldersSidebar } from "@/modules/mail/MailFoldersSidebar";
import { MailListPane } from "@/modules/mail/MailListPane";
import { MailLocalEditorDialog } from "@/modules/mail/MailLocalEditorDialog";
import {
  MailReadingPane,
  type MailReadingDetail,
} from "@/modules/mail/MailReadingPane";
import { MailReferenceDialog } from "@/modules/mail/MailReferenceDialog";
import { MailSettingsTab } from "@/modules/mail/MailSettingsTab";
import { MailSyncJobsTab } from "@/modules/mail/MailSyncJobsTab";
import { orderMessages } from "@/modules/mail/order";
import { folderName, inInbox, mailCounts, VIEW_NAMES } from "@/modules/mail/navigation";
import { HUB_ARCHIVE, HUB_INBOX, HUB_TRASH, HUB_UNREAD } from "@/modules/mail/types";
import type {
  MailBatch,
  MailSelectionAction,
  MailAccountSnapshot,
  MailConfigResponse,
  MailFilter,
  MailFolderSnapshot,
  MailLocal,
  MailMessageSnapshot,
  MailMessagesResponse,
  MailObjectResponse,
  MailPane,
  MailProvider,
  MailSnapshot,
  MailSyncListResponse,
  MailSyncRun,
  MailTabKey,
} from "@/modules/mail/types";
import {
  currentMailObject,
  EMPTY_MAIL_FILTER,
  mailFailure,
  mailObjectsFromState,
  mailSync,
  validateMail,
  validMailId,
  validMailReceipt,
  validSafeAuthorizationUrl,
} from "@/modules/mail/validation";

interface PendingLaunch {
  type: "open-object" | "invalid";
  id?: string;
  message?: string;
}

interface NoticeBanner {
  text: string;
  error: boolean;
}

export function MailPage() {
  const { search, locationKey, navigate } = useRouter();
  const { displayZone, notify } = useHub();

  const [activeTab, setActiveTab] = useState<MailTabKey>("mail-inbox");
  const [mobilePane, setMobilePane] = useState<MailPane>("list");
  const [notice, setNotice] = useState<NoticeBanner | null>(null);

  // Synced snapshot mirrors
  const [accounts, setAccounts] = useState<MailAccountSnapshot[]>([]);
  const [folders, setFolders] = useState<MailFolderSnapshot[]>([]);
  const [allMessages, setAllMessages] = useState<MailMessageSnapshot[]>([]);

  // List & filter states
  const [selectedAccount, setSelectedAccount] = useState("");
  const [selectedFolder, setSelectedFolder] = useState(HUB_INBOX);
  const [expanded, setExpanded] = useState(() => new Set(["group:cloudflare"]));
  const [queryDraft, setQueryDraft] = useState("");
  const [tagDraft, setTagDraft] = useState("");
  const [readDraft, setReadDraft] = useState<MailFilter["is_read"]>("");
  const [archiveDraft, setArchiveDraft] = useState<MailFilter["archived"]>("");
  const [activeFilters, setActiveFilters] =
    useState<MailFilter>(EMPTY_MAIL_FILTER);
  const [messages, setMessages] = useState<MailMessageSnapshot[]>([]);
  const [selection, setSelection] = useState<Set<string> | null>(null);
  const [removal, setRemoval] = useState<{
    title: string;
    description: string;
    batch: MailBatch;
  } | null>(null);
  const [listLoading, setListLoading] = useState(false);
  const [listStatus, setListStatus] = useState("");
  const [nextCursor, setNextCursor] = useState<string | number | null>(null);

  // Reading pane states
  const [readingKey, setReadingKey] = useState(0);
  const [detail, setDetail] = useState<MailReadingDetail | null>(null);
  const [loadingSnapshot, setLoadingSnapshot] =
    useState<MailMessageSnapshot | null>(null);
  const [loadingError, setLoadingError] = useState<string | null>(null);
  const [loadingNotCached, setLoadingNotCached] = useState(false);

  // Sync jobs & settings
  const [syncRuns, setSyncRuns] = useState<MailSyncRun[]>([]);
  const [syncLoadError, setSyncLoadError] = useState<string | null>(null);
  const [config, setConfig] = useState<MailConfigResponse | null>(null);
  const [configStatusText, setConfigStatusText] = useState("");

  // Dialogs
  const [localEditorOpen, setLocalEditorOpen] = useState(false);
  const [localEditorSnapshot, setLocalEditorSnapshot] =
    useState<MailMessageSnapshot | null>(null);
  const [localEditorKey, setLocalEditorKey] = useState(0);
  const [localConflict, setLocalConflict] =
    useState<MailMessageSnapshot | null>(null);

  const [accountDialogOpen, setAccountDialogOpen] = useState(false);
  const [accountDialogTarget, setAccountDialogTarget] =
    useState<MailAccountSnapshot | null>(null);
  const [accountDialogKey, setAccountDialogKey] = useState(0);


  const [disconnectTarget, setDisconnectTarget] =
    useState<MailAccountSnapshot | null>(null);

  const [refDialogOpen, setRefDialogOpen] = useState(false);
  const [refSnapshot, setRefSnapshot] = useState<MailSnapshot | null>(null);
  const [refError, setRefError] = useState<string | null>(null);
  const [refLoading, setRefLoading] = useState(false);

  // Mutable refs for stale-closure safety
  const listSerialRef = useRef(0);
  const detailSerialRef = useRef(0);
  const refSerialRef = useRef(0);
  const pollTimerRef = useRef<number | null>(null);
  const listModeRef = useRef<"online" | "offline" | null>(null);
  const offlineRowsRef = useRef<MailMessageSnapshot[]>([]);
  const activeFiltersRef = useRef(activeFilters);
  const selectedAccountRef = useRef(selectedAccount);
  const selectedFolderRef = useRef(selectedFolder);
  const queryDraftRef = useRef(queryDraft);
  const tagDraftRef = useRef(tagDraft);
  const readDraftRef = useRef(readDraft);
  const archiveDraftRef = useRef(archiveDraft);
  const nextCursorRef = useRef(nextCursor);
  const detailRef = useRef(detail);
  const loadingSnapshotRef = useRef(loadingSnapshot);
  const activeTabRef = useRef(activeTab);
  const inboxDirtyRef = useRef(true);
  const syncRunsRef = useRef<MailSyncRun[]>([]);
  const authNoticeRef = useRef<NoticeBanner | null>(null);
  const pendingLaunchRef = useRef<PendingLaunch | null>(null);
  const loadMessagesRef = useRef<
    (options?: {
      more?: boolean;
      override?: Partial<MailFilter>;
      includeText?: boolean;
    }) => Promise<void>
  >(async () => {});
  const loadSyncJobsRef = useRef<() => Promise<boolean>>(async () => false);
  const loadConfigRef = useRef<() => Promise<void>>(async () => {});
  const openMessageRef = useRef<
    (snapshot: MailMessageSnapshot) => Promise<void>
  >(async () => {});
  const openDeepLinkRef = useRef<(id: string) => Promise<void>>(async () => {});
  const schedulePollRef = useRef<() => void>(() => {});

  useEffect(() => {
    activeFiltersRef.current = activeFilters;
    selectedAccountRef.current = selectedAccount;
    selectedFolderRef.current = selectedFolder;
    queryDraftRef.current = queryDraft;
    tagDraftRef.current = tagDraft;
    readDraftRef.current = readDraft;
    archiveDraftRef.current = archiveDraft;
    nextCursorRef.current = nextCursor;
    detailRef.current = detail;
    loadingSnapshotRef.current = loadingSnapshot;
    activeTabRef.current = activeTab;
    syncRunsRef.current = syncRuns;
  });

  const clearPollTimer = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  }, []);

  const accountById = useMemo(() => {
    const map = new Map<string, MailAccountSnapshot>();
    for (const acc of accounts) map.set(acc.id, acc);
    return map;
  }, [accounts]);

  const folderById = useMemo(() => {
    const map = new Map<string, MailFolderSnapshot>();
    for (const folder of folders) map.set(folder.id, folder);
    return map;
  }, [folders]);

  const accountFor = useCallback(
    (id: string) => accountById.get(id)?.data,
    [accountById],
  );

  const accountLabel = useCallback(
    (id: string) => accountById.get(id)?.data?.label || id,
    [accountById],
  );

  const folderLabel = useCallback(
    (id: string) => {
      const data = folderById.get(id)?.data;
      return data ? folderName(data, accountFor(data.account_id)?.provider) : undefined;
    },
    [folderById, accountFor],
  );

  function revealAccount(id: string, provider?: MailProvider) {
    if (!provider) return;
    const group = provider === "hosted" ? "cloudflare" : provider;
    setExpanded((prev) => new Set([...prev, `group:${group}`, id]));
  }

  const syncMirrors = useCallback(
    (session: SyncSession | null) => {
      setAccounts(mailObjectsFromState(session, "account"));
      setFolders(mailObjectsFromState(session, "folder"));
      setAllMessages(mailObjectsFromState(session, "message"));
      if (session && currentMailObject(session, selectedAccountRef.current)?.deleted) {
        selectedAccountRef.current = "";
        selectedFolderRef.current = HUB_INBOX;
        setSelectedAccount("");
        setSelectedFolder(HUB_INBOX);
        setMobilePane("list");
      }
      const opened = detailRef.current;
      if (opened && session) {
        const latest = currentMailObject(session, opened.mail.id);
        if (latest?.kind === "message" && latest.version > opened.mail.version) {
          const filter = activeFiltersRef.current;
          const local = latest.data?.local;
          const leftView = latest.deleted || Boolean(latest.data?.trashed_at) !== Boolean(opened.mail.data?.trashed_at)
            || (filter.archived && local?.archived !== opened.mail.data?.local.archived && local?.archived !== (filter.archived === "true"))
            || (filter.is_read && local?.read !== opened.mail.data?.local.read && local?.read !== (filter.is_read === "true"));
          const next = leftView ? null : { ...opened, mail: latest };
          if (!next) setMobilePane("list");
          detailRef.current = next;
          setDetail(next);
        }
      }
    },
    [],
  );

  const { runtime, state: moduleState } = useModuleRuntime({
    area: "mail",
    scope: "mail",
    schema: mailSync,
    failure: mailFailure,
    binaryFallbackCode: "mail_file_unavailable",
    onlineStatusMessage: "已接入，可以阅读或同步邮件。",
    offlineStatusMessage:
      "离线本机副本，登录尚未验证。仅可查看已缓存的整理结果；正文仅限已缓存版本，附件需联网。",
    pendingStatusMessage: "上次 Hub 操作结果未知，请按原请求核对。",
    signedOutMessage: "已退出，邮件内容已隐藏。",
    pendingWrites: {
      validReceipt: validMailReceipt,
      async confirmed(result, item, reload) {
        const own = item.own;
        if (own !== runtime.io.session) return;
        const isSync = /^\/mail\/accounts\/[\w-]+\/sync$/.test(item.path);
        const savedMail = result.mail as MailSnapshot | undefined;
        const opType = (item.body.operation as { type?: string } | undefined)
          ?.type;

        if (item.path === "/mail/trash") {
          const batch = item.body.batch as MailBatch;
          const titles = {
            archive: "已归档",
            unarchive: "已取消归档",
            trash: "已移入 Hub 回收站",
            restore: "已恢复邮件",
            purge: "已彻底删除邮件",
            empty: "已清空回收站",
            delete_mailbox: "已删除自建邮箱",
          };
          setSelection(null);
          setRemoval(null);
          setMessages([]);
          notify("success", titles[batch.type],
            batch.type === "delete_mailbox" ? undefined : `共 ${result.affected} 封，仅影响 Hub 本地副本。`);
          await reload();
          return;
        }

        if (isSync) {
          notify("success", "收信请求已受理", "正在等待后台同步进度更新。");
          setNotice({ text: "收信请求已受理。", error: false });
          await loadSyncJobsRef.current();
          const run = syncRunsRef.current.find((row) => row.request_id === item.body.request_id);
          if (run && run.state !== "running" && own === runtime.io.session) {
            await runtime.refresh({ sync: true });
          }
          return;
        }

        if ((opType === "create_mailbox" || opType === "create_account") && savedMail?.kind === "account") {
          setAccountDialogOpen(false);
          setAccountDialogTarget(null);
          setSelectedAccount(savedMail.id);
          selectedAccountRef.current = savedMail.id;
          revealAccount(savedMail.id, savedMail.data?.provider);
          setSelectedFolder(HUB_INBOX);
          selectedFolderRef.current = HUB_INBOX;
          setActiveTab("mail-inbox");
          activeTabRef.current = "mail-inbox";
          setMobilePane("list");
          notify("success", "已添加来源邮箱", savedMail.data?.label ?? "");
        } else if (opType === "update_account") {
          setAccountDialogOpen(false);
          setAccountDialogTarget(null);
          notify("success", "邮箱设置已保存");
        } else if (opType === "disconnect_account") {
          setDisconnectTarget(null);
          notify("success", "已断开邮箱连接", "已存邮件与本地整理已保留。");
        } else if (opType === "annotate" && savedMail?.kind === "message") {
          setLocalEditorOpen(false);
          setLocalEditorSnapshot(null);
          setLocalConflict(null);
          notify("success", "本地整理已保存", "未改动原邮箱。");
        }

        await reload();
        syncMirrors(runtime.io.session);
      },
      rejected(error, _item, setStatus) {
        if (_item.path === "/mail/trash") {
          setRemoval(null);
          setSelection(null);
        }
        const current = error.data?.current as MailSnapshot | undefined;
        if (
          error.code === "version_conflict" &&
          current?.kind === "message"
        ) {
          setLocalConflict(current);
        }
        setStatus(error.message, true);
        notify("error", "操作未完成", error.message);
      },
      show(error, _item, setStatus) {
        const msg = error.message || "操作未完成。";
        setStatus(msg, true);
        notify("error", "邮件请求状态", msg);
      },
    },
    onSnapshotsChanged(own) {
      syncMirrors(own);
    },
    onChangesApplied(changes, own) {
      if (!changes.some((change) => (change.mail as MailSnapshot).deleted)) return;
      void runtime.access.updateCache("mailDetails", own, () => own === runtime.io.session,
        (entries) => entries.filter((entry) => !currentMailObject(own, entry.id)?.deleted)
      ).catch(() => {
        if (own === runtime.io.session) notify("warning", "本机正文缓存清理失败");
      });
    },
    async onActivated(own) {
      syncMirrors(own);
      inboxDirtyRef.current = true;
      if (authNoticeRef.current) {
        setNotice(authNoticeRef.current);
        authNoticeRef.current = null;
      }
      const reads: Promise<unknown>[] = [];
      if (activeTabRef.current === "mail-settings") {
        reads.push(loadConfigRef.current());
      }
      if (activeTabRef.current === "mail-operations") {
        reads.push(loadSyncJobsRef.current());
      }
      if (activeTabRef.current === "mail-inbox") {
        reads.push(loadMessagesRef.current());
      }
      await Promise.all(reads);
      if (own === runtime.io.session && activeTabRef.current !== "mail-operations") {
        window.setTimeout(() => {
          if (
            own === runtime.io.session &&
            activeTabRef.current !== "mail-operations"
          ) {
            void loadSyncJobsRef.current();
          }
        }, 0);
      }
    },
    async onRefreshed(own) {
      syncMirrors(own);
      inboxDirtyRef.current = true;
      const reads: Promise<unknown>[] = [];
      if (activeTabRef.current === "mail-settings") {
        reads.push(loadConfigRef.current());
      }
      if (activeTabRef.current === "mail-operations") {
        reads.push(loadSyncJobsRef.current());
      }
      if (activeTabRef.current === "mail-inbox" && !runtime.io.pending) {
        reads.push(loadMessagesRef.current());
      }
      await Promise.all(reads);
      if (own === runtime.io.session && activeTabRef.current !== "mail-operations") {
        window.setTimeout(() => {
          if (
            own === runtime.io.session &&
            activeTabRef.current !== "mail-operations"
          ) {
            void loadSyncJobsRef.current();
          }
        }, 0);
      }
    },
    onDisconnected() {
      clearPollTimer();
      listSerialRef.current++;
      detailSerialRef.current++;
      refSerialRef.current++;
      setAccounts([]);
      setFolders([]);
      setAllMessages([]);
      setSelection(null);
      setRemoval(null);
      setMessages([]);
      setNextCursor(null);
      setListStatus("");
      setDetail(null);
      setLoadingSnapshot(null);
      setLoadingError(null);
      setLoadingNotCached(false);
      setSyncRuns([]);
      setSyncLoadError(null);
      setConfig(null);
      setConfigStatusText("");
      setLocalEditorOpen(false);
      setLocalEditorSnapshot(null);
      setLocalConflict(null);
      setAccountDialogOpen(false);
      setAccountDialogTarget(null);
      setDisconnectTarget(null);
      setRefDialogOpen(false);
      setRefSnapshot(null);
      setRefError(null);
      offlineRowsRef.current = [];
      listModeRef.current = null;
      inboxDirtyRef.current = true;
      setMobilePane("list");
    },
  });

  const loadConfig = useCallback(async () => {
    const own = runtime.io.session;
    if (!own || own.offline) return;
    try {
      const value = await runtime.io.api<MailConfigResponse>("/mail/config");
      if (own !== runtime.io.session) return;
      if (
        typeof value.graph !== "boolean" ||
        typeof value.gmail !== "boolean" ||
        !Array.isArray(value.inbound_domains) || !value.inbound_domains.every((d) => typeof d === "string") ||
        typeof value.credentials_ready !== "boolean"
      ) {
        throw new Error("邮件配置响应无效。");
      }
      setConfig(value);
      setConfigStatusText(
        value.credentials_ready
          ? "Gmail 和 Outlook 凭据保护已就绪。"
          : "Gmail 和 Outlook 授权需要先配置邮件密钥。",
      );
    } catch (error) {
      if (own === runtime.io.session) {
        setConfigStatusText(
          error instanceof Error ? error.message : "邮件配置加载失败。",
        );
      }
    }
  }, [runtime]);

  const schedulePoll = useCallback(() => {
    clearPollTimer();
    const own = runtime.io.session;
    if (
      !own ||
      own.offline ||
      document.hidden ||
      !syncRunsRef.current.some((run) => run.state === "running")
    ) {
      return;
    }
    pollTimerRef.current = window.setTimeout(() => {
      pollTimerRef.current = null;
      const currentOwn = runtime.io.session;
      if (!currentOwn || currentOwn.offline || runtime.io.busy) {
        schedulePollRef.current();
        return;
      }
      void (async () => {
        try {
          const completed = await loadSyncJobsRef.current();
          if (completed && currentOwn === runtime.io.session) {
            await runtime.refresh({ sync: true });
          }
        } catch (error) {
          if (currentOwn === runtime.io.session) {
            notify(
              "error",
              "同步状态更新失败",
              error instanceof Error ? error.message : "请稍后重试。",
            );
          }
        } finally {
          if (currentOwn === runtime.io.session) {
            schedulePollRef.current();
          }
        }
      })();
    }, 2500);
  }, [clearPollTimer, runtime, notify]);

  const loadSyncJobs = useCallback(async (): Promise<boolean> => {
    const own = runtime.io.session;
    if (!own) return false;
    try {
      const result = own.offline
        ? { items: [] as MailSyncRun[] }
        : await runtime.io.api<MailSyncListResponse>("/mail/syncs");
      if (own !== runtime.io.session) return false;
      const previous = syncRunsRef.current;
      const completed = previous.some(
        (run) =>
          run.state === "running" &&
          result.items.some(
            (next) =>
              next.account_id === run.account_id && next.state !== "running",
          ),
      );
      syncRunsRef.current = result.items;
      setSyncRuns(result.items);
      setSyncLoadError(null);
      schedulePollRef.current();
      return completed;
    } catch (error) {
      if (own === runtime.io.session) {
        setSyncLoadError(
          error instanceof Error ? error.message : "暂无法读取同步记录。",
        );
      }
      return false;
    }
  }, [runtime]);

  const loadMessages = useCallback(
    async ({
      more = false,
      override,
      includeText = false,
    }: {
      more?: boolean;
      override?: Partial<MailFilter>;
      includeText?: boolean;
    } = {}) => {
      const own = runtime.io.session;
      if (!own || runtime.io.pending) return;
      const ticket = ++listSerialRef.current;
      if (!more) setSelection(null);
      setListLoading(true);
      setListStatus("正在读取邮件…");
      inboxDirtyRef.current = false;

      const view = more ? activeFiltersRef.current.folder_id : override?.folder_id ?? selectedFolderRef.current;
      const baseFilter: MailFilter =
        more
          ? activeFiltersRef.current
          : {
              account_id: override?.account_id ?? selectedAccountRef.current,
              folder_id: view,
              q:
                override?.q ??
                (includeText
                  ? queryDraftRef.current.trim()
                  : activeFiltersRef.current.q),
              tag:
                override?.tag ??
                (includeText
                  ? tagDraftRef.current.trim()
                  : activeFiltersRef.current.tag),
              archived: view === HUB_ARCHIVE ? "true" : view === HUB_INBOX ? "false" :
                override?.archived ?? archiveDraftRef.current,
              is_read: view === HUB_UNREAD ? "false" : override?.is_read ?? readDraftRef.current,
            };

      const computeOffline = async (offset: number) => {
        if (offset > 0) {
          const rows = offlineRowsRef.current;
          return {
            items: rows.slice(offset, offset + 25),
            has_more: rows.length > offset + 25,
            next_after: rows.length > offset + 25 ? offset + 25 : null,
            offlineRows: rows,
          };
        }
        const cache: CachedMailBodyEntry[] = await loadCachedMailBodies(
          runtime.io,
          runtime.access,
          own,
        );
        let rows = mailObjectsFromState(own, "message")
          .filter(
            (s) =>
              s.data &&
              (!baseFilter.account_id ||
                s.data.account_id === baseFilter.account_id),
          )
          .filter(({ data }) => {
            if (!data || view === HUB_TRASH) return Boolean(data?.trashed_at);
            if (data.trashed_at) return false;
            if (view !== HUB_INBOX) return VIEW_NAMES.has(view) || data.folder_ids.includes(view);
            const account = currentMailObject(own, data.account_id);
            return inInbox(data, account?.kind === "account" ? account.data?.provider : undefined, (id) => {
              const folder = currentMailObject(own, id);
              return folder?.kind === "folder" ? folder.data : null;
            });
          })
          .filter(
            (s) =>
              !baseFilter.tag || s.data!.local.tags.includes(baseFilter.tag),
          )
          .filter(
            (s) =>
              baseFilter.archived === "" ||
              s.data!.local.archived === (baseFilter.archived === "true"),
          )
          .filter(
            (s) =>
              baseFilter.is_read === "" ||
              s.data!.local.read === (baseFilter.is_read === "true"),
          );
        if (baseFilter.q) {
          const needle = baseFilter.q.toLocaleLowerCase();
          rows = rows.filter((s) => {
            const d = s.data!;
            const hit = cache.find(
              (entry) =>
                entry.id === s.id &&
                (entry.version === s.version ||
                  (Boolean(entry.bodyHash) &&
                    entry.bodyHash === d.body?.hash)),
            );
            const hay = [
              d.subject,
              d.from?.address,
              ...d.to.map((a) => a.address),
              ...d.cc.map((a) => a.address),
              ...(d.bcc || []).map((a) => a.address),
              ...d.local.tags,
              hit?.content?.text,
              hit?.content?.html ? readSafeHtml(hit.content.html).text : null,
            ].filter((v): v is string => Boolean(v));
            return hay.some((v) => v.toLocaleLowerCase().includes(needle));
          });
        }
        const sorted = orderMessages(rows, (id) => {
          const acc = currentMailObject(own, id);
          return acc?.kind === "account" ? acc.data : null;
        });
        return {
          items: sorted.slice(0, 25),
          has_more: sorted.length > 25,
          next_after: sorted.length > 25 ? 25 : null,
          offlineRows: sorted,
        };
      };

      try {
        let append =
          more && listModeRef.current === (own.offline ? "offline" : "online");
        const after = append ? nextCursorRef.current : null;
        let noticePrefix = "";
        let response: {
          items: MailMessageSnapshot[];
          has_more: boolean;
          next_after: string | number | null;
          offlineRows?: MailMessageSnapshot[];
        };

        if (own.offline) {
          response = await computeOffline(
            typeof after === "number" ? after : 0,
          );
        } else {
          const params = new URLSearchParams({ limit: "25" });
          if (baseFilter.account_id) params.set("account_id", baseFilter.account_id);
          if (view === HUB_TRASH) params.set("trash", "true");
          else if (view === HUB_INBOX) params.set("inbox", "true");
          else if (!VIEW_NAMES.has(view)) params.set("folder_id", view);
          if (baseFilter.q) params.set("q", baseFilter.q);
          if (baseFilter.tag) params.set("tag", baseFilter.tag);
          if (baseFilter.archived) params.set("archived", baseFilter.archived);
          if (baseFilter.is_read) params.set("is_read", baseFilter.is_read);
          if (typeof after === "string" && after) params.set("after", after);

          try {
            response = await runtime.io.api<MailMessagesResponse>(
              `/mail/messages?${params}`,
            );
          } catch (error) {
            if (own !== runtime.io.session || ticket !== listSerialRef.current) {
              return;
            }
            const hubError = error as Partial<HubError> | null;
            if (hubError?.code === "mail_list_changed") {
              setNextCursor(null);
              nextCursorRef.current = null;
              setListStatus(
                "邮件已变化，现有列表尚待更新。请点击查找或刷新，从最新邮件重新读取。",
              );
              return;
            }
            if (hubError?.code !== "network") {
              inboxDirtyRef.current = true;
              setListStatus("邮件读取未完成，请核对状态后重试。");
              throw error;
            }
            offlineChanged(own, true);
            append = false;
            noticePrefix = "连接已断开，列表已从本机副本重新开始。";
            response = await computeOffline(0);
          }
        }

        if (own !== runtime.io.session || ticket !== listSerialRef.current) {
          return;
        }
        if (!Array.isArray(response.items)) {
          throw mailFailure("invalid_mail_list");
        }
        const validated = response.items.map(
          (item) => validateMail(item) as MailMessageSnapshot,
        );
        if (response.offlineRows) offlineRowsRef.current = response.offlineRows;
        listModeRef.current = own.offline ? "offline" : "online";
        activeFiltersRef.current = baseFilter;
        setActiveFilters(baseFilter);
        setMessages((prev) => {
          const next = append ? [...new Map([...prev, ...validated].map((m) => [m.id, m])).values()] : validated;
          setListStatus(
            own.offline
              ? `${noticePrefix}离线副本 · 最新优先；未缓存正文不参与本机搜索。`
              : `${next.length} 封邮件 · 最新优先${response.has_more ? " · 可继续加载" : " · 已同步内容"}`,
          );
          return next;
        });
        const nextAfter = response.has_more ? response.next_after : null;
        nextCursorRef.current = nextAfter;
        setNextCursor(nextAfter);
      } catch (error) {
        if (own === runtime.io.session && ticket === listSerialRef.current) {
          const msg =
            error instanceof Error ? error.message : "邮件读取未完成，请重试。";
          setListStatus(msg);
          notify("error", "邮件列表异常", msg);
        }
      } finally {
        if (own === runtime.io.session && ticket === listSerialRef.current) {
          setListLoading(false);
        }
      }
    },
    [runtime, notify],
  );

  const openMessage = useCallback(
    async (snapshot: MailMessageSnapshot) => {
      const own = runtime.io.session;
      if (!own) return;
      const ticket = ++detailSerialRef.current;
      setReadingKey((key) => key + 1);
      loadingSnapshotRef.current = snapshot;
      setLoadingSnapshot(snapshot);
      setLoadingError(null);
      setLoadingNotCached(false);
      setActiveTab("mail-inbox");
      activeTabRef.current = "mail-inbox";
      setMobilePane("reading");

      try {
        const result = await fetchMailContent(
          runtime.io,
          runtime.access,
          snapshot,
          (msg, isError) => {
            setNotice({ text: msg, error: isError });
            notify(isError ? "warning" : "info", "正文缓存提示", msg);
          },
        );
        if (own !== runtime.io.session || ticket !== detailSerialRef.current) {
          return;
        }
        const latest = currentMailObject(own, snapshot.id);
        if (latest && (latest.deleted || latest.version > result.mail.version)) {
          throw mailFailure("mail_source_changed");
        }
        loadingSnapshotRef.current = null;
        setLoadingSnapshot(null);
        setLoadingError(null);
        setLoadingNotCached(false);
        setDetail(result);
        detailRef.current = result;
      } catch (error) {
        if (own !== runtime.io.session || ticket !== detailSerialRef.current) {
          return;
        }
        const hubError = error as Partial<HubError> | null;
        setLoadingNotCached(hubError?.code === "mail_content_not_cached");
        setLoadingError(
          error instanceof Error ? error.message : "正文读取失败，请重试。",
        );
      }
    },
    [runtime, notify],
  );

  const openDeepLinkObject = useCallback(
    async (id: string) => {
      const own = runtime.io.session;
      if (!own) return;
      const ticket = ++refSerialRef.current;
      try {
        let snapshot: MailSnapshot | null;
        if (own.offline) {
          snapshot = currentMailObject(own, id);
        } else {
          const response = await runtime.io.api<MailObjectResponse>(
            `/mail/objects/${encodeURIComponent(id)}`,
          );
          snapshot = response.mail;
        }
        if (own !== runtime.io.session || ticket !== refSerialRef.current) {
          return;
        }
        if (!snapshot || snapshot.deleted || snapshot.id !== id || (snapshot.kind === "message" && snapshot.data?.trashed_at)) {
          const message = "这项邮件对象已删除，或未在本机缓存。";
          setNotice({ text: message, error: true });
          notify("warning", "无法打开邮件对象", message);
          return;
        }
        validateMail(snapshot);
        if (snapshot.kind === "message") {
          await openMessageRef.current(snapshot);
          return;
        }
        setRefError(null);
        setRefLoading(false);
        setRefSnapshot(snapshot);
        setRefDialogOpen(true);
      } catch (error) {
        if (own !== runtime.io.session || ticket !== refSerialRef.current) {
          return;
        }
        const message =
          error instanceof Error
            ? error.message
            : "这项邮件对象已删除，或未在本机缓存。";
        setNotice({ text: message, error: true });
        notify("warning", "无法打开邮件对象", message);
      }
    },
    [runtime, notify],
  );

  useEffect(() => {
    loadMessagesRef.current = loadMessages;
    loadSyncJobsRef.current = loadSyncJobs;
    loadConfigRef.current = loadConfig;
    openMessageRef.current = openMessage;
    openDeepLinkRef.current = openDeepLinkObject;
    schedulePollRef.current = schedulePoll;
  }, [loadMessages, loadSyncJobs, loadConfig, openMessage, openDeepLinkObject, schedulePoll]);

  // Visibility change manages sync polling timer cleanup.
  useEffect(() => {
    const onVisibility = () => {
      if (document.hidden) clearPollTimer();
      else schedulePollRef.current();
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      clearPollTimer();
    };
  }, [clearPollTimer]);

  // Parse OAuth callback params & ?open=object&id=... deep links and strip them from the URL.
  useEffect(() => {
    if (!search) return;
    const params = new URLSearchParams(search);
    const hasAuth = params.has("authorization");
    const hasOpen = params.has("open");
    if (!hasAuth && !hasOpen) return;

    if (hasAuth) {
      const auth = params.get("authorization");
      const banner: NoticeBanner | null =
        auth === "complete"
          ? { text: "邮箱授权已完成，可同步读取邮件。", error: false }
          : auth === "failed"
            ? { text: "邮箱授权未完成，请在邮箱设置中重新授权。", error: true }
            : null;
      params.delete("authorization");
      if (banner) {
        authNoticeRef.current = banner;
        queueMicrotask(() => setNotice(banner));
      }
    }

    if (hasOpen) {
      const openType = params.get("open");
      const openId = params.get("id");
      const valid =
        openType === "object" &&
        params.getAll("open").length === 1 &&
        params.getAll("id").length === 1 &&
        validMailId(openId);
      params.delete("open");
      params.delete("id");
      pendingLaunchRef.current = valid
        ? { type: "open-object", id: openId }
        : { type: "invalid", message: "关联入口的邮件对象身份无效。" };
    }

    const qs = params.toString();
    navigate(`/mail${qs ? `?${qs}` : ""}`, { replace: true });
  }, [search, locationKey, navigate]);

  // Execute queued deep link once session is ready.
  useEffect(() => {
    if (!moduleState.session || moduleState.accessing) return;
    const intent = pendingLaunchRef.current;
    if (!intent) return;
    pendingLaunchRef.current = null;
    queueMicrotask(() => {
      if (intent.type === "open-object" && intent.id) {
        void openDeepLinkRef.current(intent.id);
      } else if (intent.type === "invalid" && intent.message) {
        setNotice({ text: intent.message, error: true });
        notify("warning", "入口参数无效", intent.message);
      }
    });
  }, [moduleState.session, moduleState.accessing, moduleState.version, locationKey, notify]);

  const appliedChips = useMemo(() => {
    const chips: string[] = [];
    if (activeFilters.is_read && activeFilters.folder_id !== HUB_UNREAD) {
      chips.push(activeFilters.is_read === "true" ? "已读" : "未读");
    }
    if (activeFilters.archived && activeFilters.folder_id !== HUB_ARCHIVE && activeFilters.folder_id !== HUB_INBOX) {
      chips.push(activeFilters.archived === "true" ? "Hub 已归档" : "未归档");
    }
    if (activeFilters.q) chips.push(`关键词：${activeFilters.q}`);
    if (activeFilters.tag) chips.push(`标签：${activeFilters.tag}`);
    return chips;
  }, [activeFilters]);

  const attentionRunsCount = useMemo(
    () =>
      syncRuns.filter(
        (run) => run.state === "failed" || run.state === "interrupted",
      ).length,
    [syncRuns],
  );

  const handleTabChange = (next: MailTabKey) => {
    setActiveTab(next);
    activeTabRef.current = next;
    if (next === "mail-settings") void loadConfig();
    if (next === "mail-operations") void loadSyncJobs();
    if (next === "mail-inbox" && inboxDirtyRef.current && !runtime.io.pending) {
      void loadMessages();
    }
  };

  const cancelReadingRequest = () => {
    if (!loadingSnapshotRef.current) return;
    detailSerialRef.current++;
    loadingSnapshotRef.current = null;
    setLoadingSnapshot(null);
    setLoadingError(null);
    setLoadingNotCached(false);
  };

  const resetReading = () => {
    cancelReadingRequest();
    detailRef.current = null;
    setDetail(null);
  };

  const selectScope = (folder: string, account: string, showList = true) => {
    resetReading();
    setMessages([]);
    setSelectedAccount(account);
    selectedAccountRef.current = account;
    setSelectedFolder(folder);
    selectedFolderRef.current = folder;
    if (showList) setMobilePane("list");
    if (folder !== activeFiltersRef.current.folder_id) {
      setReadDraft("");
      readDraftRef.current = "";
      setArchiveDraft("");
      archiveDraftRef.current = "";
    }
    void loadMessages({ override: { account_id: account, folder_id: folder } });
  };

  const selectAccount = (id: string, fromList = false) => {
    revealAccount(id, accountFor(id)?.provider);
    const view = fromList || !VIEW_NAMES.has(selectedFolder) ? HUB_INBOX : selectedFolder;
    selectScope(view, id, fromList);
  };

  const handleClearFilters = () => {
    resetReading();
    setMessages([]);
    setQueryDraft("");
    queryDraftRef.current = "";
    setTagDraft("");
    tagDraftRef.current = "";
    setReadDraft("");
    readDraftRef.current = "";
    setArchiveDraft("");
    archiveDraftRef.current = "";
    void loadMessages({ includeText: true });
  };

  const handleRetryBody = async () => {
    const snapshot = loadingSnapshotRef.current;
    const own = runtime.io.session;
    if (!snapshot || !own) return;
    if (own.offline) {
      await runtime.reconnectOnline();
      const updated = runtime.io.session;
      if (!updated || updated.offline) {
        if (loadingSnapshotRef.current === snapshot) {
          setLoadingError("联网核对未完成。请检查连接后再试。");
        }
        return;
      }
      const latest = currentMailObject(updated, snapshot.id);
      if (latest?.deleted) {
        setLoadingError("这封邮件已删除。请返回列表选择其他邮件。");
        setLoadingNotCached(false);
        return;
      }
      if (latest?.kind === "message") {
        void openMessage(latest);
        return;
      }
    }
    const latest = currentMailObject(runtime.io.session, snapshot.id);
    void openMessage(latest?.kind === "message" ? latest : snapshot);
  };

  const handleToggleRead = (read: boolean) => {
    if (!detail || !moduleState.online) return;
    void runtime.commit("/mail/commands", "POST", {
      request_id: crypto.randomUUID(),
      mail_object_id: detail.mail.id,
      base_version: detail.mail.version,
      operation: { type: "set_local_read", read },
    });
  };

  const handleSaveLocal = (snapshot: MailMessageSnapshot, local: MailLocal) => {
    void runtime.commit("/mail/commands", "POST", {
      request_id: crypto.randomUUID(),
      mail_object_id: snapshot.id,
      base_version: snapshot.version,
      operation: { type: "annotate", local },
    });
  };

  const handleSyncAccount = (accountId: string) => {
    if (!moduleState.online) return;
    void runtime.commit(`/mail/accounts/${encodeURIComponent(accountId)}/sync`, "POST", {
      request_id: crypto.randomUUID(),
      confirm: true,
    });
  };

  const handleSaveAccount = (payload: {
    id: string;
    version: number;
    label: string;
    provider: MailProvider;
    address?: string;
    enabled: boolean;
  }) => {
    const operation = payload.version
      ? {
          type: "update_account",
          label: payload.label,
          enabled: payload.enabled,
        }
      : payload.provider === "cloudflare"
        ? { type: "create_mailbox", label: payload.label, address: payload.address }
        : {
          type: "create_account",
          provider: payload.provider,
          config_id: payload.provider,
          label: payload.label,
        };
    void runtime.commit("/mail/commands", "POST", {
      request_id: crypto.randomUUID(),
      mail_object_id: payload.id,
      base_version: payload.version,
      operation,
    });
  };

  const handleAuthorizeAccount = async (account: MailAccountSnapshot) => {
    if (!moduleState.online || !account.data) return;
    if (!["graph", "gmail"].includes(account.data.provider)) return;
    const own = runtime.io.session;
    runtime.setPreparing(true);
    try {
      const result = await runtime.io.api<{ authorization_url: string }>(
        `/mail/accounts/${encodeURIComponent(account.id)}/oauth/start`,
        "POST",
        {},
      );
      if (own !== runtime.io.session) return;
      const safeUrl = validSafeAuthorizationUrl(result.authorization_url);
      window.location.assign(safeUrl);
    } catch (error) {
      if (own === runtime.io.session) {
        notify(
          "error",
          "授权启动失败",
          error instanceof Error ? error.message : "请检查邮箱配置后重试。",
        );
      }
    } finally {
      if (own === runtime.io.session) {
        runtime.setPreparing(false);
      }
    }
  };

  const commitBatch = (batch: MailBatch) => {
    if (!moduleState.online) return;
    void runtime.commit("/mail/trash", "POST", { request_id: crypto.randomUUID(), batch });
  };

  const handleAction = (type: MailSelectionAction, rows: MailMessageSnapshot[]) => {
    const items: [string, number][] = rows
      .filter(({ data }) => type === "archive" ? !data?.local.archived : type !== "unarchive" || data?.local.archived)
      .map((row) => [row.id, row.version]);
    if (type !== "purge") {
      commitBatch({ type, items });
      return;
    }
    const subject = rows[0]?.data?.subject || "无主题";
    const target = rows.length === 1
      ? `「${subject.length > 100 ? subject.slice(0, 100) + "…" : subject}」`
      : `选中的 ${items.length} 封邮件`;
    setRemoval({
      title: "彻底删除邮件？",
      description: `即将从 Hub 彻底删除${target}及相关附件和原件。此操作不可撤销。原邮箱不受影响。`,
      batch: { type, items, confirm: true },
    });
  };

  const handleRemoveAccount = (account: MailAccountSnapshot) => {
    const d = account.data;
    if (!d || !moduleState.session) return;
    if (d.provider !== "cloudflare" && d.provider !== "hosted") {
      setDisconnectTarget(structuredClone(account));
      return;
    }
    const rows = allMessages.filter((s) => s.data?.account_id === account.id);
    const attachments = rows.reduce((n, s) => n + (s.data?.attachments.length ?? 0), 0);
    setRemoval({
      title: "确认删除邮箱？",
      description: `即将删除 ${d.address || d.label} 及其包含的 ${rows.length} 封邮件、${attachments} 个附件和相关记录，包括归档和回收站中的邮件。此操作不可撤销。`,
      batch: { type: "delete_mailbox", account_id: account.id, base_version: account.version,
        through: moduleState.session.cursor, messages: rows.length, attachments, confirm: true },
    });
  };

  const handleConfirmDisconnect = () => {
    const target = disconnectTarget;
    if (!target || !moduleState.online) return;
    void runtime.commit("/mail/commands", "POST", {
      request_id: crypto.randomUUID(),
      mail_object_id: target.id,
      base_version: target.version,
      operation: { type: "disconnect_account" },
    });
  };

  const offline = Boolean(moduleState.session?.offline);
  const counts = useMemo(
    () => mailCounts(allMessages, accountById, folderById, selectedAccount),
    [allMessages, accountById, folderById, selectedAccount],
  );
  const trashCount = counts.views.get(HUB_TRASH) ?? 0;

  const handleEmpty = () => {
    if (!moduleState.session) return;
    const scope = selectedAccount ? accountFor(selectedAccount)?.address || accountLabel(selectedAccount) : "全部邮箱";
    setRemoval({
      title: "清空回收站？",
      description: `即将彻底删除「${scope}」在 Hub 回收站中的全部 ${trashCount} 封邮件和附件，包括当前筛选未显示的邮件。此操作不可撤销。`,
      batch: { type: "empty", account_id: selectedAccount || null, through: moduleState.session.cursor, messages: trashCount, confirm: true },
    });
  };

  return (
    <div className="space-y-4">
      {moduleState.isPendingWrite ? (
        <StatusBanner
          tone="warning"
          action={
            <Button
              variant="primary"
              size="sm"
              disabled={!moduleState.session || moduleState.busy || offline}
              onClick={() => void runtime.sendPending()}
            >
              <RotateCw />
              <span>原样重试 Hub 请求</span>
            </Button>
          }
        >
          <div className="flex items-center gap-2">
            <AlertTriangle className="size-4 shrink-0" />
            <span>Hub 请求结果未知，请原样重试核对同一请求。</span>
          </div>
        </StatusBanner>
      ) : null}

      {notice ? (
        <StatusBanner
          tone={notice.error ? "error" : "info"}
          action={
            <Button
              variant="ghost"
              size="sm"
              onClick={() => setNotice(null)}
            >
              知道了
            </Button>
          }
        >
          {notice.text}
        </StatusBanner>
      ) : null}

      {attentionRunsCount > 0 ? (
        <StatusBanner
          tone="error"
          action={
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                handleTabChange("mail-operations");
                window.setTimeout(() => {
                  document.getElementById("mail-operations-heading")?.focus();
                }, 0);
              }}
            >
              查看并重试
            </Button>
          }
        >
          {attentionRunsCount} 项邮箱同步失败或中断。
        </StatusBanner>
      ) : null}

      <Tabs
        value={activeTab}
        onValueChange={(value) => handleTabChange(value as MailTabKey)}
        className="space-y-4"
      >
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div>
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="text-2xl font-semibold tracking-tight text-ink">
                邮件
              </h1>
              {offline ? <Badge variant="warning">离线副本</Badge> : null}
            </div>
            <p className="mt-1 text-xs text-ink-secondary tabular-nums">
              {moduleState.session
                ? `${accounts.length} 个来源邮箱 · ${counts.total} 封邮件 · ${counts.unread.get("") ?? 0} 封未读`
                : "只读收信、安全预览与本地整理"}
            </p>
          </div>

          <TabsList aria-label="邮件视图">
            <TabsTrigger value="mail-inbox">
              <Mail className="size-3.5" />
              <span>邮件</span>
            </TabsTrigger>
            <TabsTrigger value="mail-operations">
              <RefreshCw className="size-3.5" />
              <span>同步记录</span>
              {attentionRunsCount > 0 ? (
                <Badge variant="destructive" className="px-1.5 py-0 text-[10px]">
                  {attentionRunsCount}
                </Badge>
              ) : null}
            </TabsTrigger>
            <TabsTrigger value="mail-settings">
              <KeyRound className="size-3.5" />
              <span>邮箱设置</span>
            </TabsTrigger>
          </TabsList>
        </div>

        <TabsContent value="mail-inbox" className="mt-0">
          <div
            data-mail-pane={mobilePane}
            className="hub-mail-workspace rounded-xl border border-line-subtle bg-surface shadow-[0_1px_2px_rgba(0,0,0,0.2)]"
          >
            <MailFoldersSidebar
              accounts={accounts}
              folders={folders}
              selectedAccount={selectedAccount}
              selectedFolder={selectedFolder}
              counts={counts}
              disabled={!moduleState.available || listLoading}
              expanded={expanded}
              onExpand={setExpanded}
              onSelectAccount={selectAccount}
              onSelectFolder={selectScope}
              onBackToList={() => setMobilePane("list")}
              onManageAccounts={() => {
                handleTabChange("mail-settings");
                window.setTimeout(() => {
                  document.getElementById("mail-settings-heading")?.focus();
                }, 0);
              }}
            />

            <MailListPane
              messages={messages}
              view={selectedFolder}
              heading={VIEW_NAMES.get(selectedFolder) ?? `来源 · ${folderLabel(selectedFolder) ?? "文件夹"}`}
              scope={selectedAccount ? accountLabel(selectedAccount) : undefined}
              trashCount={trashCount}
              selection={selection}
              onSelection={(next) => {
                if (next && !selection) resetReading();
                setSelection(next);
              }}
              onAction={handleAction}
              onEmpty={handleEmpty}
              selectedMessageId={loadingSnapshot?.id ?? detail?.mail.id ?? null}
              hasMore={nextCursor !== null}
              loading={listLoading}
              disabled={!moduleState.available}
              offline={offline}
              statusText={listStatus}
              appliedChips={appliedChips}
              queryDraft={queryDraft}
              tagDraft={tagDraft}
              readDraft={readDraft}
              archiveDraft={archiveDraft}
              displayZone={displayZone}
              accountFor={accountFor}
              accountLabel={accountLabel}
              onQueryChange={(val) => {
                setQueryDraft(val);
                queryDraftRef.current = val;
              }}
              onTagChange={(val) => {
                setTagDraft(val);
                tagDraftRef.current = val;
              }}
              onReadChange={(val) => {
                setReadDraft(val);
                readDraftRef.current = val;
                void loadMessages({ override: { is_read: val } });
              }}
              onArchiveChange={(val) => {
                setArchiveDraft(val);
                archiveDraftRef.current = val;
                void loadMessages({ override: { archived: val } });
              }}
              onSearchSubmit={() => {
                void loadMessages({ includeText: true });
              }}
              onClearFilters={handleClearFilters}
              onLoadMore={() => {
                void loadMessages({ more: true });
              }}
              onSelectMessage={(snapshot) => {
                void openMessage(snapshot);
              }}
              onShowFolders={() => setMobilePane("folders")}
            />

            <MailReadingPane
              key={[readingKey, activeTab, mobilePane, offline, detail?.mail.version].join(":")}
              io={runtime.io}
              binary={runtime.binary}
              detail={detail}
              loadingSnapshot={loadingSnapshot}
              loadingError={loadingError}
              loadingNotCached={loadingNotCached}
              allMessages={allMessages}
              displayZone={displayZone}
              available={moduleState.available}
              online={moduleState.online}
              offline={offline}
              accountFor={accountFor}
              accountLabel={accountLabel}
              folderLabel={folderLabel}
              onBackToList={() => {
                cancelReadingRequest();
                setMobilePane("list");
              }}
              onRetryBody={() => {
                void handleRetryBody();
              }}
              onToggleRead={handleToggleRead}
              onAction={handleAction}
              onOpenLocalEditor={() => {
                if (!detail || !moduleState.available) return;
                setLocalConflict(null);
                setLocalEditorSnapshot(structuredClone(detail.mail));
                setLocalEditorKey((k) => k + 1);
                setLocalEditorOpen(true);
              }}
              onOpenMessage={(snapshot) => {
                void openMessage(snapshot);
              }}
              onNotify={(tone, message) => {
                notify(tone, tone === "success" ? "已执行" : "操作提示", message);
              }}
            />
          </div>
        </TabsContent>

        <TabsContent value="mail-operations" className="mt-0">
          <MailSyncJobsTab
            runs={syncRuns.filter((run) => accountFor(run.account_id)?.provider !== "hosted")}
            accounts={accounts}
            loadError={syncLoadError}
            displayZone={displayZone}
            canRefresh={Boolean(moduleState.session) && !moduleState.busy && !moduleState.accessing && !moduleState.preparing}
            online={moduleState.online}
            accountLabel={accountLabel}
            onRefresh={() => {
              void runtime.refresh({ sync: true });
            }}
            onRetryAccount={handleSyncAccount}
            onOpenSettings={() => {
              handleTabChange("mail-settings");
              window.setTimeout(() => {
                document.getElementById("mail-settings-heading")?.focus();
              }, 0);
            }}
          />
        </TabsContent>

        <TabsContent value="mail-settings" className="mt-0">
          <MailSettingsTab
            accounts={accounts}
            config={config}
            configStatusText={configStatusText}
            displayZone={displayZone}
            canRead={Boolean(moduleState.session)}
            online={moduleState.online}
            onSelectAccountInbox={(accountId) => {
              setActiveTab("mail-inbox");
              activeTabRef.current = "mail-inbox";
              selectAccount(accountId, true);
            }}
            onAddAccount={() => {
              setAccountDialogTarget(null);
              setAccountDialogKey((k) => k + 1);
              setAccountDialogOpen(true);
            }}
            onEditAccount={(account) => {
              setAccountDialogTarget(structuredClone(account));
              setAccountDialogKey((k) => k + 1);
              setAccountDialogOpen(true);
            }}
            onAuthorizeAccount={(account) => {
              void handleAuthorizeAccount(account);
            }}
            onSyncAccount={handleSyncAccount}
            onRequestDisconnect={handleRemoveAccount}
          />
        </TabsContent>
      </Tabs>

      <MailLocalEditorDialog
        key={localEditorKey}
        open={localEditorOpen}
        snapshot={localEditorSnapshot}
        io={runtime.io}
        available={moduleState.available}
        offline={offline}
        conflictSnapshot={localConflict}
        onClose={() => {
          setLocalEditorOpen(false);
          setLocalEditorSnapshot(null);
          setLocalConflict(null);
        }}
        onSave={handleSaveLocal}
      />

      <MailAccountDialog
        key={accountDialogKey}
        open={accountDialogOpen}
        snapshot={accountDialogTarget}
        config={config}
        online={moduleState.online}
        onClose={() => {
          setAccountDialogOpen(false);
          setAccountDialogTarget(null);
        }}
        onSave={handleSaveAccount}
      />

      <AlertDialog
        open={Boolean(disconnectTarget)}
        onOpenChange={(next) => {
          if (!next) setDisconnectTarget(null);
        }}
        title="断开邮箱连接"
        description={
          <>
            确定断开{" "}
            <span className="font-medium text-ink">
              {disconnectTarget?.data?.label ?? ""}
            </span>{" "}
            的连接？已存邮件与本地整理记录会保留，不会撤销提供方上的外部授权。
          </>
        }
        confirmLabel="断开连接"
        cancelLabel="取消"
        destructive
        busy={moduleState.busy}
        onConfirm={handleConfirmDisconnect}
      />

      <AlertDialog
        open={Boolean(removal)}
        onOpenChange={(next) => { if (!next) setRemoval(null); }}
        title={removal?.title ?? ""}
        description={<span className="wrap-anywhere">{removal?.description}</span>}
        confirmLabel={removal?.batch.type === "empty" ? "确认清空" : "确认删除"}
        cancelLabel="取消"
        destructive
        busy={moduleState.busy}
        onConfirm={() => { if (removal) commitBatch(removal.batch); }}
      />

      <MailReferenceDialog
        open={refDialogOpen}
        snapshot={refSnapshot}
        error={refError}
        loading={refLoading}
        displayZone={displayZone}
        accountLabel={accountLabel}
        onClose={() => {
          setRefDialogOpen(false);
          setRefSnapshot(null);
          setRefError(null);
        }}
      />
    </div>
  );
}
