import { timeSync, timeOffline, timeReferences } from "/assets/time/snapshot.js";
import * as timeConflict from "/assets/time/conflict-data.js";
import { financeSync, financeOffline, financeReferences } from "/assets/finance/snapshot.js";
import * as financeConflict from "/assets/finance/conflict-data.js";
import { mailSync, mailReferences, mailConflictRedirect } from "/assets/mail/snapshot.js";
import { materialSync, materialReferences, materialConflictRedirect } from "/assets/material/snapshot.js";
import { vaultSync, vaultConflictRedirect } from "/assets/vault/snapshot.js";
import { createReferenceTools } from "/assets/shared/references.js";

const syncModules = [timeSync, financeSync, mailSync, materialSync, vaultSync];
const offlinePolicies = [timeOffline, financeOffline];

export const syncSchema = {
  entities: Object.assign({}, ...syncModules.map((module) => module.entities)),
  linkValidators: syncModules.flatMap((module) => module.linkValidators),
};

export const conflictConfig = {
  adapters: [timeConflict, financeConflict],
  redirects: {
    material: materialConflictRedirect,
    mail: mailConflictRedirect,
    vault: vaultConflictRedirect,
  },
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
