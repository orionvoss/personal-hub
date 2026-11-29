import { $ } from "/assets/shared/dom.js";
import { requireCrypto, initializeVault, rewrapVault } from "./crypto.js";
import { vaultState, validateVault } from "./snapshot.js";
import { createVaultSession, notice, show, on } from "./session.js";
import { createSecrets } from "./secrets.js";
import { createCipherDrafts } from "./drafts.js";
import { createEntries } from "./entries.js";
import { createVaultConflicts } from "./conflicts.js";
import { readPreference, writePreference } from "/assets/shared/preferences.js";
let secrets,
  entries,
  conflicts,
  rewrapConflict = null;
const passwordFields = [
  "master-password",
  "initialize-password",
  "initialize-repeat",
  "current-password",
  "next-password",
  "next-repeat",
];
function normalizeHiddenGrace(value) {
  if (value === "never" || value === null) return "never";
  if (value === 0 || value === "0") return 0;
  if (value === 15 || value === "15") return 15;
  if (value === 30 || value === "30") return 30;
  return "never";
}
let hiddenGrace = normalizeHiddenGrace(readPreference("vault-hidden-grace", "never"));
$("vault-hidden-grace").value = String(hiddenGrace);

const idleTimeoutChoices = [5, 15, 30, 60];
let idleTimeout = Number(readPreference("vault-idle-minutes", 15));
if (!idleTimeoutChoices.includes(idleTimeout)) idleTimeout = 15;
$("vault-idle-timeout").value = String(idleTimeout);

