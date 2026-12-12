import { node } from "/assets/shared/dom.js";
import { readDisplayZone, saveDisplayZone } from "/assets/shared/preferences.js";
import { mountSearchDialog } from "/assets/shared/search.js";
import { revealPanel, setupTabs } from "/assets/shared/shell.js";

function mountWorkspace(main, sidebar) {
  const top = document.getElementById("hub-topbar");
  const shade = document.getElementById("hub-nav-shade");
  const menu = document.getElementById("hub-menu");
  const closeNav = document.getElementById("hub-nav-close");
  const skip = document.querySelector(".skip-link");
  const search = document.getElementById("hub-search");
  const openSearch = mountSearchDialog();
  search.onclick = () => openSearch(search);

  const currentPage = sidebar.querySelector('[aria-current="page"]');
  const mobile = matchMedia("(max-width:760px)");
  const navOpen = () => document.body.classList.contains("nav-open");
  function toggleNav(open) {
    document.body.classList.toggle("nav-open", open);
    menu.setAttribute("aria-expanded", String(open));
    sidebar.inert = mobile.matches && !open;
    main.inert = open;
    top.inert = open;
    skip.inert = open;
    (open || !mobile.matches ? currentPage : menu).focus();
  }
  sidebar.inert = mobile.matches;
  mobile.addEventListener("change", () => {
    if (!mobile.matches && navOpen()) toggleNav(false);
    else sidebar.inert = mobile.matches;
  });
  menu.onclick = () => toggleNav(true);
  closeNav.onclick = () => toggleNav(false);
  shade.onclick = () => toggleNav(false);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && navOpen()) {
      event.preventDefault();
      toggleNav(false);
    }
    if (event.key === "Tab" && navOpen()) {
      const items = sidebar.querySelectorAll("a, button"), first = items[0], last = items[items.length - 1];
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k" && !document.querySelector("dialog[open]")) {
      event.preventDefault();
      if (navOpen()) toggleNav(false);
      openSearch();
    }
  });
  function keepBelowTopbar(target) {
    const topbarBottom = top.getBoundingClientRect().bottom;
    const clearance = target.getBoundingClientRect().top - topbarBottom - 10;
    if (clearance < 0) window.scrollBy({ top: clearance, behavior: "instant" });
  }
  // Reverse tabbing can land on a control already in the viewport, behind the sticky bar.
  main.addEventListener("focusin", ({ target }) => {
    if (target.matches(":focus-visible") && !target.closest("dialog")) keepBelowTopbar(target);
  });

  mountStatus(main, keepBelowTopbar);
  setupTabs();
  mountReadingPosition();
  document.documentElement.classList.remove("workspace-tabs-restoring");
  window.addEventListener("hashchange", () => {
    try { revealPanel(decodeURIComponent(location.hash.slice(1))); } catch (_) { /* malformed fragment */ }
  });
  document.addEventListener("invalid", (event) => revealPanel(event.target), true);
}

// Keep only geometry, the active panel and an unfiltered page offset in this tab.
function mountReadingPosition() {
  const key = "personal-hub-reading-v1", path = location.pathname;
  let positions;
  try { positions = JSON.parse(sessionStorage.getItem(key) || "{}"); }
  catch { return; }
  if (!positions || typeof positions !== "object") positions = {};
  const panel = () => document.querySelector('[data-workspace-tab][aria-selected="true"]')?.dataset.workspaceTab;
  const list = document.getElementById("messages") || document.getElementById("materials");
  const historyPanel = document.getElementById("history");
  let saved = !location.search && !location.hash && positions?.[path];
  if (saved?.panel && path === "/mail" && document.getElementById(saved.panel)?.hasAttribute("data-workspace-panel"))
    revealPanel(saved.panel);
  if (saved?.panel !== panel()) saved = null;
  if (historyPanel && saved?.panel === "history") historyPanel.dataset.resume = saved.offset;
  let leaving = false, ready = false;
  document.addEventListener("personal-hub-panel-change", () => {
    saved = null;
    if (historyPanel) delete historyPanel.dataset.resume;
  });
  document.addEventListener("personal-hub-access-state", ({ detail: { mode, pending } }) => {
    if (leaving) return;
    if (mode === "signed-out") {
      saved = null;
      ready = false;
      positions = {};
      if (historyPanel) delete historyPanel.dataset.resume;
      try { sessionStorage.removeItem(key); } catch { /* optional */ }
    }
    if (!["online", "offline"].includes(mode) || pending) return;
    ready = true;
    if (!saved) return;
    requestAnimationFrame(() => {
      if (!saved || saved.panel !== panel() || document.querySelector("dialog[open], #workspace-state[open]")) return;
      window.scrollTo(0, saved.y);
      if (list) list.scrollTop = saved.list;
      saved = null;
    });
  });
  window.addEventListener("pagehide", () => {
    leaving = true;
    if (!ready || path === "/vault") return;
    const filtered = panel() === "history" && document.getElementById("active-filters").childElementCount;
    positions[path] = { panel: panel(), y: filtered ? 0 : window.scrollY, list: list?.scrollTop,
      offset: filtered ? 0 : Number(historyPanel?.dataset.offset || 0) };
    try { sessionStorage.setItem(key, JSON.stringify(positions)); } catch { /* optional */ }
  }, { capture: true });
}

