import { timeSync, timeOffline, timeReferences } from "/assets/time/snapshot.js";
import { financeSync, financeOffline, financeReferences } from "/assets/finance/snapshot.js";
import { mailSync, mailReferences } from "/assets/mail/snapshot.js";
import { materialSync, materialReferences } from "/assets/material/snapshot.js";
import { vaultSync } from "/assets/vault/snapshot.js";
import { createReferenceTools } from "/assets/shared/references.js";

const syncModules = [timeSync, financeSync, mailSync, materialSync, vaultSync];
const offlinePolicies = [timeOffline, financeOffline];

export const syncSchema = {
  entities: Object.assign({}, ...syncModules.map((module) => module.entities)),
  linkValidators: syncModules.flatMap((module) => module.linkValidators),
};

export const homeOffline = {
  isCacheable(url, method) {
    return offlinePolicies.some((policy) => policy.isCacheable(url, method));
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