function showUnlocked() {
  const hiddenText =
    hiddenGrace === "never"
      ? "切屏不锁"
      : hiddenGrace
        ? "隐藏 " + hiddenGrace + " 秒后锁定"
        : "隐藏时立即锁定";
  $("lock-status").textContent =
    "已解锁 · " + idleTimeout + " 分钟无操作会锁定 · " + hiddenText;
}
const io = createVaultSession({
  controls,
  clearSecrets: (reason) => secrets?.lock(reason),
  snapshotsChanged: (own) => secrets?.snapshotsChanged(own),
  reset: () => {
    entries?.reset();
    conflicts?.reset();
    $("vault-count").textContent = "登录后读取密文状态。";
  },
  async refreshed() {
    const own = io.session;
    if (!own) return;
    const state = vaultState(own);
    secrets.snapshotsChanged(own);
    if (secrets.unlocked) await secrets.reload();
    if (own !== io.session) return;
    $("vault-count").textContent =
      (state.header ? "已初始化 · 加密头版本 " + state.header.version : "尚未初始化") +
      " · " +
      state.items.filter((s) => !s.deleted).length +
      " 个加密条目" +
      (own.offline
        ? " · 离线副本，缓存截至 " +
          (own.cachedAt ? new Date(own.cachedAt).toLocaleString() : "未知") +
          "，登录未验证"
        : " · 已连接");
    await entries.renderDrafts();
    controls();
  },
  async confirmed(result, item) {
    entries.confirmed(result, item);
  },
  rejected(error) {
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
  show,
  cleared(reason) {
    entries?.reset();
    conflicts?.clearSecrets();
    rewrapConflict = null;
    for (const id of passwordFields) $(id).value = "";
    if ($("rewrap-dialog").open) $("rewrap-dialog").close();
    $("vault-unlocked").hidden = true;
    $("lock-status").textContent = reason;
    controls();
    entries?.renderDrafts().catch(show);
  },
  changed() {
    entries?.render();
    showUnlocked();
    controls();
  },
});
const drafts = createCipherDrafts(io);
entries = createEntries({ io, secrets, drafts });
conflicts = createVaultConflicts({ io, secrets, beginRewrap });
function controls() {
  const own = io.session,
    header = own?.state.get("vault:vault-header"),
    transient = io.busy || io.accessing || io.preparing || own?.syncing,
    busy = transient || !!io.pending;
  const ready = !!own && !own.syncIncomplete,
    unlocked = !!secrets?.unlocked;
  $("initialize-panel").hidden = !own || !!header;
  $("unlock-panel").hidden = !own || !header || unlocked;
  $("vault-unlocked").hidden = !unlocked;
  $("initialize").disabled = !ready || busy || !!own?.offline || !!own?.baseline;
  $("unlock").disabled = !ready || busy || !header;
  $("lock-now").disabled = !own;
  $("change-master").disabled = !ready || busy || !header || !!own?.offline;
  $("reconnect-online").disabled = !own || transient;
  $("rewrap-submit").disabled = !ready || busy || !!own?.offline;
  for (const id of passwordFields) $(id).disabled = busy;
  entries?.controls();
  conflicts?.controls();
}
async function cryptoAction(action, { unlocked = false } = {}) {
  if (!io.session || io.preparing || io.busy || io.accessing || io.pending) return;
  const own = io.session,
    token = secrets.ticket(unlocked);
  io.preparing = true;
  io.lock();
  try {
    return await action(token, own);
  } finally {
    if (own === io.session) {
      io.preparing = false;
      io.lock();
    }
  }
}
on("initialize-form", "submit", async (event) => {
  event.preventDefault();
  let password = $("initialize-password").value,
    repeat = $("initialize-repeat").value;
  $("initialize-password").value = "";
  $("initialize-repeat").value = "";
  if (password !== repeat) throw new Error("两次主密码不一致。");
  repeat = "";
  let data;
  await cryptoAction(async (token, own) => {
    if (own.offline || own.syncIncomplete || own.baseline)
      throw new Error("首次初始化必须在线且完整同步。");
    const response = await io.api("/vault/header");
    secrets.assert(token);
    if (response.vault) {
      await io.refresh();
      throw new Error("远端已存在密码库，请刷新后输入其主密码。");
    }
    data = await initializeVault(password);
    password = "";
    secrets.assert(token);
  });
  password = "";
  if (data)
    await io.commit("/vault/header", "POST", {
      request_id: crypto.randomUUID(),
      base_version: 0,
      data,
    });
});
on("unlock-form", "submit", async (event) => {
  event.preventDefault();
  let password = $("master-password").value;
  $("master-password").value = "";
  await cryptoAction(async (token, own) => {
    try {
      await secrets.unlock(password);
      if (own === io.session && secrets.valid(token) && secrets.unlocked)
        notice(
          own.offline
            ? "密码库已在本机解锁。当前为离线副本，登录尚未验证。"
            : "密码库已在本机解锁。",
          false,
        );
    } finally {
      password = "";
    }
  });
});
on("lock-now", "click", () => secrets.lock());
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
function beginRewrap(conflict = null) {
  if (!io.session || io.session.offline || io.pending || io.busy || io.accessing || io.preparing)
    return;
  rewrapConflict = conflict;
  for (const id of ["current-password", "next-password", "next-repeat"]) $(id).value = "";
  $("rewrap-context").textContent = conflict
    ? "为当前冲突重新读取最新加密头，使用其对应的主密码重包。"
    : "将用当前主密码重新读取并验证最新加密头。";
  $("rewrap-dialog").showModal();
  $("current-password").focus();
}
on("change-master", "click", () => beginRewrap());
on("rewrap-close", "click", () => {
  for (const id of ["current-password", "next-password", "next-repeat"]) $(id).value = "";
  rewrapConflict = null;
  $("rewrap-dialog").close();
});
$("rewrap-dialog").addEventListener("cancel", (event) => {
  event.preventDefault();
  $("rewrap-close").click();
});
on("rewrap-form", "submit", async (event) => {
  event.preventDefault();
  let old = $("current-password").value,
    next = $("next-password").value,
    repeat = $("next-repeat").value;
  for (const id of ["current-password", "next-password", "next-repeat"]) $(id).value = "";
  if (next !== repeat) throw new Error("两次新主密码不一致。");
  repeat = "";
  const conflict = rewrapConflict;
  let data, version;
  await cryptoAction(async (token, own) => {
    if (own.offline) throw new Error("修改主密码需要联网。");
    const result = await io.api("/vault/header");
    secrets.assert(token);
    if (!result.vault) throw new Error("密码库尚未初始化。");
    validateVault(result.vault);
    version = result.vault.version;
    if (
      version !== token.headerVersion ||
      (conflict && version !== (conflict.current?.version || 0))
    )
      throw new Error("加密头已变化，请关闭窗口、刷新并重新核对当前主密码。");
    try {
      data = await rewrapVault(old, next, result.vault.data);
    } finally {
      old = "";
      next = "";
    }
    secrets.assert(token);
  });
  old = "";
  next = "";
  if (!data) return;
  $("rewrap-dialog").close();
  rewrapConflict = null;
  if (conflict) await conflicts.submitRewrap(conflict, data);
  else
    await io.commit("/vault/header", "PUT", {
      request_id: crypto.randomUUID(),
      base_version: version,
      data,
    });
});
try {
  requireCrypto();
} catch (error) {
  show(error);
  for (const id of ["initialize", "unlock", "change-master"]) $(id).disabled = true;
}
io.lock();
