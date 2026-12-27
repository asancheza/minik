#!/usr/bin/env node
// Reference browser only: never used to draw a Minik page.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: {
    url: { type: "string" },
    out: { type: "string" },
    width: { type: "string", default: "1056" },
    height: { type: "string", default: "446" },
    chrome: { type: "string", default: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" },
    html: { type: "string" },
    css: { type: "string" },
    "css-url": { type: "string" },
    "disable-js": { type: "boolean", default: false },
  },
});
if (!values.url || !values.out) throw new Error("--url and --out are required");
const url = new URL(values.url);
const width = Number(values.width), height = Number(values.height);
if (!["http:", "https:"].includes(url.protocol) ||
    !Number.isInteger(width) || !Number.isInteger(height) ||
    width < 1 || height < 1 || width > 4096 || height > 4096) {
  throw new Error("Invalid reference URL or viewport");
}
if ([values.html, values.css, values["css-url"]].filter(Boolean).length % 3) {
  throw new Error("Frozen comparison requires --html, --css and --css-url together");
}
await mkdir(values.out, { recursive: true });
const frozen = new Map();
if (values.html) {
  frozen.set(url.href, { bytes: await readFile(values.html), mime: "text/html; charset=utf-8" });
  frozen.set(new URL(values["css-url"]).href, {
    bytes: await readFile(values.css), mime: "text/css; charset=utf-8",
  });
}
await Promise.all(["reference.png", "reference.json", "failure.json"].map(name =>
  rm(join(values.out, name), { force: true })));
