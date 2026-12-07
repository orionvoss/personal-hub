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
    idleTimeout + " 分钟无操作会锁定 · " + hiddenText;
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
  async refreshed() {
    const own = io.session;
    if (!own) return;
    const state = vaultState(own);
    secrets.snapshotsChanged(own);
    if (secrets.unlocked) await secrets.reload();
    if (own !== io.session) return;
    const count = state.header ? state.items.filter((s) => !s.deleted).length + " 个加密条目" : "";
    const offline = own.offline
      ? "离线副本，缓存截至 " + (own.cachedAt ? new Date(own.cachedAt).toLocaleString() : "未知") + "，登录未验证"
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
  show,
  cleared(reason) {
    const active = document.activeElement;
    const moveFocus = active === $("lock-now") || $("vault-unlocked").contains(active) ||
      $("entry-dialog").contains(active);
    entries?.reset();
    gateNotice("unlock", "");
    conflicts?.clearSecrets();
    rewrapConflict = null;
    for (const id of passwordFields) $(id).value = "";
    if ($("rewrap-dialog").open) $("rewrap-dialog").close();
    $("vault-unlocked").hidden = true;
    $("lock-status").textContent = reason;
    controls();
    if (moveFocus && !$("unlock-panel").hidden)
      ($("master-password").disabled ? $("unlock-heading") : $("master-password")).focus();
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
  const state = !own ? "guest" : unlocked ? "unlocked" : header ? "locked" : "setup";
  $("vault-state").dataset.state = state;
  const label = { guest: "等待登录", setup: "首次设置", locked: "已锁定", unlocked: "已解锁" }[state];
  if ($("vault-state-label").textContent !== label) $("vault-state-label").textContent = label;
  $("initialize-panel").hidden = !own || !!header;
  $("unlock-panel").hidden = !own || !header || unlocked;
  $("vault-unlocked").hidden = !unlocked;
  $("initialize").disabled = !ready || busy || !!own?.offline || !!own?.baseline;
  $("unlock").disabled = !ready || busy || !header;
  $("lock-now").hidden = !unlocked;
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
function gateNotice(gate, text, error = false) {
  const notice = $(gate + "-feedback");
  notice.textContent = text;
  notice.classList.toggle("error", error);
}

on("initialize-form", "submit", async (event) => {
  event.preventDefault();
  let password = $("initialize-password").value,
    repeat = $("initialize-repeat").value;
  $("initialize-password").value = "";
  $("initialize-repeat").value = "";
  if (password !== repeat) {
    gateNotice("initialize", "两次主密码不一致，请重新输入。", true);
    $("initialize-password").focus();
    return;
  }
  repeat = "";
  const own = io.session;
  gateNotice("initialize", "正在生成加密信息…");
  let data;
  try {
    await cryptoAction(async (token, session) => {
      if (session.offline || session.syncIncomplete || session.baseline)
        throw new Error("首次设置需要联网并完成同步。");
      const response = await io.api("/vault/header");
      secrets.assert(token);
      if (response.vault) {
        await io.refresh();
        throw new Error("已有密码库，请使用原主密码解锁。");
      }
      data = await initializeVault(password);
      secrets.assert(token);
    });
    if (data && own === io.session) {
      gateNotice("initialize", "正在提交加密信息…");
      const result = await io.commit("/vault/header", "POST", {
        request_id: crypto.randomUUID(),
        base_version: 0,
        data,
      });
      if (!result && own === io.session) gateNotice("initialize",
        io.writeResultUnknown() ? "创建结果待确认，请原样重试未确认请求。" : "创建未完成，请查看状态后重试。", true);
    }
  } catch (error) {
    if (own === io.session) gateNotice("initialize", error.message, true);
    show(error);
  } finally {
    password = "";
    if (own === io.session && document.activeElement === document.body) {
      if (!$("unlock-panel").hidden) $("master-password").focus();
      else if (!$("initialize-password").disabled) $("initialize-password").focus();
    }
  }
});
on("unlock-form", "submit", async (event) => {
  event.preventDefault();
  let password = $("master-password").value;
  $("master-password").value = "";
  const session = io.session;
  gateNotice("unlock", "正在本机解锁…");
  try {
    await cryptoAction(async (token, own) => {
      await secrets.unlock(password);
      if (own === io.session && secrets.valid(token) && secrets.unlocked)
        notice(
          own.offline
            ? "密码库已在本机解锁。当前为离线副本，登录尚未验证。"
            : "密码库已在本机解锁。",
          false,
        );
    });
    gateNotice("unlock", "");
  } catch (error) {
    if (session === io.session) gateNotice("unlock", "解锁未完成。" + error.message, true);
  } finally {
    password = "";
    if (session === io.session && document.activeElement === document.body)
      (secrets.unlocked ? $("new-entry") : $("master-password")).focus();
  }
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
