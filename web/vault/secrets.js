import { unlockVault, decryptItem } from "./crypto.js";
import { vaultState } from "./snapshot.js";
// This object is never passed to access.save/updateState or a network request.
export function createSecrets(io, { cleared, changed, hiddenGrace, idleMinutes = () => 0, expire, activity, show }) {
  let epoch = 0,
    key = null,
    header = null,
    owner = null,
    deadline = 0,
    loadSerial = 0,
    hiddenUntil = 0,
    hiddenTimer = null;
  let entries = new Map();
  function idleMs() {
    const minutes = Number(idleMinutes());
    return minutes > 0 ? minutes * 60000 : Infinity;
  }
  function hidesLock() {
    return hiddenGrace() !== null;
  }
  function lock(reason = "密码库已锁定；已加密保存的草稿仍保留。") {
    epoch++;
    loadSerial++;
    key = null;
    header = null;
    owner = null;
    deadline = 0;
    hiddenUntil = 0;
    clearTimeout(hiddenTimer);
    hiddenTimer = null;
    entries.clear();
    entries = new Map();
    cleared(reason);
  }
  function check() {
    if (key) snapshotsChanged(io.session);
    if (key && document.hidden && !hiddenUntil && hidesLock()) beginHidden();
    if (key && (Date.now() >= deadline || (hiddenUntil && Date.now() >= hiddenUntil)))
      expire("密码库已自动锁定；请重新输入 Hub 访问密钥。");
    return !!key;
  }
  function ticket(requireUnlocked = true) {
    check();
    if (!io.session || (document.hidden && hidesLock()) || (requireUnlocked && !key))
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
      (!document.hidden || !hidesLock()) &&
      token.headerVersion === (io.session?.state.get("vault:vault-header")?.version ?? 0)
    );
  }
  function assert(token) {
    if (!valid(token)) throw new Error("操作已因锁定或会话变化而取消。");
  }
  async function reload() {
    if (!check() || (document.hidden && hidesLock())) return;
    const token = ticket(),
      serial = ++loadSerial,
      local = new Map(),
      source = vaultState(io.session);
    let altered = false;
    for (const snapshot of source.items) {
      if (snapshot.deleted) continue;
      if (!valid(token) || serial !== loadSerial) return;
      const previous = entries.get(snapshot.id);
      if (previous?.snapshot.version === snapshot.version) {
        local.set(snapshot.id, previous);
        continue;
      }
      altered = true;
      try {
        const plain = await decryptItem(key, header.data, snapshot.id, snapshot.data);
        if (!valid(token) || serial !== loadSerial) return;
        local.set(snapshot.id, { snapshot, plain });
      } catch (_) {
        if (!valid(token) || serial !== loadSerial) return;
        local.set(snapshot.id, { snapshot, error: true });
      }
    }
    if (!valid(token) || serial !== loadSerial) return;
    if (!altered && entries.size === local.size) return;
    entries = local;
    changed();
  }
  async function unlock(material) {
    const token = ticket(false),
      snapshot = vaultState(io.session).header;
    if (!snapshot) throw new Error("请先在线初始化密码库。");
    let unlocked = await unlockVault(material, snapshot.data);
    if (!valid(token)) {
      unlocked = null;
      throw new Error("解锁已取消，请保持页面可见后重试。");
    }
    key = unlocked;
    header = snapshot;
    owner = io.session;
    deadline = Date.now() + idleMs();
    changed();
    await reload();
  }
  function snapshotsChanged(own) {
    if (key && (own !== owner || own?.state.get("vault:vault-header")?.version !== header?.version))
      expire("加密头已变化，密码库立即锁定。请用 Hub 访问密钥重新解锁。");
  }
  function beginHidden() {
    if (hiddenUntil) return;
    const seconds = hiddenGrace();
    if (seconds === null) return;
    if (!key || !seconds) { expire("页面已隐藏，密码库已锁定。"); return; }
    // A brief grace retains the key. Work begun before hiding is cancelled.
    epoch++;
    loadSerial++;
    hiddenUntil = Date.now() + seconds * 1000;
    activity(hiddenUntil, deadline);
    hiddenTimer = setTimeout(check, seconds * 1000);
  }
  const touch = () => {
    if (check()) {
      deadline = Date.now() + idleMs();
      activity(hiddenUntil, deadline);
    }
  };
  window.addEventListener("pointerdown", touch, { passive: true });
  window.addEventListener("keydown", touch);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) beginHidden();
    else if (check()) {
      hiddenUntil = 0;
      activity(0, deadline);
      clearTimeout(hiddenTimer);
      hiddenTimer = null;
      void reload().catch(show);
    }
  });
  window.addEventListener("pagehide", () => lock("页面已关闭，密码库已锁定。"));
  setInterval(check, 1000);
  return {
    lock,
    check,
    touch,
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
