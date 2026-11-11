import { unlockVault, decryptItem } from "./crypto.js";
import { vaultState } from "./snapshot.js";
// This object is never passed to access.save/updateState or a network request.
export function createSecrets(io, { cleared, changed }) {
  let epoch = 0,
    key = null,
    header = null,
    owner = null,
    deadline = 0,
    loadSerial = 0;
  let entries = new Map();
  function lock(reason = "密码库已锁定；已加密保存的草稿仍保留。") {
    epoch++;
    loadSerial++;
    key = null;
    header = null;
    owner = null;
    deadline = 0;
    entries.clear();
    entries = new Map();
    cleared(reason);
  }
  function check() {
    if (key && (document.hidden || Date.now() >= deadline || owner !== io.session))
      lock("密码库已自动锁定；请重新输入主密码。");
    return !!key;
  }
  function ticket(requireUnlocked = true) {
    check();
    if (!io.session || document.hidden || (requireUnlocked && !key))
      throw new Error("请先解锁密码库。");
    return {
      epoch,
      owner: io.session,
      headerVersion: io.session.state.get("vault:vault-header")?.version ?? 0,
    };
  }
  function valid(token) {
    check();
    return (
      token.epoch === epoch &&
      token.owner === io.session &&
      !document.hidden &&
      token.headerVersion === (io.session?.state.get("vault:vault-header")?.version ?? 0)
    );
  }
  function assert(token) {
    if (!valid(token)) throw new Error("操作已因锁定或会话变化而取消。");
  }
  async function reload() {
    if (!check()) return;
    const token = ticket(),
      serial = ++loadSerial,
      local = new Map(),
      source = vaultState(io.session);
    for (const snapshot of source.items) {
      if (snapshot.deleted) continue;
      assert(token);
      try {
        const plain = await decryptItem(key, header.data, snapshot.id, snapshot.data);
        assert(token);
        local.set(snapshot.id, { snapshot, plain });
      } catch (error) {
        assert(token);
        local.set(snapshot.id, { snapshot, error: true });
      }
      if (serial !== loadSerial) return;
    }
    assert(token);
    if (serial !== loadSerial) return;
    entries = local;
    changed();
  }
  async function unlock(password) {
    const token = ticket(false),
      snapshot = vaultState(io.session).header;
    if (!snapshot) throw new Error("请先在线初始化密码库。");
    let unlocked = await unlockVault(password, snapshot.data);
    if (!valid(token)) {
      unlocked = null;
      throw new Error("解锁已取消，请保持页面可见后重试。");
    }
    key = unlocked;
    header = snapshot;
    owner = io.session;
    deadline = Date.now() + 300000;
    changed();
    await reload();
  }
  function snapshotsChanged(own) {
    if (key && (own !== owner || own.state.get("vault:vault-header")?.version !== header?.version))
      lock("加密头已变化，密码库立即锁定。请用当前主密码重新解锁。");
  }
  const touch = () => {
    if (check()) deadline = Date.now() + 300000;
  };
  window.addEventListener("pointerdown", touch, { passive: true });
  window.addEventListener("keydown", touch);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) lock("页面已隐藏，密码库已锁定。");
    else check();
  });
  window.addEventListener("pagehide", () => lock("页面已关闭，密码库已锁定。"));
  setInterval(check, 1000);
  return {
    lock,
    check,
    ticket,
    valid,
    assert,
    unlock,
    reload,
    snapshotsChanged,
    get unlocked() {
      return check();
    },
    get key() {
      check();
      return key;
    },
    get header() {
      return header;
    },
    get entries() {
      check();
      return entries;
    },
  };
}
