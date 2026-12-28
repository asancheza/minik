// Adapted from tools/render-native-captures.cjs: real recorded cells, not invented UI.
const fs = require("node:fs/promises");
const path = require("node:path");
const crypto = require("node:crypto");
const { chromium } = require("playwright");

const [input, output] = process.argv.slice(2);
if (!input || !output) throw new Error("Usage: node render.cjs INPUT_JSON OUTPUT");
const escape = text => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;")
  .replaceAll(">", "&gt;").replaceAll('"', "&quot;");
const sha256 = bytes => crypto.createHash("sha256").update(bytes).digest("hex");

(async () => {
  const screens = JSON.parse(await fs.readFile(input, "utf8"));
  await fs.mkdir(output, { recursive: true });
  const browser = await chromium.launch({
    headless: true,
    executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 800, height: 480 },
      deviceScaleFactor: 2,
    });
    await page.route("**/*", route => route.abort());
    for (const screen of screens) {
      if (!/^[a-z0-9-]+$/.test(screen.name) ||
          !Array.isArray(screen.cells) || screen.cells.length !== 20 ||
          screen.cells.some(row => row.length !== 80)) {
        throw new Error(`Invalid recorded grid: ${screen.name}`);
      }
      const rows = screen.cells.map(row =>
        `<div class="row">${row.map(cell => {
          if (typeof cell !== "string" || cell.length !== 1) {
            throw new Error("Invalid recorded character");
          }
          return `<span>${escape(cell)}</span>`;
        }).join("")}</div>`).join("");
      await page.setContent(`<!doctype html><html lang="en"><head><meta charset="utf-8">
        <style>
          html,body{margin:0;background:#15171a;color:#e7e9ed}
          .capture{width:800px;height:480px;overflow:hidden}
          header{height:64px;box-sizing:border-box;padding:4px 12px;border-bottom:1px solid #49515d;font:11px/16px sans-serif}
          h1{margin:0;color:#a6d9ff;font:600 16px/22px sans-serif}
          p{margin:0}
          .terminal{height:400px;font:16px/20px monospace;overflow:hidden}
          .row{height:20px;white-space:pre}
          .row span{display:inline-block;width:10px;height:20px;vertical-align:top}
          footer{height:16px;padding:0 12px;box-sizing:border-box;color:#c4cbd7;font:11px/16px sans-serif}
        </style></head><body><main class="capture">
          <header><h1>${escape(screen.title)}</h1><p>${escape(screen.subtitle)}</p><p>${escape(screen.note)}</p></header>
          <div class="terminal">${rows}</div><footer>${escape(screen.footer)}</footer>
        </main></body></html>`);
      const result = await page.evaluate(() => ({
        rows: document.querySelectorAll(".row").length,
        columns: document.querySelector(".row").children.length,
        headerFits: document.querySelector("header").scrollHeight <= 64,
        footerFits: document.querySelector("footer").scrollWidth <= 800,
      }));
      if (result.rows !== 20 || result.columns !== 80 || !result.headerFits || !result.footerFits) {
        throw new Error(`Recorded capture layout overflow: ${JSON.stringify(result)}`);
      }
      const file = `${screen.name}.png`;
      await page.locator(".capture").screenshot({ path: path.join(output, file) });
      console.log(JSON.stringify({ file, sha256: sha256(await fs.readFile(path.join(output, file))),
        width: 1600, height: 960, browser: browser.version(),
        playwright: require("playwright/package.json").version }));
    }
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
