import { createReferenceTools } from "/assets/shared/references.js";

const timeOffline = {
  isCacheable(url, method = "GET") {
    if (method === "POST") {
      return url.pathname === "/calendar/resolve-time" && !url.search;
    }
    return (
      method === "GET" &&
      /^\/(?:todos(?:\/[\w-]+)?|projects(?:\/[\w-]+)?|events(?:\/[\w-]+)?|event-series(?:\/[\w-]+(?:\/exceptions|\/instances\/\d+)?)?|todo-series(?:\/(?:occurrences|[\w-]+))?)$/.test(
        url.pathname,
      )
    );
  },
  readSnapshot(own, url, deletedSnapshot) {
    const match =
      /^\/(todos|projects|events|event-series|todo-series)\/([\w-]+)$/.exec(
        url.pathname,
      );
    if (match) {
      const type = {
        todos: "todo",
        projects: "project",
        events: "event",
        "event-series": "series",
        "todo-series": "todo_series",
      }[match[1]];
      const snapshot = own.state.get(type + ":" + match[2]);
      if (!snapshot) return null;
      if (snapshot.deleted) return deletedSnapshot;
      const response = { [type]: structuredClone(snapshot) };
      if (type === "todo_series") {
        response.rule_locked =
          !!snapshot.data.ended_on ||
          [...own.state.values()].some(
            (item) => item.source?.series_id === snapshot.id,
          );
      }
      return response;
    }
    if (url.pathname === "/projects") {
      return {
        projects: [...own.state.entries()]
          .filter(([key, value]) => key.startsWith("project:") && !value.deleted)
          .map(([, value]) => structuredClone(value)),
      };
    }
    if (url.pathname === "/todos") {
      return {
        todos: [...own.state.entries()]
          .filter(([key, value]) => key.startsWith("todo:") && !value.deleted)
          .map(([, value]) => structuredClone(value)),
      };
    }
    return null;
  },
};

const timeReferences = [
  {
    kind: "todo",
    label: "日程任务",
    href: (id) => "/calendar?" + new URLSearchParams({ open: "todo", id }),
    cachedTitle: (s) => (s.data || s).title,
  },
  {
    kind: "project",
    label: "项目／时期",
    href: (id) => "/calendar?" + new URLSearchParams({ open: "project", id }),
    cachedTitle: (s) => (s.data || s).title,
  },
  {
    kind: "event",
    label: "事件",
    href: (id) => "/calendar?" + new URLSearchParams({ open: "event", id }),
    cachedTitle: (s) => (s.data || s).title,
  },
];

const financeOffline = {
  isCacheable(url, method = "GET") {
    return (
      method === "GET" &&
      /^\/finance\/(?:accounts|transactions|categories|month|bill-periods|entries\/[\w-]+|bills(?:\/[\w-]+\/periods\/\d{4}-\d{2})?)$/.test(
        url.pathname,
      )
    );
  },
  readSnapshot(own, url, deletedSnapshot) {
    const match = /^\/finance\/entries\/([\w-]+)$/.exec(url.pathname);
    if (!match) return null;
    const snapshot = own.state.get("finance:" + match[1]);
    return snapshot?.deleted
      ? deletedSnapshot
      : snapshot
        ? { finance: structuredClone(snapshot) }
        : null;
  },
};

const financeReferences = [
  {
    kind: "finance",
    label: "记账",
    href: (id) => "/finance?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle(snapshot) {
      const data = snapshot.data || snapshot;
      return (
        data.name ||
        data.terms?.name ||
        data.revisions?.at(-1)?.terms?.name ||
        { budget: "月预算", bill_period: "账期" }[snapshot.kind]
      );
    },
  },
];

const mailReferences = [
  {
    kind: "mail",
    label: "邮件",
    href: (id) => "/mail?" + new URLSearchParams({ open: "object", id }),
    cachedTitle(snapshot) {
      const data = snapshot.data || snapshot;
      return (
        data.subject ||
        data.display_name ||
        data.label ||
        data.name ||
        { folder: "邮件文件夹", account: "邮箱" }[snapshot.kind]
      );
    },
  },
];

const materialReferences = [
  {
    kind: "material",
    label: "资料",
    href: (id) => "/materials?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle: (snapshot) => (snapshot.data || snapshot).title,
  },
];

const offlinePolicies = [timeOffline, financeOffline];

export { timeOffline, timeReferences, financeOffline, financeReferences, mailReferences };

export const homeOffline = {
  isCacheable(url, method) {
    return (
      (method === "GET" && url.pathname === "/finance/recent") ||
      offlinePolicies.some((policy) => policy.isCacheable(url, method))
    );
  },
  readSnapshot(own, url, deletedSnapshot) {
    for (const policy of offlinePolicies) {
      const snapshot = policy.readSnapshot?.(own, url, deletedSnapshot);
      if (snapshot) return snapshot;
    }
    return null;
  },
};

export const {
  referenceKinds,
  referenceHref,
  searchReferences,
  createReferenceList,
  createReferencePicker,
} = createReferenceTools(
  [
    ...timeReferences,
    ...financeReferences,
    ...mailReferences,
    ...materialReferences,
  ],
  { defaultKind: "material" },
);
