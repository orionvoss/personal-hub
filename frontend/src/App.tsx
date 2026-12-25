import { RouterProvider } from "./app/router";
import { WorkbenchShell } from "./components/shell/WorkbenchShell";
import { HubProvider } from "./core/hub-context";
import { HomePage } from "./pages/HomePage";

export function App() {
  return (
    <HubProvider>
      <RouterProvider>
        <WorkbenchShell pageTitle="工作台">
          <HomePage />
        </WorkbenchShell>
      </RouterProvider>
    </HubProvider>
  );
}
