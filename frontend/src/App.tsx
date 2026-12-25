import { useEffect } from "react";
import { RouterProvider, useRouter } from "./app/router";
import { WorkbenchShell } from "./components/shell/WorkbenchShell";
import { HubProvider } from "./core/hub-context";
import { HomePage } from "./pages/HomePage";
import { MaterialsPage } from "./pages/MaterialsPage";

function ActiveRoute() {
  const { pathname } = useRouter();
  const isMaterials = pathname === "/materials";
  const pageTitle = isMaterials ? "资料" : "工作台";

  useEffect(() => {
    document.title = `${pageTitle} · Personal Hub`;
  }, [pageTitle]);

  return (
    <WorkbenchShell pageTitle={pageTitle} hidePendingBanner={isMaterials}>
      {isMaterials ? <MaterialsPage /> : <HomePage />}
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
