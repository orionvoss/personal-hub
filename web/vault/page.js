import { localTimestamp } from "/assets/shared/preferences.js";
import { $ } from "/assets/shared/dom.js";
import { deriveVaultKey } from "/assets/shared/hub-key.js";
import { vaultIdleMinutes } from "/assets/shared/access.js";
import { initializeVault } from "./crypto.js";
import { vaultState } from "./snapshot.js";
import { createVaultSession, notice, show, on } from "./session.js";
import { createSecrets } from "./secrets.js";
import { createCipherDrafts } from "./drafts.js";
import { createEntries } from "./entries.js";
import { createVaultConflicts } from "./conflicts.js";
import { readPreference, writePreference } from "/assets/shared/preferences.js";
let secrets, entries, conflicts;
let material = null, setupTimer, setupExpires = 0;

function normalizeHiddenGrace(value) {
  if (value === "never" || value === null) return "never";
  if (value === 0 || value === "0") return 0;
  if (value === 15 || value === "15") return 15;
  if (value === 30 || value === "30") return 30;
  return "never";
}
let hiddenGrace = normalizeHiddenGrace(readPreference("vault-hidden-grace", "never"));
$("vault-hidden-grace").value = String(hiddenGrace);

const idleTimeoutChoices = [0, 5, 15, 30, 60];
let idleTimeout = vaultIdleMinutes();
$("vault-idle-timeout").value = String(idleTimeout);

function showUnlocked() {
  const hiddenText =
    hiddenGrace === "never"
      ? "切屏不锁"
      : hiddenGrace
        ? "隐藏 " + hiddenGrace + " 秒后锁定"
        : "隐藏时立即锁定";
  $("lock-status").textContent =
    (idleTimeout ? idleTimeout + " 分钟无操作会锁定 · " : "") + hiddenText;
}
function lockVault(reason) {
  secrets.lock(reason);
  io.access.lockVault().catch(show);
}

const io = createVaultSession({
  controls,
  clearSecrets: (reason) => secrets?.lock(reason),
  snapshotsChanged: (own) => secrets?.snapshotsChanged(own),
  reset: () => {
    entries?.reset();
    conflicts?.reset();
    $("vault-count").textContent = "";
    $("lock-status").textContent = "登录后读取密文状态。";
  },
  async afterLogin(own, loginKey) {
    const token = document.hidden && hiddenGrace !== "never" ? null : secrets.ticket(false);
    if (!token) return;
    // Reading or binding a stored CryptoKey may fail on a browser without clone support.
    const key = await io.access.takeVaultKey(own).catch(() => {
      if (secrets.valid(token)) feedback("无法读取自动解锁密钥，请使用原 Hub 访问密钥。", true);
      return null;
    }) ?? loginKey;
    if (!key || !secrets.valid(token)) return;
    material = key;
    if (!own.state.has("vault:vault-header") || io.pending) {
      // A key awaiting creation or a frozen request still has an idle deadline.
      setupExpires = idleTimeout ? Date.now() + idleTimeout * 60000 : Infinity;
      if (idleTimeout) setupTimer = setTimeout(() => lockVault("验证已过期，请重新输入访问密钥。"), idleTimeout * 60000);
      $("lock-status").textContent = io.pending ? "请先核对未确认请求。" : "已验证本次登录。";
    }
  },
  async refreshed() {
    const own = io.session;
    if (!own) return;
    const state = vaultState(own);
    secrets.snapshotsChanged(own);
    if (secrets.unlocked) await secrets.reload();
    else if (material && state.header && !io.pending) {
      // Covers initial login and a confirmed creation, including an exact retry.
      const token = secrets.ticket(false);
      try {
        await unlock(material, token);
      } catch (error) {
        if (secrets.valid(token)) {
          lockVault("密码库保持锁定。");
          feedback(error.message, true);
        }
      }
    }
    if (own !== io.session) return;
    const count = state.header ? state.items.filter((s) => !s.deleted).length + " 个加密条目" : "";
    const offline = own.offline
      ? "离线副本，缓存截至 " + (own.cachedAt ? localTimestamp(own.cachedAt) : "未知") + "，登录未验证"
      : "";
    $("vault-count").textContent = [count, offline].filter(Boolean).join(" · ");
    await entries.renderDrafts();
    controls();
  },
  async confirmed(result, item) {
    entries.confirmed(result, item);
  },
  rejected(error, item) {
    entries.rejected(error, item);
    notice(
      error.code === "version_conflict"
        ? "并发修改已保留密文候选。请打开密码库冲突后手动比较。"
        : error.message,
      true,
    );
  },
});
secrets = createSecrets(io, {
  hiddenGrace: () => (hiddenGrace === "never" ? null : hiddenGrace),
  idleMinutes: () => idleTimeout,
  expire: lockVault,
  activity: io.access.updateLease,
  show,
  cleared(reason) {
    const active = document.activeElement;
    const moveFocus = active === $("lock-now") || $("vault-unlocked").contains(active) ||
      $("entry-dialog").contains(active);
    entries?.reset();
    material = null;
    clearTimeout(setupTimer);
    setupExpires = 0;
    feedback("");
    conflicts?.clearSecrets();
    $("unlock-key").value = "";
    $("vault-unlocked").hidden = true;
    $("lock-status").textContent = reason;
    controls();
    if (moveFocus && !$("unlock-panel").hidden)
      ($("unlock-key").disabled ? $("unlock-heading") : $("unlock-key")).focus();
    entries?.renderDrafts().catch(show);
  },
  changed() {
    entries?.render();
    showUnlocked();
    controls();
  },
});
io.access.onVaultLock(() => secrets.lock("密码库已在其他标签页锁定。"));
const drafts = createCipherDrafts(io);
entries = createEntries({ io, secrets, drafts });
conflicts = createVaultConflicts({ io, secrets });
function controls() {
  const own = io.session,
    header = own?.state.get("vault:vault-header"),
    transient = io.busy || io.accessing || io.preparing || own?.syncing,
    busy = transient || !!io.pending;
  const ready = !!own && !own.syncIncomplete,
    unlocked = !!secrets?.unlocked;
  const state = !own ? "guest" : unlocked ? "unlocked" : header ? "locked" : "setup";
  $("vault-state").dataset.state = state;
  const label = { guest: "等待登录", setup: "尚未创建", locked: "已锁定", unlocked: "已解锁" }[state];
  if ($("vault-state-label").textContent !== label) $("vault-state-label").textContent = label;
  const needKey = !!header || !material;
  $("unlock-panel").hidden = !own || unlocked || io.accessing;
  $("unlock-heading").textContent = header ? "解锁密码库" : "创建密码库";
  $("unlock-description").textContent = header
    ? "使用登录 Hub 的同一把访问密钥。解锁在本机完成，离线时也能查看已同步的密文。"
    : own?.offline ? "首次创建需要联网。"
    : needKey ? "请先验证登录 Hub 的访问密钥，再创建密码库。"
    : "将用本次登录的访问密钥加密，无需另设密码。请妥善保管密钥，遗失后无法恢复。";
  $("unlock-key-field").hidden = !needKey;
  $("unlock-key").disabled = !needKey || busy || (!header && !!own?.offline);
  $("unlock").textContent = header ? "在本机解锁" : needKey ? "验证并创建密码库" : "创建密码库";
  $("unlock").disabled = !ready || busy || (!header && (own.offline || own.baseline));
  $("vault-unlocked").hidden = !unlocked;
  $("lock-now").hidden = !unlocked && !material;
  $("lock-now").textContent = unlocked ? "立即锁定" : "清除本次验证";
  $("reconnect-online").disabled = !own || transient;
  entries?.controls();
  conflicts?.controls();
}
function feedback(text, error = false) {
  $("unlock-feedback").textContent = text;
  $("unlock-feedback").classList.toggle("error", error);
}

