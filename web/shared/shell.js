import { node } from "/assets/shared/dom.js";
import { readDisplayZone, readPreference, saveDisplayZone, writePreference } from "/assets/shared/preferences.js";
import { mountSearchDialog } from "/assets/shared/search.js";

const sections = [
  ["/", "工作台", "home"], ["/calendar", "日程", "calendar"],
  ["/finance", "记账", "wallet"], ["/materials", "资料", "files"],
  ["/mail", "邮件", "mail"], ["/vault", "密码库", "lock"],
];
const paths = {
  home: '<path d="m3 10 9-7 9 7v10H3Z"/><path d="M9 20v-8h6v8"/>',
  calendar: '<rect x="3" y="5" width="18" height="16" rx="2"/><path d="M16 3v4M8 3v4M3 11h18M8 15h2M14 15h2"/>',
  wallet: '<rect x="3" y="5" width="18" height="15" rx="2"/><path d="M3 9h18M16 13h5v4h-5Z"/>',
  files: '<path d="M14 2H6a2 2 0 0 0-2 2v16h16V8Z"/><path d="M14 2v6h6M8 12h8M8 16h6"/>',
  mail: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3 6 9 7 9-7"/>',
  lock: '<rect x="4" y="10" width="16" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3M12 14v3"/>',
  menu: '<path d="M4 6h16M4 12h16M4 18h16"/>',
  search: '<circle cx="10" cy="10" r="6"/><path d="m15 15 5 5"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1 1M18 18l1 1M5 19l1-1M18 6l1-1"/>',
};
function hashTarget() {
  try { return decodeURIComponent(location.hash.slice(1)); } catch (_) { return ""; }
}
function icon(name) {
  const span = node("span", undefined, "hub-icon");
  span.setAttribute("aria-hidden", "true");
  span.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">' + paths[name] + '</svg>';
  return span;
}

