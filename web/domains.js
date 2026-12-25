import { timeOffline, timeReferences } from "/assets/time/snapshot.js";
import { financeOffline, financeReferences } from "/assets/finance/snapshot.js";
import { mailReferences } from "/assets/mail/snapshot.js";
import { createReferenceTools } from "/assets/shared/references.js";

const materialReferences = [
  {
    kind: "material",
    label: "资料",
    href: (id) => "/materials?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle: (snapshot) => (snapshot.data || snapshot).title,
  },
];

const offlinePolicies = [timeOffline, financeOffline];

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
