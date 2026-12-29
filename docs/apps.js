"use strict";

const appDetails = {
  edit: ["Editor", "Original Minik text editor."],
  calc: ["Utility", "Integer arithmetic from the terminal."],
  less: ["Viewer", "Page through text files."],
  sysmon: ["System", "Inspect native process and resource information."],
  httpd: ["Network", "Small native HTTP server."],
  json: ["Utility", "Original bounded Minik JSON tool; distinct from jq."],
  notes: ["Utility", "Manage persistent text notes."],
  mdview: ["Viewer", "View Markdown in the terminal."],
  "2048": ["Game", "Original terminal 2048."],
  tetris: ["Game", "Original terminal Tetris."],
  sudoku: ["Game", "Original terminal Sudoku."],
  "c-wc": ["C tool", "Genuine sbase wc, using the small native C runtime."],
  "c-sort": ["C tool", "Genuine sbase sort, using the small native C runtime."],
  jq: ["C tool", "Upstream jq 1.8.2 with Unicode regex and decimal support. Large packages require writable MinikFSv4."],
  kilo: ["Editor", "Genuine BSD kilo. ASCII terminal editing and persistent saves."],
  nano: ["Editor", "Genuine GNU nano 9.4. Reduced ASCII build, not full ncurses/POSIX nano."],
};

const catalogElement = document.querySelector("#app-catalog");
const appStatus = document.querySelector("#app-status");
const appSearch = document.querySelector("#app-search");

async function loadCatalog() {
  try {
    const response = await fetch("pkg/catalog.json", { cache: "no-cache" });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const catalog = await response.json();
    if (catalog.format !== 1 || !Array.isArray(catalog.packages) || catalog.packages.length === 0 ||
        catalog.packages.length > 16 || new Set(catalog.packages.map(app => app.name)).size !== catalog.packages.length) {
      throw new Error("Invalid catalog");
    }
    const cards = [];
    for (const app of catalog.packages) {
      if (typeof app.name !== "string" || !/^[a-z0-9-]+$/.test(app.name) ||
          typeof app.version !== "string" || !/^\d+\.\d+\.\d+$/.test(app.version) ||
          !Number.isSafeInteger(app.size) || app.size <= 0) throw new Error("Invalid package metadata");
      const details = appDetails[app.name] || ["Native app", "Static Minik application."];
      const card = document.createElement("article");
      card.className = "app-card";
      const heading = document.createElement("h3");
      heading.textContent = app.name;
      const metadata = document.createElement("p");
      metadata.className = "eyebrow";
      metadata.textContent = `${details[0]} · ${app.version} · ${app.size.toLocaleString()} bytes`;
      const description = document.createElement("p");
      description.textContent = details[1];
      const command = document.createElement("code");
      command.textContent = `pkg install ${app.name}`;
      const link = document.createElement("a");
      link.href = app.name === "nano" || app.name === "kilo" || app.name === "jq" ? "#captures" : "index.html#panel-packages";
      link.textContent = link.hash === "#captures" ? "See terminal capture" : "Original app showcase";
      card.append(heading, metadata, description, command, link);
      cards.push(card);
    }
    catalogElement.replaceChildren(...cards);
    function filterApps() {
      const query = appSearch.value.trim().toLowerCase();
      let visible = 0;
      for (const card of cards) {
        card.hidden = !card.textContent.toLowerCase().includes(query);
        if (!card.hidden) visible += 1;
      }
      appStatus.textContent = `${visible} of ${cards.length} applications shown.`;
    }
    appSearch.disabled = false;
    appSearch.addEventListener("input", filterApps);
    filterApps();
  } catch (error) {
    console.error("Could not load the Minik app catalog.", error);
    appStatus.textContent = `Could not load the catalog (${error.message}). Use the catalog JSON link or run pkg search inside Minik.`;
  } finally {
    catalogElement.setAttribute("aria-busy", "false");
  }
}

function openLinkedCatalog() {
  const catalog = document.querySelector("details#catalog");
  if (catalog && ["#catalog", "#tab-catalog"].includes(location.hash)) catalog.open = true;
}

openLinkedCatalog();
window.addEventListener("hashchange", openLinkedCatalog);
loadCatalog();
