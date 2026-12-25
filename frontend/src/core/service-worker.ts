import type { ShellStatus } from "./types";

export interface ShellController {
  applyUpdate(): void;
  unsubscribe(): void;
}

let activeWorker: ServiceWorker | null = null;
let reloadRequested = false;
let initialized = false;
let currentStatus: ShellStatus = {
  state: "idle",
  message: "",
  hasUpdate: false,
};
const subscribers = new Set<(status: ShellStatus) => void>();

function emit(next: ShellStatus): void {
  currentStatus = next;
  for (const listener of subscribers) {
    listener(next);
  }
}

export function registerShellController(
  onStatus: (status: ShellStatus) => void,
): ShellController {
  subscribers.add(onStatus);

  const applyUpdate = () => {
    reloadRequested = true;
    if (activeWorker?.state === "installed") {
      activeWorker.postMessage({ type: "activate-saved-shell" });
    } else if (activeWorker?.state !== "activating") {
      window.location.reload();
    }
  };

  const unsubscribe = () => {
    subscribers.delete(onStatus);
  };

  if (initialized) {
    onStatus(currentStatus);
    return { applyUpdate, unsubscribe };
  }

  initialized = true;

  if (!globalThis.isSecureContext || !("serviceWorker" in navigator)) {
    emit({
      state: "unsupported",
      message: "当前环境不支持离线外壳缓存。",
      hasUpdate: false,
    });
    return { applyUpdate, unsubscribe };
  }

  let controlled = Boolean(navigator.serviceWorker.controller);

  const ready = () =>
    emit({
      state: "ready",
      message: "网页外壳已可离线打开；登录验证需要联网，本地数据由各页面管理。",
      hasUpdate: false,
    });

  const offer = (worker: ServiceWorker | null) => {
    activeWorker = worker;
    emit({
      state: "update-available",
      message: "网页外壳有更新。请先保存本页及其他标签的编辑，再重新载入。",
      hasUpdate: true,
    });
  };

  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (reloadRequested) window.location.reload();
    else if (controlled) offer(null);
    else ready();
    controlled = true;
  });

  navigator.serviceWorker
    .register("/service-worker.js", {
      scope: "/",
      updateViaCache: "none",
    })
    .then((result) => {
      if (result.waiting) offer(result.waiting);
      else if (result.active) ready();
      else {
        emit({
          state: "installing",
          message: "正在保存完整网页外壳；业务数据不进入网页外壳缓存。",
          hasUpdate: false,
        });
      }

      const watch = (worker: ServiceWorker | null) => {
        if (!worker) return;
        const changed = () => {
          if (worker.state === "installed" && navigator.serviceWorker.controller) {
            offer(worker);
          } else if (worker.state === "activated" && activeWorker) {
            offer(null);
          } else if (worker.state === "activated") {
            ready();
          } else if (worker.state === "redundant") {
            emit({
              state: "redundant",
              message: "网页外壳下载未完成。已有版本保留，联网后重新打开页面可重试。",
              hasUpdate: false,
            });
          }
        };
        worker.addEventListener("statechange", changed);
        changed();
      };

      watch(result.installing);
      result.addEventListener("updatefound", () => watch(result.installing));
      if (!result.installing && !result.waiting) {
        result.update().catch(() => {});
      }
    })
    .catch(() => {
      emit({
        state: "error",
        message: "网页外壳暂未保存成功。请联网后重新打开页面；当前编辑不会因此重载。",
        hasUpdate: false,
      });
    });

  return { applyUpdate, unsubscribe };
}
