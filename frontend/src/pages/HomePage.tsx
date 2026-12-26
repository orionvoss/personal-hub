import {
  ArrowRight,
  CalendarPlus,
  CheckSquare,
  Clock,
  FilePlus2,
  ListTodo,
  ReceiptText,
  Repeat,
  Wallet,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AppLink } from "@/app/router";
import { NAV_ITEMS } from "@/components/shell/Sidebar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import {
  FINANCE_KIND_LABELS,
  formatExactAmount,
  formatLocalTimeInZone,
  formatWeekdayInZone,
  getTodayInZone,
  nextIsoDay,
} from "@/core/format";
import { useHub } from "@/core/hub-context";
import { useModuleRuntime } from "@/core/module-runtime";
import { homeOfflinePolicy } from "@/core/offline";
import { referenceHref } from "@/core/references";
import {
  HubError,
  type FinanceRecentResponse,
  type FinanceTransactionEntry,
  type Todo,
  type TodoListResponse,
  type TodoOccurrence,
} from "@/core/types";

function homeFailure(
  code: string,
  status = 0,
  data?: Record<string, unknown>,
): HubError {
  const messages: Record<string, string> = {
    unauthorized: "请登录后访问工作台。",
    invalid_response: "服务器响应异常，请刷新重试。",
    network: "网络暂不可用，可打开已缓存的模块。",
    offline_unavailable: "当前离线，此操作需要联网。",
    offline_cache_miss: "当前离线，尚无此查询的本机缓存。",
    unknown_time_zone: "此时区不可用，请重新选择。",
  };
  return new HubError(
    messages[code] || `操作未完成：${code}`,
    code,
    status,
    data,
  );
}

interface MergedTask {
  key: string;
  title: string;
  href: string;
  deadlineLabel: string | null;
  recurring: boolean;
  slotsLabel: string | null;
}

interface TodayState {
  loading: boolean;
  error: string | null;
  tasks: MergedTask[];
  totalCount: number;
  todayLabel: string;
  offline: boolean;
}

interface RecentState {
  loading: boolean;
  error: string | null;
  records: FinanceTransactionEntry[];
  currencies: Record<string, string>;
  hasMore: boolean;
  offline: boolean;
}

const EMPTY_TODAY: TodayState = {
  loading: false,
  error: null,
  tasks: [],
  totalCount: 0,
  todayLabel: "",
  offline: false,
};

const EMPTY_RECENT: RecentState = {
  loading: false,
  error: null,
  records: [],
  currencies: {},
  hasMore: false,
  offline: false,
};

const MODULE_LINKS = NAV_ITEMS.filter((item) => item.href !== "/");

