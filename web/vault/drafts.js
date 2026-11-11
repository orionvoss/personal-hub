import { validateItem, validId } from "./crypto.js";
import { validateVault } from "./snapshot.js";
// This store deliberately has no form/title/plaintext capture adapter.
export function createCipherDrafts(io) {
  function validate(record) {
    if (
      record?.kind !== "vault-cipher" ||
      !validId(record.id) ||
      !validId(record.entityId) ||
      !Number.isSafeInteger(record.revision) ||
      record.revision < 1 ||
      typeof record.deleted !== "boolean" ||
      typeof record.savedAt !== "string"
    )
      throw new Error("本机密码库草稿格式无效。");
    if (record.baseSnapshot) {
      validateVault(record.baseSnapshot);
      if (record.baseSnapshot.kind !== "item" || record.baseSnapshot.id !== record.entityId)
        throw new Error("本机草稿基准不一致。");
    }
    if (record.deleted) {
      if (record.candidate !== null || !record.baseSnapshot) throw new Error("删除草稿无效。");
    } else validateItem(record.candidate);
    if (
      Object.keys(record).sort().join("|") !==
      "baseSnapshot|candidate|deleted|entityId|id|kind|revision|savedAt"
    )
      throw new Error("本机草稿含不支持字段。");
    return record;
  }
  async function list() {
    const own = io.session;
    if (!own) return [];
    const saved = await io.access.load();
    if (own !== io.session || saved.client?.id !== own.clientId) return [];
    return saved.drafts.filter((record) => record.kind === "vault-cipher").map(validate);
  }
  async function save({ id, entityId, baseSnapshot, candidate, deleted = false }, guard) {
    const own = io.session;
    if (!own) throw new Error("请先接入。");
    // Clone only this closed ciphertext schema before joining the persistence queue.
    const value = structuredClone({
      id,
      kind: "vault-cipher",
      revision: 1,
      entityId,
      baseSnapshot: baseSnapshot || null,
      candidate,
      deleted,
      savedAt: new Date().toISOString(),
    });
    validate(value);
    let result;
    await io.access.updateState((saved) => {
      if (own !== io.session || !guard()) throw new Error("加密草稿保存已取消。");
      const prior = saved.drafts.find((r) => r.id === id);
      value.revision = (prior?.revision || 0) + 1;
      validate(value);
      const drafts = saved.drafts.filter((r) => r.id !== id).concat(value);
      if (drafts.length > 256 || new TextEncoder().encode(JSON.stringify(drafts)).length > 33554432)
        throw new Error("本机草稿已达上限，请核对后删除不再需要的草稿。");
      result = value;
      return { ...saved, drafts };
    }, own.clientId);
    return result;
  }
  async function remove(id, revision) {
    const own = io.session;
    if (!own) return;
    await io.access.updateState(
      (saved) => ({
        ...saved,
        drafts: saved.drafts.filter((r) => r.id !== id || r.revision !== revision),
      }),
      own.clientId,
    );
  }
  return { list, save, remove, validate };
}
