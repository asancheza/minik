"use strict";

const root = document.documentElement;
const preferenceKey = "minik-theme";
const systemTheme = window.matchMedia("(prefers-color-scheme: light)");
const toggle = document.querySelector(".theme-toggle");
const notification = document.querySelector("#notification");
let preference = null;
let notificationTimer;

function notify(message) {
  clearTimeout(notificationTimer);
  notification.textContent = message;
  notificationTimer = setTimeout(() => { notification.textContent = ""; }, 4500);
}

try {
  const saved = localStorage.getItem(preferenceKey);
  if (saved === "light" || saved === "dark") preference = saved;
  else if (saved !== null) console.warn("Ignoring an invalid Minik theme preference.");
} catch (error) {
  console.warn("The browser could not read the theme preference.", error);
}

function applyTheme() {
  const theme = preference || (systemTheme.matches ? "light" : "dark");
  root.dataset.theme = theme;
  toggle.setAttribute("aria-label", `Switch to ${theme === "dark" ? "light" : "dark"} mode`);
  document.querySelector('meta[name="theme-color"]').content = theme === "dark" ? "#08090a" : "#ffffff";
}

applyTheme();
toggle.hidden = false;
toggle.addEventListener("click", () => {
  preference = root.dataset.theme === "dark" ? "light" : "dark";
  applyTheme();
  try {
    localStorage.setItem(preferenceKey, preference);
  } catch (error) {
    console.warn("The browser could not save the theme preference.", error);
    notify("Theme changed, but this browser could not save your preference.");
  }
});
systemTheme.addEventListener("change", () => { if (preference === null) applyTheme(); });

for (const button of document.querySelectorAll("[data-copy]")) {
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(document.getElementById(button.dataset.copy).textContent.trim());
      notify("Copied to clipboard.");
    } catch (error) {
      console.warn("The browser could not copy the command.", error);
      notify("Copy was blocked. Select the command and copy it manually.");
    }
  });
}

const tabs = [...document.querySelectorAll('[role="tab"]')];
function selectTab(selected, focus) {
  for (const tab of tabs) {
    const active = tab === selected;
    tab.setAttribute("aria-selected", String(active));
    tab.tabIndex = active ? 0 : -1;
    document.getElementById(tab.getAttribute("aria-controls")).hidden = !active;
  }
  if (selected.closest(".app-view-tabs")) {
    history.replaceState(null, "", `#${selected.getAttribute("aria-controls")}`);
  }
  if (focus) selected.focus();
}
tabs.forEach((tab, index) => {
  tab.addEventListener("click", () => selectTab(tab, false));
  tab.addEventListener("keydown", (event) => {
    let next;
    if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") next = (index + tabs.length - 1) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;
    event.preventDefault();
    selectTab(tabs[next], true);
  });
});

function selectLinkedTab() {
  const hash = window.location.hash.slice(1);
  const tab = tabs.find(tab => tab.id === hash || tab.getAttribute("aria-controls") === hash);
  if (tab) selectTab(tab, false);
}
selectLinkedTab();
window.addEventListener("hashchange", selectLinkedTab);

const search = document.querySelector("#command-search");
if (search) {
  const rows = [...document.querySelectorAll("[data-command]")];
  search.addEventListener("input", () => {
    const query = search.value.trim().toLowerCase();
    let visible = 0;
    for (const row of rows) {
      row.hidden = !row.textContent.toLowerCase().includes(query);
      if (!row.hidden) visible += 1;
    }
    document.querySelector("#command-status").textContent = `${visible} of ${rows.length} commands shown.`;
  });
}
