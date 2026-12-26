// Render captured guest cells without inventing terminal text or application UI.
const fs = require("node:fs/promises");
const path = require("node:path");
const crypto = require("node:crypto");
const { chromium } = require("playwright");

const [source, output] = process.argv.slice(2);
if (!source || !output) throw new Error("Usage: node tools/render-native-captures.cjs INPUT OUTPUT");

function escape(text) {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
}

function color(value, fallback) {
  const named = { black: "#15171a", white: "#e7e9ed", red: "#ee8585", green: "#92ceab",
    blue: "#939cff", brown: "#e4cf8d", yellow: "#e4cf8d", magenta: "#c7a2ed", cyan: "#88cbd9" };
  if (value === "default") return fallback;
  if (named[value]) return named[value];
  if (/^[0-9a-f]{6}$/i.test(value)) return `#${value}`;
  throw new Error(`Unsupported captured terminal color: ${value}`);
}

(async () => {
  await fs.mkdir(output, { recursive: true });
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 800, height: 480 }, deviceScaleFactor: 2 });
    for (const file of (await fs.readdir(source)).filter(file => file.endsWith(".json") && file !== "binaries.json").sort()) {
      const screen = JSON.parse(await fs.readFile(path.join(source, file), "utf8"));
      if (screen.columns !== 80 || screen.rows !== 24 || !Array.isArray(screen.cells) || screen.cells.length !== 24 ||
          screen.cells.some(row => row.length !== 80) || !/^[a-z0-9-]+$/.test(screen.name)) {
        throw new Error(`Invalid native capture grid: ${file}`);
      }
      const rows = screen.cells.map(row => `<div class="row">${row.map(cell => {
        let fg = color(cell.fg, "#e7e9ed"), bg = color(cell.bg, "#15171a");
        if (cell.reverse) [fg, bg] = [bg, fg];
        const decoration = [cell.underscore && "underline", cell.strikethrough && "line-through"].filter(Boolean).join(" ") || "none";
        return `<span style="color:${fg};background:${bg};font-weight:${cell.bold ? 700 : 400};font-style:${cell.italics ? "italic" : "normal"};text-decoration:${decoration}">${escape(cell.data || " ")}</span>`;
      }).join("")}</div>`).join("");
      await page.setContent(`<html><head><style>html,body{margin:0;background:#15171a}.terminal{width:800px;height:480px;font:16px/20px monospace;overflow:hidden}.row{height:20px;white-space:pre}.row span{display:inline-block;width:10px;height:20px;vertical-align:top}</style></head><body><div class="terminal">${rows}</div></body></html>`);
      const filename = `terminal-${screen.name}.png`;
      await page.locator(".terminal").screenshot({ path: path.join(output, filename) });
      const hash = crypto.createHash("sha256").update(await fs.readFile(path.join(output, filename))).digest("hex");
      console.log(JSON.stringify({ file: filename, command: screen.command, sha256: hash }));
    }
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