async function unlock(key, token) {
  await secrets.unlock(key);
  if (!secrets.valid(token) || !secrets.unlocked) return;
  clearTimeout(setupTimer);
  setupExpires = 0;
  material = null;
  feedback("");
}

async function submitGate() {
  if ($("unlock").disabled) return;
  let input = $("unlock-key").value.trim();
  $("unlock-key").value = "";
  // An existing cookie cannot verify a typed key. For the first envelope
  // require a fresh successful login before encrypting with that input.
  if (!io.session.state.has("vault:vault-header") && !material) {
    await io.login(input);
    if (!io.session || !material || secrets.unlocked || $("unlock").disabled) return;
  }

  const own = io.session, token = secrets.ticket(false);
  const creating = !token.headerVersion;
  feedback(creating ? "正在创建密码库…" : "正在本机解锁…");
  io.preparing = true;
  io.lock();
  let data;
  try {
    if (creating) {
      if (!material || Date.now() >= setupExpires) {
        lockVault("创建会话已过期，请重新验证访问密钥。");
        return;
      }
      const response = await io.api("/vault/header");
      secrets.assert(token);
      if (response.vault) {
        await io.refresh();
        return;
      }
      data = await initializeVault(material);
      secrets.assert(token);
    } else {
      const key = await deriveVaultKey(input);
      input = "";
      secrets.assert(token);
      await unlock(key, token);
      if (secrets.valid(token) && secrets.unlocked && !own.offline) {
        const stored = await io.access.rememberVaultKey(key, own, () => secrets.valid(token));
        if (!secrets.valid(token)) return;
        if (!stored) { notice("已在本页解锁。浏览器无法保存自动解锁密钥。"); return; }
      }
      if (secrets.valid(token) && secrets.unlocked)
        notice(own.offline ? "已在本机解锁离线副本，登录尚未验证。" : "密码库已在本机解锁。");
    }
  } finally {
    if (own === io.session) {
      io.preparing = false;
      io.lock();
    }
  }

  if (!data || !secrets.valid(token)) return;
  const result = await io.commit("/vault/header", "POST", {
    request_id: crypto.randomUUID(), base_version: 0, data,
  });
  if (own !== io.session) return;
  if (!result) {
    feedback(io.writeResultUnknown() ? "创建结果待确认，请原样重试未确认请求。" : "创建未完成，请查看状态后重试。", true);
    return;
  }
  if (!own.state.has("vault:vault-header")) feedback("创建已确认，请联网同步后解锁。");
}

on("unlock-form", "submit", async (event) => {
  event.preventDefault();
  try {
    await submitGate();
  } catch (error) {
    if (io.session && !secrets.unlocked) feedback(error.message, true);
  } finally {
    if (io.session && document.activeElement === document.body)
      (secrets.unlocked ? $("new-entry") : $("unlock-key")).focus();
  }
});

on("lock-now", "click", () => lockVault(secrets.unlocked ? undefined : "已清除本次验证，请重新输入访问密钥。"));
on("vault-hidden-grace", "change", () => {
  const raw = $("vault-hidden-grace").value;
  if (!["never", "0", "15", "30"].includes(raw)) return;
  hiddenGrace = normalizeHiddenGrace(raw);
  writePreference("vault-hidden-grace", hiddenGrace);
  if (secrets.unlocked) showUnlocked();
});
on("vault-idle-timeout", "change", () => {
  const selected = Number($("vault-idle-timeout").value);
  if (!idleTimeoutChoices.includes(selected)) return;
  idleTimeout = selected;
  writePreference("vault-idle-minutes", idleTimeout);
  secrets.touch();
  if (secrets.unlocked) showUnlocked();
});
io.lock();