const profile = await mkdtemp(join(values.out, "chrome-profile-"));
const child = spawn(values.chrome, [
  "--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
  "--disable-sync", "--disable-background-networking", "--disable-component-update",
  "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
], { stdio: ["ignore", "ignore", "pipe"] });
let socket;
const pending = new Map();
const listeners = new Set();
const eventTimeouts = new Set();
let sequence = 0;
function send(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const timeout = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`Reference command timed out: ${method}`));
    }, 30000);
    pending.set(id, { resolve, reject, timeout });
    socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
}
function event(method, sessionId) {
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => {
      eventTimeouts.delete(timeout);
      listeners.delete(listener);
      reject(new Error(`Reference event timed out: ${method}`));
    }, 30000);
    eventTimeouts.add(timeout);
    const listener = message => {
      if (message.method === method && message.sessionId === sessionId) {
        clearTimeout(timeout);
        eventTimeouts.delete(timeout);
        listeners.delete(listener);
        resolve(message.params);
      }
    };
    listeners.add(listener);
  });
}
try {
  const endpoint = await new Promise((resolve, reject) => {
    let stderr = "";
    const timeout = setTimeout(() => reject(new Error("Chrome did not become ready")), 30000);
    child.on("error", error => { clearTimeout(timeout); reject(error); });
    child.on("exit", code => { clearTimeout(timeout); reject(new Error(`Chrome exited: ${code}`)); });
    child.stderr.on("data", data => {
      stderr = (stderr + data.toString()).slice(-16384);
      const match = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (match) { clearTimeout(timeout); resolve(match[1]); }
    });
  });
  socket = new WebSocket(endpoint);
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", reject, { once: true });
  });
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && pending.has(message.id)) {
      const request = pending.get(message.id);
      pending.delete(message.id);
      clearTimeout(request.timeout);
      if (message.error) request.reject(new Error(JSON.stringify(message.error)));
      else request.resolve(message.result);
    } else {
      for (const listener of listeners) listener(message);
    }
  });
  socket.addEventListener("close", () => {
    for (const request of pending.values()) {
      clearTimeout(request.timeout);
      request.reject(new Error("Reference browser connection closed"));
    }
    pending.clear();
  });
  await send("Browser.setDownloadBehavior", { behavior: "deny" });
  const target = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  const page = (method, params) => send(method, params, sessionId);
  const resourceErrors = [];
  const failedResources = [];
  const fontResources = [];
  let loadComplete = false;
  const interception = new Set();
  let mainResponse;
  const { frameTree } = await page("Page.getFrameTree");
  listeners.add(message => {
    if (message.sessionId !== sessionId) return;
    if (message.method === "Page.loadEventFired") loadComplete = true;
    if (message.method === "Network.responseReceived") {
      if (message.params.type === "Font" && fontResources.length < 64) {
        fontResources.push({
          url: message.params.response.url, status: message.params.response.status,
          mime: message.params.response.mimeType,
        });
      }
      if (message.params.type === "Document" && message.params.frameId === frameTree.frame.id) {
        mainResponse = message.params;
      }
      if (message.params.response.status >= 400 && failedResources.length < 128) {
        failedResources.push({
          url: message.params.response.url, status: message.params.response.status,
        });
      }
    }
    if (message.method === "Fetch.requestPaused") {
      const { requestId, request } = message.params;
      const source = frozen.get(request.url);
      const operation = source
        ? page("Fetch.fulfillRequest", { requestId, responseCode: 200,
            responseHeaders: [{ name: "Content-Type", value: source.mime }],
            body: source.bytes.toString("base64") })
        : page("Fetch.continueRequest", { requestId });
      const completion = operation.catch(error => resourceErrors.push(String(error)))
        .finally(() => interception.delete(completion));
      interception.add(completion);
    }
  });
  await page("Page.enable");
  await page("Network.enable");
  await page("DOM.enable");
  await page("CSS.enable");
  await page("Emulation.setDeviceMetricsOverride", {
    width, height, deviceScaleFactor: 1, mobile: false,
  });
  await page("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: "light" }],
  });
  if (values["disable-js"]) await page("Emulation.setScriptExecutionDisabled", { value: true });
  if (frozen.size) await page("Fetch.enable", {
    patterns: [...frozen.keys()].map(urlPattern => ({ urlPattern, requestStage: "Request" })),
  });
  const loaded = event("Page.domContentEventFired", sessionId);
  const navigating = page("Page.navigate", { url: url.href }).then(navigation => {
    if (navigation.errorText) throw new Error(navigation.errorText);
    return navigation;
  });
  await Promise.all([loaded, navigating]);
  await Promise.all(interception);
  if (resourceErrors.length) throw new Error(resourceErrors.join("\n"));
  const metrics = await page("Runtime.evaluate", {
    expression: `(async () => {
      await document.fonts.ready;
      function isVisible(element, rect) {
        if (!(rect.width > 0 && rect.height > 0 && rect.left < innerWidth &&
            rect.top < innerHeight && rect.right > 0 && rect.bottom > 0)) return false;
        const visibility = getComputedStyle(element).visibility;
        if (visibility === "hidden" || visibility === "collapse") return false;
        for (let parent = element; parent; parent = parent.parentElement) {
          const style = getComputedStyle(parent);
          if (style.display === "none" || Number(style.opacity) === 0) return false;
        }
        return true;
      }
      const visible = [...document.images].filter(image =>
        isVisible(image, image.getBoundingClientRect()));
      const imageErrors = (await Promise.all(visible.map(async image => {
        try { await image.decode(); return null; }
        catch (error) { return { source: image.currentSrc, error: String(error) }; }
      }))).filter(Boolean);
      return {
        url: location.href, width: innerWidth, height: innerHeight,
        fontStatus: document.fonts.status,
        fontFaces: [...document.fonts].slice(0,64).map(face => ({
          family: face.family, weight: face.weight, style: face.style, status: face.status,
        })),
        imageErrors,
        boxes: [...document.querySelectorAll("h1,h2,nav,img,button,a.button,a[role=button]")]
          .slice(0,128).map(element => {
            const rect = element.getBoundingClientRect();
            const style = getComputedStyle(element);
            return { tag: element.tagName, id: element.id,
              className: element.getAttribute("class"),
              text: element.textContent.trim().slice(0,120),
              x: rect.x, y: rect.y, width: rect.width, height: rect.height,
              visible: isVisible(element, rect),
              fontFamily: style.fontFamily, fontSize: style.fontSize,
              fontWeight: style.fontWeight, letterSpacing: style.letterSpacing,
              display: style.display, boxSizing: style.boxSizing,
              whiteSpace: style.whiteSpace, lineHeight: style.lineHeight,
              padding: { top: style.paddingTop, right: style.paddingRight,
                bottom: style.paddingBottom, left: style.paddingLeft },
              source: element.currentSrc || null,
              naturalWidth: element.naturalWidth || null,
              naturalHeight: element.naturalHeight || null };
          })
      };
    })()`,
    awaitPromise: true, returnByValue: true,
  });
  if (metrics.exceptionDetails) throw new Error(JSON.stringify(metrics.exceptionDetails));
  const result = metrics.result.value;
  if (result.width !== width || result.height !== height) throw new Error("Viewport mismatch");
  const { root } = await page("DOM.getDocument", { depth: 0 });
  const { nodeIds } = await page("DOM.querySelectorAll", {
    nodeId: root.nodeId, selector: "h1,h2,nav,button,a.button,a[role=button]",
  });
  const platformFonts = [];
  for (const nodeId of nodeIds.slice(0,64)) {
    const { fonts } = await page("CSS.getPlatformFontsForNode", { nodeId });
    if (fonts.length) {
      const { node } = await page("DOM.describeNode", { nodeId });
      let id = "";
      for (let i = 0; i < (node.attributes || []).length; i += 2) {
        if (node.attributes[i] === "id") id = node.attributes[i + 1];
      }
      platformFonts.push({
        tag: node.nodeName, id, fonts,
      });
    }
  }
  const { data } = await page("Page.captureScreenshot", {
    format: "png", captureBeyondViewport: false,
    clip: { x: 0, y: 0, width, height, scale: 1 },
  });
  await writeFile(join(values.out, "reference.png"), Buffer.from(data, "base64"));
  let sourceHash;
  if (mainResponse) {
    const body = await page("Network.getResponseBody", { requestId: mainResponse.requestId });
    const bytes = Buffer.from(body.body, body.base64Encoded ? "base64" : "utf8");
    sourceHash = createHash("sha256").update(bytes).digest("hex");
  }
  await writeFile(join(values.out, "reference.json"), JSON.stringify({
    renderer: "Installed Chrome reference, NOT native Minik",
    preferredColorScheme: "light",
    capturedAt: new Date().toISOString(), javascriptDisabled: values["disable-js"],
    sourceBasis: frozen.size ? "unchanged supplied HTML/CSS; other resources live" : "live HTTPS",
    frozen: [...frozen].map(([url, { bytes }]) => ({
      url, sha256: createHash("sha256").update(bytes).digest("hex"), bytes: bytes.length,
    })),
    status: mainResponse?.response.status, sourceHash, failedResources, loadComplete,
    platformFonts, fontResources, ...result,
  }, null, 2) + "\n");
  if (!mainResponse || mainResponse.response.status < 200 || mainResponse.response.status >= 300) {
    throw new Error(`Reference document HTTP status: ${mainResponse?.response.status ?? "unavailable"}`);
  }
  console.log(`REFERENCE ONLY: ${join(values.out, "reference.png")}`);
} catch (error) {
  await writeFile(join(values.out, "failure.json"), JSON.stringify({
    renderer: "Installed Chrome reference, NOT native Minik",
    url: url.href, width, height, capturedAt: new Date().toISOString(),
    error: String(error),
  }, null, 2) + "\n");
  throw error;
} finally {
  for (const request of pending.values()) clearTimeout(request.timeout);
  for (const timeout of eventTimeouts) clearTimeout(timeout);
  if (socket) socket.close();
  if (child.pid && child.exitCode === null) {
    child.kill("SIGTERM");
    await new Promise(resolve => {
      const timeout = setTimeout(() => { child.kill("SIGKILL"); resolve(); }, 5000);
      child.once("exit", () => { clearTimeout(timeout); resolve(); });
    });
  }
  await rm(profile, { recursive: true, force: true });
}