// Presentation only: no business state, data-store migration or automatic command.
export function revealPanel(target) {
  const element = typeof target === "string" ? document.getElementById(target.replace(/^#/, "")) : target;
  if (!element) return;
  for (let parent = element; parent; parent = parent.parentElement) {
    if (parent.tagName === "DETAILS") parent.open = true;
    if (parent.hasAttribute("data-workspace-panel")) selectPanel(parent.id);
  }
}
function selectPanel(id, focus = false) {
  const button = [...document.querySelectorAll("[data-workspace-tab]")].find((item) => item.dataset.workspaceTab === id);
  const tabs = button?.closest("[data-workspace-tabs]");
  if (!tabs) return;
  for (const item of tabs.querySelectorAll("[data-workspace-tab]")) {
    const selected = item === button, panel = document.getElementById(item.dataset.workspaceTab);
    item.setAttribute("aria-selected", String(selected)); item.tabIndex = selected ? 0 : -1;
    if (panel) panel.hidden = !selected;
  }
  if (focus) button.focus();
  document.dispatchEvent(new CustomEvent("personal-hub-panel-change", { detail: { id } }));
}
export function setupTabs() {
  for (const tabs of document.querySelectorAll("[data-workspace-tabs]:not([data-tabs-ready])")) {
    // Remember an explicit view choice only when opted in; deep links/recovery must not replace it.
    const preferenceKey = tabs.hasAttribute("data-remember-tab") ? "workspace-tab:" + location.pathname : null;
    tabs.dataset.tabsReady = ""; tabs.setAttribute("role", "tablist");
    const buttons = [...tabs.querySelectorAll("[data-workspace-tab]")];
    for (const button of buttons) {
      const id = button.dataset.workspaceTab, panel = document.getElementById(id);
      button.type = "button"; button.id ||= "tab-" + id;
      button.setAttribute("role", "tab"); button.setAttribute("aria-controls", id);
      if (panel) { panel.setAttribute("role", "tabpanel"); panel.setAttribute("aria-labelledby", button.id); }
      const choose = (selectedId, focus = false) => {
        selectPanel(selectedId, focus);
        if (preferenceKey) writePreference(preferenceKey, selectedId);
      };
      button.addEventListener("click", () => choose(id));
      button.addEventListener("keydown", (event) => {
        const index = buttons.indexOf(button);
        const next = { ArrowRight: (index + 1) % buttons.length, ArrowLeft: (index + buttons.length - 1) % buttons.length, Home: 0, End: buttons.length - 1 }[event.key];
        if (next !== undefined) { event.preventDefault(); choose(buttons[next].dataset.workspaceTab, true); }
      });
    }
    const preferred = preferenceKey ? readPreference(preferenceKey) : null;
    if (buttons.length) selectPanel((buttons.find((b) => b.dataset.workspaceTab === preferred) || buttons.find((b) => b.getAttribute("aria-selected") === "true") || buttons[0]).dataset.workspaceTab);
  }
  if (location.hash) revealPanel(hashTarget());
}

function mountShell() {
  const main = document.querySelector("main");
  if (!main || document.getElementById("hub-sidebar")) return;
  document.body.classList.add("workspace"); main.id ||= "main-content"; main.tabIndex = -1;
  const current = sections.find(([path]) => path === location.pathname) || sections[0];
  document.body.dataset.module = current[2];
  // Old global navigation contains no business controls; domain navigation stays in main.
  for (const old of document.querySelectorAll("body > header, body > nav")) old.remove();
  const skip = node("a", "跳到主要内容", "skip-link"); skip.href = "#" + main.id;
  const sidebar = node("aside", undefined, "hub-sidebar"); sidebar.id = "hub-sidebar";
  const brand = node("a", undefined, "hub-brand"); brand.href = "/";
  brand.append(node("span", "P", "hub-mark"), node("span", "Personal Hub"));
  const nav = node("nav", undefined, "hub-nav"); nav.setAttribute("aria-label", "模块导航");
  for (const [href, label, name] of sections) {
    const link = node("a"); link.href = href; link.append(icon(name), node("span", label));
    if (href === current[0]) link.setAttribute("aria-current", "page");
    nav.append(link);
  }
  const foot = node("div", undefined, "hub-sidebar-foot");
  foot.append(node("span", "个人工作空间"), node("small", "日常所需，有序归位"));
  sidebar.append(brand, node("p", "工作空间", "hub-nav-label"), nav, foot);
  const top = node("header", undefined, "hub-topbar");
  const menu = node("button", undefined, "hub-menu btn-icon-outline");
  menu.type = "button"; menu.append(icon("menu")); menu.setAttribute("aria-label", "打开模块导航");
  menu.setAttribute("aria-controls", sidebar.id); menu.setAttribute("aria-expanded", "false");
  const crumb = node("div", undefined, "hub-breadcrumb");
  crumb.append(node("span", "工作空间"), node("span", "/"), node("strong", current[1]));
  const actions = node("div", undefined, "hub-top-actions");
  const openSearch = mountSearchDialog();
  const search = node("button", undefined, "hub-search btn-outline"); search.type = "button";
  search.onclick = openSearch;
  search.setAttribute("aria-label", "全局搜索");
  search.append(icon("search"), node("span", "搜索"));
  const theme = node("button", undefined, "btn-icon-outline"); theme.type = "button";
  theme.append(icon("sun")); theme.setAttribute("aria-label", "切换明暗主题");
  const media = matchMedia("(prefers-color-scheme: dark)");
  let preference = null;
  try { preference = localStorage.getItem("personal-hub-theme"); } catch (_) { /* storage optional */ }
  function applyTheme() {
    const dark = preference ? preference === "dark" : media.matches;
    document.documentElement.classList.toggle("dark", dark);
    document.documentElement.classList.toggle("light", !dark);
    theme.setAttribute("aria-pressed", String(dark));
  }
  theme.onclick = () => { preference = document.documentElement.classList.contains("dark") ? "light" : "dark"; try { localStorage.setItem("personal-hub-theme", preference); } catch (_) { /* presentation remains usable */ } applyTheme(); };
  media.addEventListener("change", applyTheme); applyTheme();
  actions.append(search, theme);
  top.append(menu, crumb, actions);
  const shade = node("button", undefined, "hub-nav-shade"); shade.type = "button";
  shade.setAttribute("aria-label", "关闭模块导航"); shade.hidden = true;
  function toggleNav(open) {
    document.body.classList.toggle("nav-open", open); menu.setAttribute("aria-expanded", String(open)); shade.hidden = !open;
    main.inert = open; top.inert = open;
    if (open) nav.querySelector('[aria-current="page"]').focus(); else menu.focus();
  }
  const mobile = matchMedia("(max-width:760px)");
  mobile.addEventListener("change", () => { if (!mobile.matches && document.body.classList.contains("nav-open")) toggleNav(false); });
  menu.onclick = () => toggleNav(!document.body.classList.contains("nav-open")); shade.onclick = () => toggleNav(false);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && document.body.classList.contains("nav-open")) toggleNav(false);
    if (event.key === "Tab" && document.body.classList.contains("nav-open")) {
      const links = [...sidebar.querySelectorAll("a")], first = links[0], last = links.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k" && !document.querySelector("dialog[open]")) {
      event.preventDefault();
      if (document.body.classList.contains("nav-open")) toggleNav(false);
      openSearch();
    }
  });
  document.body.prepend(skip, sidebar, shade, top);
  mountStatus(main, actions, current[2]);
  setupTabs();
  window.addEventListener("hashchange", () => revealPanel(hashTarget()));
  document.addEventListener("invalid", (event) => revealPanel(event.target), true);
}

