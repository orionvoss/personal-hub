import { timeOffline, timeReferences } from "/assets/time/snapshot.js";
import { mailReferences } from "/assets/mail/snapshot.js";
import { createReferenceTools } from "/assets/shared/references.js";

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

const materialReferences = [
  {
    kind: "material",
    label: "资料",
    href: (id) => "/materials?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle: (snapshot) => (snapshot.data || snapshot).title,
  },
];

const offlinePolicies = [timeOffline, financeOffline];

export { financeOffline, financeReferences };

export const homeOffline = {
  isCacheable(url, method) {
    return (method === "GET" && url.pathname === "/finance/recent") || offlinePolicies.some((policy) => policy.isCacheable(url, method));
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
  [...timeReferences, ...financeReferences, ...mailReferences, ...materialReferences],
  { defaultKind: "material" },
);
