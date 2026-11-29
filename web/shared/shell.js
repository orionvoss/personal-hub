import { readPreference, writePreference } from "/assets/shared/preferences.js";

function hashTarget() {
  try { return decodeURIComponent(location.hash.slice(1)); } catch (_) { return ""; }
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