function mountStatus(main, keepBelowTopbar) {
  let connection = { mode: "connecting", pending: false };
  const details = document.getElementById("workspace-state");
  const summary = details.querySelector("summary");
  const content = details.querySelector(".workspace-state-content");
  const badge = document.getElementById("hub-state-button");
  const updateButton = document.getElementById("hub-update-button");
  const announcement = document.getElementById("hub-update-announcement");
  const login = document.getElementById("workspace-login");
  const form = document.getElementById("login-form");
  const status = document.getElementById("status");
  const alert = document.getElementById("workspace-alert");
  let opener;
  function showDetails(trigger, target) {
    opener = trigger;
    details.open = true;
    const previousFocus = document.activeElement;
    function focusTarget() {
      target.scrollIntoView({ block: target === summary ? "start" : "nearest", inline: "nearest" });
      keepBelowTopbar(target);
      target.focus({ preventScroll: true });
    }
    focusTarget();
    // An opened details can keep its contents unfocusable through the first rendering frame.
    if (document.activeElement !== target)
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (details.open && opener === trigger && document.activeElement === previousFocus) focusTarget();
      }));
  }
  function closeDetails() {
    details.open = false;
    (opener || badge).focus();
    opener = null;
  }
  badge.onclick = () => details.open ? closeDetails() : showDetails(badge, summary);
  summary.addEventListener("click", (event) => {
    if (!details.open || !opener) return;
    event.preventDefault();
    closeDetails();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !details.open || (!details.contains(event.target) && event.target !== opener)) return;
    event.preventDefault();
    closeDetails();
  });
  document.addEventListener("personal-hub-shell-update", ({ detail: { confirmation } }) => {
    updateButton.onclick = () => showDetails(updateButton, confirmation);
    updateButton.hidden = false;
    announcement.textContent = "网页有更新，可在状态与本机草稿中确认。";
  });
  if (["home", "mail"].includes(document.body.dataset.module)) content.append(displayZoneForm());
  const refresh = document.getElementById("refresh");
  const mobileRefresh = node("button", "刷新当前页面数据", "hub-mobile-refresh");
  mobileRefresh.type = "button";
  mobileRefresh.onclick = () => refresh.click();
  content.append(mobileRefresh);
  const mirrorRefresh = () => { mobileRefresh.disabled = refresh.disabled; };
  new MutationObserver(mirrorRefresh).observe(refresh, { attributes: true, attributeFilter: ["disabled"] });
  mirrorRefresh();

  function collect() {
    for (const panel of document.querySelectorAll("main > .offline-panel, main > .conflict-panel, body > .offline-shell-status")) content.append(panel);
  }
  function update() {
    const text = status.textContent.trim();
    const attention = status.classList.contains("error") || status.classList.contains("error-status") || connection.pending;
    const offline = connection.mode === "offline" || connection.mode === "online" && !navigator.onLine;
    if (form.hidden || connection.mode !== "connecting") login.hidden = form.hidden;
    const mode = offline ? "offline" : connection.mode;
    const drafts = content.querySelectorAll(".offline-draft-row").length;
    const conflicts = content.querySelector("[data-conflict], #conflict-list button");
    const label = attention ? "需要处理" : mode === "online" && conflicts ? "有冲突" :
      mode === "online" && drafts ? "草稿 " + drafts : {
      connecting: "正在加载", baseline: "待重建基线", "signed-out": "未登录", online: "已连接", offline: "离线副本",
    }[mode];
    if (badge.textContent !== label) badge.textContent = label;
    badge.dataset.mode = mode;
    badge.title = "状态与本机草稿";
    badge.setAttribute("aria-label", label + "，状态与本机草稿");
    badge.classList.toggle("has-items", !!drafts || !!conflicts);
    badge.classList.toggle("needs-attention", !!attention);
    badge.setAttribute("aria-expanded", String(details.open));
    alert.hidden = !attention && !offline && connection.mode !== "baseline";
    const notice = connection.pending ? "有一个保存结果尚待确认，请核对原请求。" : attention ? text : offline ? "当前显示离线副本，恢复联网后可核对会话。"
      : connection.mode === "baseline" ? "请先重建同步基线。" : text;
    if (alert.textContent !== notice) alert.textContent = notice;
    alert.classList.toggle("error", !!attention);
  }
  collect();
  update();
  new MutationObserver(update).observe(content, { childList: true, subtree: true });
  new MutationObserver(update).observe(status, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(update).observe(form, { attributes: true, attributeFilter: ["hidden"] });
  new MutationObserver(collect).observe(main, { childList: true });
  new MutationObserver(collect).observe(document.body, { childList: true });
  details.addEventListener("toggle", () => {
    if (!details.open) opener = null;
    update();
  });
  document.addEventListener("personal-hub-access-state", (event) => {
    connection = event.detail;
    if (connection.mode === "signed-out" && details.open) {
      details.open = false;
      opener = null;
    }
    update();
  });
  window.addEventListener("offline", update);
  window.addEventListener("online", update);
}

function displayZoneForm() {
  const form = node("form", undefined, "hub-zone-form"), label = node("label", "首页与邮件显示时区"),
    input = node("input"), names = node("datalist"), save = node("button", "应用时区");
  names.id = "display-zone-suggestions";
  const choices = new Set(["Asia/Hong_Kong", "UTC", Intl.DateTimeFormat().resolvedOptions().timeZone]);
  for (const zone of choices) names.append(new Option(zone, zone));
  input.setAttribute("list", names.id);
  input.maxLength = 100; input.required = true; input.value = readDisplayZone();
  input.oninput = () => input.setCustomValidity("");
  window.addEventListener("personal-hub-display-zone", (event) => {
    input.setCustomValidity("");
    input.value = event.detail.zone;
  });
  form.onsubmit = (event) => {
    event.preventDefault();
    if (!saveDisplayZone(input.value)) {
      input.setCustomValidity("请输入有效的时区名称，例如 Asia/Hong_Kong。");
      input.reportValidity();
    }
  };
  label.append(input); form.append(label, names, save);
  return form;
}

mountWorkspace(document.getElementById("main-content"), document.getElementById("hub-sidebar"));
