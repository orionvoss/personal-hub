import { lazy, Suspense, useEffect } from "react";
import { RouterProvider, useRouter } from "./app/router";
import { WorkbenchShell } from "./components/shell/WorkbenchShell";
import { Skeleton } from "./components/ui/skeleton";
import { HubProvider } from "./core/hub-context";
import { HomePage } from "./pages/HomePage";

const MaterialsPage = lazy(() =>
  import("./pages/MaterialsPage").then((m) => ({ default: m.MaterialsPage })),
);
const FinancePage = lazy(() =>
  import("./pages/FinancePage").then((m) => ({ default: m.FinancePage })),
);
const CalendarPage = lazy(() =>
  import("./pages/CalendarPage").then((m) => ({ default: m.CalendarPage })),
);
const MailPage = lazy(() =>
  import("./pages/MailPage").then((m) => ({ default: m.MailPage })),
);

function RouteFallback() {
  return (
    <div className="space-y-4">
      <Skeleton className="h-9 w-48 rounded-lg" />
      <Skeleton className="h-44 w-full rounded-xl" />
    </div>
  );
}

function ActiveRoute() {
  const { pathname } = useRouter();
  const isMaterials = pathname === "/materials";
  const isFinance = pathname === "/finance";
  const isCalendar = pathname === "/calendar";
  const isMail = pathname === "/mail";
  const pageTitle = isMaterials
    ? "资料"
    : isFinance
      ? "记账"
      : isCalendar
        ? "日程"
        : isMail
          ? "邮件"
          : "工作台";

  useEffect(() => {
    document.title = `${pageTitle} · Personal Hub`;
  }, [pageTitle]);

  return (
    <WorkbenchShell
      pageTitle={pageTitle}
      hidePendingBanner={isMaterials || isFinance || isCalendar || isMail}
    >
      <Suspense fallback={<RouteFallback />}>
        {isMaterials ? (
          <MaterialsPage />
        ) : isFinance ? (
          <FinancePage />
        ) : isCalendar ? (
          <CalendarPage />
        ) : isMail ? (
          <MailPage />
        ) : (
          <HomePage />
        )}
      </Suspense>
    </WorkbenchShell>
  );
}

export function App() {
  return (
    <RouterProvider>
      <HubProvider>
        <ActiveRoute />
      </HubProvider>
    </RouterProvider>
  );
}