function mountStatus(main, actions, module) {
  let connection = { mode: "connecting", pending: false };
  const details = node("details", undefined, "workspace-state"); details.id = "workspace-state";
  const summary = node("summary", "状态与本机草稿");
  const content = node("div", undefined, "workspace-state-content"); details.append(summary, content);
  const badge = node("button", "正在接入", "hub-state-button btn-ghost"); badge.type = "button";
  badge.setAttribute("aria-controls", details.id); badge.onclick = () => { details.open = !details.open; if (details.open) details.scrollIntoView({ block: "start" }); };
  actions.append(badge);
  const login = node("section", undefined, "workspace-login"); login.setAttribute("aria-label", "所有者登录");
  const form = document.getElementById("login-form"); if (form) login.append(form);
  const status = document.getElementById("status");
  const alert = node("p", undefined, "workspace-alert"); alert.hidden = true; alert.setAttribute("role", "status");
  main.prepend(login, alert, details);
  const access = document.querySelector(".access, .auth-panel, .access-panel");
  if (access) content.append(access);
  if (status) content.prepend(status);
  if (["home", "mail"].includes(module)) content.append(displayZoneForm());
  const refresh = document.getElementById("refresh"); if (refresh) { refresh.classList.add("hub-refresh", "btn-outline"); actions.insertBefore(refresh, badge); }
  const mobileRefresh = node("button", "刷新当前页面数据"); mobileRefresh.type = "button"; mobileRefresh.className = "hub-mobile-refresh";
  mobileRefresh.onclick = () => refresh?.click();
  if (refresh) { content.append(mobileRefresh); new MutationObserver(() => { mobileRefresh.disabled = refresh.disabled; }).observe(refresh, { attributes: true, attributeFilter: ["disabled"] }); mobileRefresh.disabled = refresh.disabled; }
  const pending = document.getElementById("pending"); if (pending) main.insertBefore(pending, details);
  function collect() {
    for (const panel of document.querySelectorAll("main > .offline-panel, main > .conflict-panel, body > .offline-shell-status")) content.append(panel);
  }
  function update() {
    const text = status?.textContent.trim() || "";
    const error = status?.classList.contains("error") || status?.classList.contains("error-status");
    const attention = error || connection.pending;
    const offline = connection.mode === "offline" || connection.mode === "online" && !navigator.onLine;
    login.hidden = !!form?.hidden;
    const label = attention ? "需要处理" : offline ? "离线副本" : {
      connecting: "正在接入", baseline: "待重建基线", "signed-out": "未登录", online: "已连接",
    }[connection.mode];
    if (badge.textContent !== label) badge.textContent = label;
    badge.classList.toggle("needs-attention", !!attention); badge.setAttribute("aria-expanded", String(details.open));
    alert.hidden = !attention && !offline && connection.mode !== "baseline";
    const notice = attention ? text : offline ? "当前显示离线副本，恢复联网后可核对会话。"
      : connection.mode === "baseline" ? "请先重建同步基线。" : text;
    if (alert.textContent !== notice) alert.textContent = notice;
    alert.classList.toggle("error", !!attention);
    // Keep exceptional retry controls visible in main, never behind a disclosure.
  }
  collect(); update();
  if (status) new MutationObserver(update).observe(status, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
  if (form) new MutationObserver(update).observe(form, { attributes: true, attributeFilter: ["hidden"] });
  new MutationObserver(collect).observe(main, { childList: true });
  new MutationObserver(collect).observe(document.body, { childList: true });
  details.addEventListener("toggle", update);
  document.addEventListener("personal-hub-access-state", (event) => { connection = event.detail; update(); });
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

mountShell();
