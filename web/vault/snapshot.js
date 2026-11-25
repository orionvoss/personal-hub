import { validConflictReceipt, validVersionReceipt } from "/assets/shared/requests.js";
import { validId, validateHeader, validateItem } from "./crypto.js";
export function validateVault(snapshot, safe, fail) {
  const invalid = () => {
    throw fail ? fail("invalid_baseline") : new Error("密码库快照无效。");
  };
  if (
    !snapshot ||
    typeof snapshot !== "object" ||
    Array.isArray(snapshot) ||
    Object.keys(snapshot).sort().join("|") !== "data|deleted|id|kind|version" ||
    !validId(snapshot.id) ||
    !["header", "item"].includes(snapshot.kind) ||
    !Number.isSafeInteger(snapshot.version) ||
    snapshot.version < 1 ||
    typeof snapshot.deleted !== "boolean"
  )
    invalid();
  if (safe) safe(snapshot.version);
  if (snapshot.kind === "header") {
    if (snapshot.id !== "vault-header" || snapshot.deleted) invalid();
    validateHeader(snapshot.data);
  } else {
    if (snapshot.id === "vault-header") invalid();
    if (snapshot.deleted) {
      if (snapshot.data !== null) invalid();
    } else validateItem(snapshot.data);
  }
  return snapshot;
}
export function vaultState(own) {
  const header = own?.state.get("vault:vault-header") || null,
    items = [];
  for (const [key, value] of own?.state || []) {
    if (!key.startsWith("vault:")) continue;
    validateVault(value);
    if (value.kind === "item") items.push(value);
  }
  if (header) validateVault(header);
  if (
    items.some(
      (s) =>
        !s.deleted &&
        (!header ||
          s.data.vault_id !== header.data.vault_id ||
          s.data.key_id !== header.data.key_id),
    )
  )
    throw new Error("密码库条目与加密头不一致。");
  return { header, items };
}

export function validateVaultLinks(state) {
  const header = state.get("vault:vault-header");
  for (const [key, snapshot] of state) if (key.startsWith("vault:") && snapshot.kind === "item") {
    if (!header || header.kind !== "header" || header.deleted || (!snapshot.deleted &&
      (snapshot.data.vault_id !== header.data.vault_id || snapshot.data.key_id !== header.data.key_id)))
      throw new Error("密码库密文基线与加密头不一致。");
  }
}

export const vaultSync = {
  entities: { vault: validateVault },
  linkValidators: [validateVaultLinks],
};

export function validVaultReceipt(item, data) {
  const [, area, target, conflictId] = item.path.split("/");
  if (area !== "vault") return false;
  if (target === "conflicts") return validConflictReceipt(item, data, "vault");
  const expectedId = target === "header" ? "vault-header" : (item.body.id ?? conflictId);
  return validVersionReceipt(data, "vault", expectedId, item.body.base_version);
}

export const vaultConflictRedirect = {
  href: "/vault#conflicts",
  linkText: "前往密码库解锁并处理",
  description: "密码库候选须在专用网页本地解密；此处仅显示对象身份和版本。",
};
