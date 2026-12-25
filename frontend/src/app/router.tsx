import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type AnchorHTMLAttributes,
  type MouseEvent,
  type ReactNode,
} from "react";

export const SPA_ROUTES = new Set<string>(["/"]);

export const LEGACY_ROUTES = new Set<string>([
  "/calendar",
  "/finance",
  "/materials",
  "/mail",
  "/probe",
]);

export function isSpaPath(href: string): boolean {
  try {
    const url = new URL(href, window.location.origin);
    if (url.origin !== window.location.origin) return false;
    return SPA_ROUTES.has(url.pathname) && !url.search && !url.hash;
  } catch {
    return false;
  }
}

interface RouterContextValue {
  pathname: string;
  navigate: (href: string, options?: { replace?: boolean }) => void;
}

const RouterContext = createContext<RouterContextValue | null>(null);

export function RouterProvider({ children }: { children: ReactNode }) {
  const [pathname, setPathname] = useState(() => window.location.pathname);

  useEffect(() => {
    const onPopState = () => {
      const next = window.location.pathname;
      if (!SPA_ROUTES.has(next)) {
        window.location.reload();
        return;
      }
      setPathname(next);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const navigate = useCallback(
    (href: string, options?: { replace?: boolean }) => {
      if (isSpaPath(href)) {
        if (options?.replace) {
          window.history.replaceState(null, "", href);
        } else {
          window.history.pushState(null, "", href);
        }
        setPathname(new URL(href, window.location.origin).pathname);
        return;
      }
      if (options?.replace) {
        window.location.replace(href);
      } else {
        window.location.assign(href);
      }
    },
    [],
  );

  const value = useMemo<RouterContextValue>(
    () => ({ pathname, navigate }),
    [pathname, navigate],
  );

  return (
    <RouterContext.Provider value={value}>{children}</RouterContext.Provider>
  );
}

export function useRouter(): RouterContextValue {
  const ctx = useContext(RouterContext);
  if (!ctx) throw new Error("useRouter must be used within RouterProvider");
  return ctx;
}

export interface AppLinkProps extends AnchorHTMLAttributes<HTMLAnchorElement> {
  href: string;
}

export function AppLink({ href, onClick, target, ...props }: AppLinkProps) {
  const { navigate } = useRouter();

  const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(event);
    if (
      event.defaultPrevented ||
      target === "_blank" ||
      event.button !== 0 ||
      event.metaKey ||
      event.ctrlKey ||
      event.shiftKey ||
      event.altKey
    ) {
      return;
    }
    if (isSpaPath(href)) {
      event.preventDefault();
      navigate(href);
    }
  };

  return <a href={href} target={target} onClick={handleClick} {...props} />;
}