export function HomePage() {
  const { displayZone, refreshTick, triggerRefresh } = useHub();
  const { runtime, state: moduleState } = useModuleRuntime({
    area: "home",
    scope: null,
    schema: null,
    offlinePolicy: homeOfflinePolicy,
    failure: homeFailure,
    onlineStatusMessage: "已连接，可搜索或打开任意模块。",
    offlineStatusMessage: "离线首页 · 可导航到已缓存模块，登录尚未验证。",
  });
  const io = runtime.io;
  const session = moduleState.session;
  const serialRef = useRef(0);

  const [todayState, setTodayState] = useState<TodayState>(EMPTY_TODAY);

  const [recentState, setRecentState] = useState<RecentState>(EMPTY_RECENT);

  useEffect(() => {
    const own = io.session;
    const ticket = ++serialRef.current;

    if (!own) {
      queueMicrotask(() => {
        if (ticket !== serialRef.current) return;
        setTodayState(EMPTY_TODAY);
        setRecentState(EMPTY_RECENT);
      });
      return;
    }

    const zone = displayZone;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled || ticket !== serialRef.current) return;
      setTodayState((prev) => ({ ...prev, loading: true, error: null }));
      setRecentState((prev) => ({ ...prev, loading: true, error: null }));
    });

    void (async () => {
      try {
        const result = await io.api<FinanceRecentResponse>("/finance/recent");
        if (own !== io.session || ticket !== serialRef.current) return;
        setRecentState({
          loading: false,
          error: null,
          records: result.transactions.slice(0, 5),
          currencies: result.currencies,
          hasMore: result.transactions.length > 5,
          offline: own.offline,
        });
      } catch {
        if (own !== io.session || ticket !== serialRef.current) return;
        setRecentState({
          loading: false,
          error: own.offline
            ? "当前离线，尚无最近流水的本机副本。"
            : "最近流水暂时不可用。",
          records: [],
          currencies: {},
          hasMore: false,
          offline: own.offline,
        });
      }
    })();

    void (async () => {
      try {
        const query = (due: string, plan: string, day: string) =>
          "/todos?" +
          new URLSearchParams({
            status: "incomplete",
            due,
            plan,
            time_zone: zone,
            include_recurring: "true",
            start_date: day,
            end_date: nextIsoDay(day),
          });

        let day = getTodayInZone(zone);
        const readToday = (date: string) =>
          Promise.all([
            io.api<TodoListResponse>(query("today", "all", date)),
            io.api<TodoListResponse>(query("all", "today", date)),
          ]);

        let [due, planned] = await readToday(day);
        if (ticket !== serialRef.current || own !== io.session) return;

        // Cross-midnight consistency check (mirrors legacy web/home/dashboard.js)
        if (!own.offline && due.reference.today !== day) {
          day = due.reference.today;
          [due, planned] = await readToday(day);
        }
        if (ticket !== serialRef.current || own !== io.session) return;

        if (
          due.reference.today !== day ||
          due.reference.today !== planned.reference.today
        ) {
          throw new Error("读取期间日期已变化，请刷新工作台。");
        }

        const merged = new Map<
          string,
          { task: Todo | TodoOccurrence; due: boolean; virtual: boolean }
        >();

        for (const task of due.todos) {
          merged.set(task.id, { task, due: true, virtual: false });
        }
        for (const task of planned.todos) {
          const earlier = merged.get(task.id);
          if (
            earlier &&
            !earlier.virtual &&
            (earlier.task as Todo).version !== task.version
          ) {
            throw new Error("读取期间任务已变化，请刷新工作台。");
          }
          merged.set(task.id, {
            task,
            due: earlier?.due ?? false,
            virtual: false,
          });
        }
        for (const occ of due.occurrences ?? []) {
          if (merged.has(occ.todo_id)) {
            throw new Error("读取期间重复任务已生成，请刷新工作台。");
          }
          merged.set(occ.todo_id, { task: occ, due: true, virtual: true });
        }

        const tasks: MergedTask[] = [...merged.values()]
          .slice(0, 8)
          .map(({ task, due: isDue, virtual }) => {
            const id = virtual
              ? (task as TodoOccurrence).todo_id
              : (task as Todo).id;
            const href = virtual
              ? `/calendar?day=${encodeURIComponent(day)}#todos-panel`
              : (referenceHref("todo", id) ?? "/calendar#todos-panel");

            let deadlineLabel: string | null = null;
            if (task.deadline?.type === "instant") {
              deadlineLabel = `${formatLocalTimeInZone(task.deadline.at, zone, day)} 截止`;
            } else if (isDue) {
              deadlineLabel = "今日截止";
            } else if (task.deadline?.type === "date") {
              deadlineLabel = `${task.deadline.date} 截止`;
            }

            const slots = [task.plan, ...(task.extra_plans ?? [])].filter(
              (slot): slot is NonNullable<typeof slot> => Boolean(slot),
            );
            const slotsLabel = slots.length
              ? slots
                  .map((slot) =>
                    slot.date
                      ? slot.date === day
                        ? "全天"
                        : `${slot.date} 全天`
                      : `${formatLocalTimeInZone(slot.start_at!, zone, day)}–${formatLocalTimeInZone(slot.end_at!, zone, day)}`,
                  )
                  .join("、")
              : null;

            return {
              key: id,
              title: task.title,
              href,
              deadlineLabel,
              recurring: virtual || Boolean(!virtual && (task as Todo).source),
              slotsLabel,
            };
          });

        setTodayState({
          loading: false,
          error: null,
          tasks,
          totalCount: merged.size,
          todayLabel: due.reference.today,
          offline: own.offline,
        });
      } catch (error) {
        if (ticket !== serialRef.current || own !== io.session) return;
        const message = own.offline
          ? "当前离线，尚无此日期的已缓存查询。请在日程查看本机副本。"
          : `今日任务暂未加载：${error instanceof Error ? error.message : "请稍后重试。"}`;
        setTodayState({
          loading: false,
          error: message,
          tasks: [],
          totalCount: 0,
          todayLabel: "",
          offline: own.offline,
        });
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [io, session, displayZone, refreshTick]);

  const activeDay = todayState.todayLabel || getTodayInZone(displayZone);
  const weekdayLabel = formatWeekdayInZone(activeDay);

  return (
    <div className="space-y-6">
      <div className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">
            工作台
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-ink-secondary tabular-nums">
            <span>{weekdayLabel}</span>
            <span className="text-line-strong">·</span>
            <span>{activeDay}</span>
            <span className="text-line-strong">·</span>
            <span className="text-ink-muted">{displayZone}</span>
          </p>
        </div>

        <nav
          aria-label="快捷新建"
          className="grid grid-cols-2 gap-2 sm:flex sm:flex-wrap"
        >
          <Button variant="primary" size="sm" asChild>
            <AppLink href="/calendar?create=todo">
              <CheckSquare />
              <span>新建待办</span>
            </AppLink>
          </Button>
          <Button variant="outline" size="sm" asChild>
            <AppLink href="/calendar?create=event">
              <CalendarPlus />
              <span>安排事件</span>
            </AppLink>
          </Button>
          <Button variant="outline" size="sm" asChild>
            <AppLink href="/finance?create=transaction">
              <ReceiptText />
              <span>记一笔</span>
            </AppLink>
          </Button>
          <Button variant="outline" size="sm" asChild>
            <AppLink href="/materials?create=note">
              <FilePlus2 />
              <span>写笔记</span>
            </AppLink>
          </Button>
        </nav>
      </div>

      <div className="grid grid-cols-1 items-start gap-5 xl:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
        <Card aria-labelledby="today-heading">
          <CardHeader>
            <CardTitle id="today-heading">
              <ListTodo className="size-4 text-accent" />
              <span>今日任务</span>
              {!todayState.loading && !todayState.error ? (
                <Badge variant="accent">{todayState.totalCount}</Badge>
              ) : null}
              {todayState.offline ? (
                <Badge variant="warning">离线副本</Badge>
              ) : null}
            </CardTitle>
            <AppLink
              href="/calendar#todos-panel"
              className="inline-flex items-center gap-1 text-xs font-medium text-accent transition-colors hover:text-accent-hover"
            >
              <span>全部任务</span>
              <ArrowRight className="size-3.5" />
            </AppLink>
          </CardHeader>
          <CardContent>
            {todayState.loading ? (
              <div className="space-y-3">
                <Skeleton className="h-14 w-full rounded-lg" />
                <Skeleton className="h-14 w-full rounded-lg" />
                <Skeleton className="h-14 w-full rounded-lg" />
              </div>
            ) : !session ? (
              <EmptyState
                icon={<ListTodo />}
                title="登录后查看今日计划与截止"
                description="请先完成身份验证以同步待办与执行时段。"
              />
            ) : todayState.error ? (
              <EmptyState
                icon={<ListTodo />}
                title="未能读取今日任务"
                description={todayState.error}
                action={
                  todayState.offline ? (
                    <Button variant="outline" size="sm" asChild>
                      <AppLink href="/calendar">打开日程副本</AppLink>
                    </Button>
                  ) : (
                    <Button variant="outline" size="sm" onClick={triggerRefresh}>
                      重试
                    </Button>
                  )
                }
              />
            ) : todayState.tasks.length === 0 ? (
              <EmptyState
                icon={<CheckSquare />}
                title="今天没有待处理的计划或截止任务"
                description="可点击右上角「新建待办」或前往日程查看全部安排。"
              />
            ) : (
              <>
                <ul className="divide-y divide-line-subtle/80">
                  {todayState.tasks.map((task) => (
                    <li key={task.key} className="py-3 first:pt-0 last:pb-0">
                      <AppLink
                        href={task.href}
                        className="group -mx-2 flex items-start gap-3 rounded-lg px-2 py-1.5 transition-colors hover:bg-surface-hover"
                      >
                        <span
                          aria-hidden="true"
                          className="mt-2 size-2 shrink-0 rounded-full bg-accent/85 transition-transform group-hover:scale-110"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-[13px] font-medium text-ink group-hover:text-white">
                              {task.title}
                            </span>
                            {task.recurring ? (
                              <Badge variant="secondary" className="gap-1">
                                <Repeat className="size-3" />
                                <span>重复</span>
                              </Badge>
                            ) : null}
                          </div>
                          {task.deadlineLabel || task.slotsLabel ? (
                            <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-ink-muted tabular-nums">
                              {task.deadlineLabel ? (
                                <span>{task.deadlineLabel}</span>
                              ) : null}
                              {task.slotsLabel ? (
                                <span className="inline-flex items-center gap-1">
                                  <Clock className="size-3" />
                                  <span>执行时段 {task.slotsLabel}</span>
                                </span>
                              ) : null}
                            </div>
                          ) : null}
                        </div>
                      </AppLink>
                    </li>
                  ))}
                </ul>
                {todayState.totalCount > 8 ? (
                  <p className="mt-3 border-t border-line-subtle pt-3 text-xs text-ink-muted">
                    已显示前 8 项，共 {todayState.totalCount} 项。
                  </p>
                ) : null}
              </>
            )}
          </CardContent>
        </Card>

        <Card aria-labelledby="recent-heading">
          <CardHeader>
            <CardTitle id="recent-heading">
              <Wallet className="size-4 text-accent" />
              <span>最近记录</span>
              {recentState.offline ? (
                <Badge variant="warning">离线副本</Badge>
              ) : null}
            </CardTitle>
            <AppLink
              href="/finance"
              className="inline-flex items-center gap-1 text-xs font-medium text-accent transition-colors hover:text-accent-hover"
            >
              <span>全部流水</span>
              <ArrowRight className="size-3.5" />
            </AppLink>
          </CardHeader>
          <CardContent>
            {recentState.loading ? (
              <div className="space-y-3">
                <Skeleton className="h-14 w-full rounded-lg" />
                <Skeleton className="h-14 w-full rounded-lg" />
                <Skeleton className="h-14 w-full rounded-lg" />
              </div>
            ) : !session ? (
              <EmptyState
                icon={<Wallet />}
                title="登录后查看最近更新的记账流水"
                description="严格按精确整数金额与原币种展示，不跨币种相加。"
              />
            ) : recentState.error ? (
              <EmptyState
                icon={<Wallet />}
                title="未能读取最近流水"
                description={recentState.error}
                action={
                  recentState.offline ? (
                    <Button variant="outline" size="sm" asChild>
                      <AppLink href="/finance">打开记账副本</AppLink>
                    </Button>
                  ) : (
                    <Button variant="outline" size="sm" onClick={triggerRefresh}>
                      重试
                    </Button>
                  )
                }
              />
            ) : recentState.records.length === 0 ? (
              <EmptyState
                icon={<ReceiptText />}
                title="还没有记账流水"
                description="记录第一笔收入或支出后将在这里显示。"
              />
            ) : (
              <>
                <ul className="divide-y divide-line-subtle/80">
                  {recentState.records.map((entry) => {
                    const data = entry.data;
                    const kindLabel = FINANCE_KIND_LABELS[data.kind];
                    const href = referenceHref("finance", entry.id) ?? "/finance";
                    return (
                      <li key={entry.id} className="py-3 first:pt-0 last:pb-0">
                        <AppLink
                          href={href}
                          className="group -mx-2 flex flex-wrap items-start justify-between gap-3 rounded-lg px-2 py-1.5 transition-colors hover:bg-surface-hover"
                        >
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-[13px] font-medium text-ink group-hover:text-white">
                              {data.category || kindLabel}
                            </p>
                            <p className="mt-1 truncate text-xs text-ink-muted tabular-nums">
                              {data.date} · {kindLabel}
                              {data.note ? ` · ${data.note}` : ""}
                            </p>
                          </div>
                          <div className="flex shrink-0 flex-col items-end gap-0.5 text-right text-[13px] font-medium tabular-nums">
                            {data.from ? (
                              <span className="text-danger">
                                − {formatExactAmount(data.from.amount)}{" "}
                                <span className="text-xs font-normal text-ink-muted">
                                  {recentState.currencies[data.from.endpoint] ?? ""}
                                </span>
                              </span>
                            ) : null}
                            {data.to ? (
                              <span className="text-success">
                                + {formatExactAmount(data.to.amount)}{" "}
                                <span className="text-xs font-normal text-ink-muted">
                                  {recentState.currencies[data.to.endpoint] ?? ""}
                                </span>
                              </span>
                            ) : null}
                          </div>
                        </AppLink>
                      </li>
                    );
                  })}
                </ul>
                {recentState.hasMore ? (
                  <p className="mt-3 border-t border-line-subtle pt-3 text-xs text-ink-muted">
                    显示最近 5 笔更新记录。
                  </p>
                ) : null}
              </>
            )}
          </CardContent>
        </Card>
      </div>

      <section aria-labelledby="modules-heading" className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2
            id="modules-heading"
            className="text-xs font-medium tracking-wider text-ink-muted"
          >
            模块入口
          </h2>
          {session?.offline ? (
            <span className="text-xs text-warning">
              离线时可直接进入已缓存模块查看本机副本
            </span>
          ) : null}
        </div>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-5">
          {MODULE_LINKS.map((item) => {
            const Icon = item.icon;
            return (
              <AppLink
                key={item.href}
                href={item.href}
                className="group flex flex-col gap-2 rounded-xl border border-line-subtle bg-surface p-4 transition-all hover:border-line-strong hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
              >
                <div className="flex items-center justify-between">
                  <span className="flex size-8 items-center justify-center rounded-lg border border-line-subtle bg-elevated text-ink-secondary transition-colors group-hover:border-accent/35 group-hover:bg-accent-soft group-hover:text-accent">
                    <Icon className="size-4" />
                  </span>
                  <ArrowRight className="size-3.5 text-ink-muted transition-transform group-hover:translate-x-0.5 group-hover:text-accent" />
                </div>
                <div>
                  <p className="text-[13px] font-semibold text-ink">
                    {item.label}
                  </p>
                  <p className="mt-0.5 text-xs leading-relaxed text-ink-muted">
                    {item.description}
                  </p>
                </div>
              </AppLink>
            );
          })}
        </div>
      </section>
    </div>
  );
}
