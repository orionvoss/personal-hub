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

export const SPA_ROUTES = new Set<string>([
  "/",
  "/materials",
  "/finance",
  "/calendar",
  "/mail",
]);

export const LEGACY_ROUTES = new Set<string>(["/probe"]);

export function isSpaPath(href: string): boolean {
  try {
    const url = new URL(href, window.location.origin);
    if (url.origin !== window.location.origin) return false;
    return SPA_ROUTES.has(url.pathname);
  } catch {
    return false;
  }
}

interface RouterLocation {
  pathname: string;
  search: string;
  hash: string;
  locationKey: number;
}

interface RouterContextValue extends RouterLocation {
  navigate: (href: string, options?: { replace?: boolean }) => void;
}

const RouterContext = createContext<RouterContextValue | null>(null);

function readLocation(locationKey: number): RouterLocation {
  return {
    pathname: window.location.pathname,
    search: window.location.search,
    hash: window.location.hash,
    locationKey,
  };
}

export function RouterProvider({ children }: { children: ReactNode }) {
  const [location, setLocation] = useState<RouterLocation>(() => readLocation(0));

  useEffect(() => {
    const onPopState = () => {
      if (!SPA_ROUTES.has(window.location.pathname)) {
        window.location.reload();
        return;
      }
      setLocation((prev) => readLocation(prev.locationKey + 1));
    };
    const onHashChange = () => {
      if (!SPA_ROUTES.has(window.location.pathname)) return;
      setLocation((prev) =>
        prev.hash === window.location.hash &&
        prev.pathname === window.location.pathname &&
        prev.search === window.location.search
          ? prev
          : readLocation(prev.locationKey + 1),
      );
    };
    window.addEventListener("popstate", onPopState);
    window.addEventListener("hashchange", onHashChange);
    return () => {
      window.removeEventListener("popstate", onPopState);
      window.removeEventListener("hashchange", onHashChange);
    };
  }, []);

  const navigate = useCallback(
    (href: string, options?: { replace?: boolean }) => {
      if (isSpaPath(href)) {
        const url = new URL(href, window.location.origin);
        const nextUrl = `${url.pathname}${url.search}${url.hash}`;
        if (options?.replace) {
          window.history.replaceState(window.history.state, "", nextUrl);
        } else {
          window.history.pushState(null, "", nextUrl);
        }
        setLocation((prev) => ({
          pathname: url.pathname,
          search: url.search,
          hash: url.hash,
          locationKey: prev.locationKey + 1,
        }));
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
    () => ({
      pathname: location.pathname,
      search: location.search,
      hash: location.hash,
      locationKey: location.locationKey,
      navigate,
    }),
    [location, navigate],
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
