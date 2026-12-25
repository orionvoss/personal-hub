import {
  Activity,
  CalendarDays,
  FileText,
  Home,
  Mail,
  Wallet,
  X,
} from "lucide-react";
import { AppLink, useRouter } from "@/app/router";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface NavItem {
  href: string;
  label: string;
  icon: typeof Home;
  description: string;
  migrated: boolean;
}

export const NAV_ITEMS: NavItem[] = [
  {
    href: "/",
    label: "工作台",
    icon: Home,
    description: "今日待办、最近流水与全局入口",
    migrated: true,
  },
  {
    href: "/calendar",
    label: "日程",
    icon: CalendarDays,
    description: "待办、重复任务、事件与项目规划",
    migrated: false,
  },
  {
    href: "/finance",
    label: "记账",
    icon: Wallet,
    description: "账户、流水、预算与周期账单",
    migrated: false,
  },
  {
    href: "/materials",
    label: "资料",
    icon: FileText,
    description: "笔记、文件附件与书签归档",
    migrated: false,
  },
  {
    href: "/mail",
    label: "邮件",
    icon: Mail,
    description: "只读收信、阅读与本地整理",
    migrated: false,
  },
  {
    href: "/probe",
    label: "探针",
    icon: Activity,
    description: "节点状态、延迟监测与服务检测",
    migrated: false,
  },
];

export function Sidebar({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const { pathname } = useRouter();

  return (
    <>
      {open ? (
        <div
          aria-hidden="true"
          onClick={onClose}
          className="fixed inset-0 z-40 bg-[#070a10]/70 backdrop-blur-[2px] lg:hidden"
        />
      ) : null}

      <aside
        id="hub-sidebar"
        aria-label="主导航栏"
        className={cn(
          "fixed inset-y-0 left-0 z-50 flex w-[224px] flex-col border-r border-line-subtle bg-sidebar",
          "transition-transform duration-200 ease-out lg:translate-x-0",
          open ? "translate-x-0" : "-translate-x-full",
        )}
      >
        <div className="flex h-[58px] shrink-0 items-center justify-between border-b border-line-subtle/70 px-4">
          <AppLink
            href="/"
            translate="no"
            className="flex items-center gap-2.5 rounded-lg py-1 pr-2 text-[15px] font-semibold tracking-tight text-ink transition-opacity hover:opacity-90"
          >
            <span className="flex size-7 items-center justify-center rounded-lg bg-accent text-[13px] font-bold text-accent-ink shadow-[0_1px_4px_rgba(139,149,255,0.35)]">
              P
            </span>
            <span>Personal Hub</span>
          </AppLink>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="关闭导航栏"
            onClick={onClose}
            className="lg:hidden"
          >
            <X />
          </Button>
        </div>

        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto px-3 py-4">
          <p className="mb-2 px-2.5 text-[11px] font-medium tracking-wider text-ink-muted">
            工作空间
          </p>
          <nav aria-label="模块导航" className="flex flex-col gap-1">
            {NAV_ITEMS.map((item) => {
              const Icon = item.icon;
              const active = pathname === item.href;
              return (
                <AppLink
                  key={item.href}
                  href={item.href}
                  aria-current={active ? "page" : undefined}
                  onClick={onClose}
                  className={cn(
                    "group relative flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] font-medium transition-colors",
                    "focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
                    active
                      ? "bg-accent-soft text-[#d4daff]"
                      : "text-ink-secondary hover:bg-surface-hover hover:text-ink",
                  )}
                >
                  {active ? (
                    <span
                      aria-hidden="true"
                      className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-accent"
                    />
                  ) : null}
                  <Icon
                    className={cn(
                      "size-4 shrink-0 transition-colors",
                      active
                        ? "text-accent"
                        : "text-ink-muted group-hover:text-ink-secondary",
                    )}
                  />
                  <span className="truncate">{item.label}</span>
                </AppLink>
              );
            })}
          </nav>

          <div className="mt-auto border-t border-line-subtle/80 pt-4">
            <div className="rounded-lg bg-surface/60 px-3 py-2.5">
              <p className="text-xs font-medium text-ink-secondary">
                个人单用户工作台
              </p>
              <p className="mt-0.5 text-[11px] text-ink-muted">
                日常所需，有序归位
              </p>
            </div>
          </div>
        </div>
      </aside>
    </>
  );
}
