import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { spawn } from "node:child_process";

const WORKTREE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const DIST_DIR = path.join(WORKTREE, "console/ui/dist");
const OUT_ROOT = path.join(WORKTREE, "artifacts/media-ui-verify");
const DEFAULT_OUT_DIR = path.join(OUT_ROOT, "shots");
const SHOTS_DIR = process.argv[2] ? path.resolve(process.argv[2]) : path.resolve(DEFAULT_OUT_DIR);

const TMP_ROOT = path.join(OUT_ROOT, `run-${Date.now()}`);
const PREVIEW_HTML = path.join(TMP_ROOT, "media-preview.html");
const USER_DATA_DIR = path.join(TMP_ROOT, "edge-profile");

const EDGE = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const DEBUG_PORT = 9246;

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function buildOfflineHtml() {
  const assetsDir = path.join(DIST_DIR, "assets");
  const distFiles = fs.readdirSync(assetsDir);
  const cssFile = distFiles.find((f) => f.endsWith(".css"));
  const jsFile = distFiles.find((f) => f.endsWith(".js"));
  if (!cssFile || !jsFile) {
    throw new Error(`Missing built assets in ${assetsDir}`);
  }
  const assetsUrl = pathToFileURL(assetsDir).href + "/";
  const css = fs.readFileSync(path.join(assetsDir, cssFile), "utf8").replaceAll("/assets/", assetsUrl);
  const js = fs
    .readFileSync(path.join(assetsDir, jsFile), "utf8")
    .replace(/([`"'])\/assets\//g, `$1${assetsUrl}`);

  fs.mkdirSync(TMP_ROOT, { recursive: true });
  const html = `<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>SOFALUD Media UI Verification</title>
  <style>${css}</style>
</head>
<body>
  <div id="root"></div>
  <script type="module">${js.replace(/<\/script>/g, "<\\/script>")}</script>
</body>
</html>
`;
  fs.writeFileSync(PREVIEW_HTML, html, "utf8");
}

class CDP {
  constructor(wsUrl, onRuntimeError) {
    this.ws = new WebSocket(wsUrl);
    this.seq = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve);
      this.ws.addEventListener("error", reject);
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message));
        else resolve(msg.result);
      } else if (msg.method === "Runtime.exceptionThrown") {
        onRuntimeError(
          msg.params.exceptionDetails?.exception?.description ||
            msg.params.exceptionDetails?.text ||
            "unknown exception",
        );
      }
    });
  }
  async send(method, params = {}) {
    await this.ready;
    const id = this.seq++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(res.exceptionDetails.exception?.description || res.exceptionDetails.text);
    }
    return res.result?.value;
  }
  async sendKey(key) {
    const keyMap = {
      ArrowUp: { code: "ArrowUp", windowsVirtualKeyCode: 38 },
      ArrowLeft: { code: "ArrowLeft", windowsVirtualKeyCode: 37 },
      ArrowDown: { code: "ArrowDown", windowsVirtualKeyCode: 40 },
      ArrowRight: { code: "ArrowRight", windowsVirtualKeyCode: 39 },
    };
    const info = keyMap[key] || { code: key, windowsVirtualKeyCode: 0 };
    await this.send("Input.dispatchKeyEvent", {
      type: "keyDown",
      key,
      code: info.code,
      windowsVirtualKeyCode: info.windowsVirtualKeyCode,
    });
    await this.send("Input.dispatchKeyEvent", {
      type: "keyUp",
      key,
      code: info.code,
      windowsVirtualKeyCode: info.windowsVirtualKeyCode,
    });
  }
  async screenshot(name, dir = SHOTS_DIR) {
    const res = await this.send("Page.captureScreenshot", { format: "png" });
    const out = path.join(dir, `${name}.png`);
    fs.writeFileSync(out, Buffer.from(res.data, "base64"));
    return out;
  }
  close() {
    this.ws.close();
  }
}

async function waitFor(cdp, expr, timeoutMs = 6000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const val = await cdp.eval(expr);
    if (val) return val;
    await sleep(100);
  }
  throw new Error(`Timeout waiting for: ${expr}`);
}

const checks = [];
function assertCheck(name, pass, detail = "") {
  checks.push({ name, pass: Boolean(pass), detail });
  console.log(`${pass ? "PASS" : "FAIL"} | ${name}${detail ? ` — ${detail}` : ""}`);
  if (!pass) throw new Error(`Assertion failed: ${name} (${detail})`);
}

async function run() {
  buildOfflineHtml();
  fs.mkdirSync(SHOTS_DIR, { recursive: true });

  const baseUrl = pathToFileURL(PREVIEW_HTML).href;
  const edge = spawn(
    EDGE,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-sandbox",
      "--allow-file-access-from-files",
      "--autoplay-policy=no-user-gesture-required",
      "--window-size=1920,1080",
      `--remote-debugging-port=${DEBUG_PORT}`,
      `--user-data-dir=${USER_DATA_DIR}`,
      "about:blank",
    ],
    { stdio: "ignore" },
  );

  let cdp = null;
  const runtimeErrors = [];

  try {
    let wsUrl = null;
    for (let i = 0; i < 40; i++) {
      try {
        const list = await fetch(`http://127.0.0.1:${DEBUG_PORT}/json/list`).then((r) => r.json());
        const page = list.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
        if (page) {
          wsUrl = page.webSocketDebuggerUrl;
          break;
        }
      } catch {}
      await sleep(200);
    }
    if (!wsUrl) throw new Error("Edge CDP did not start in time");

    cdp = new CDP(wsUrl, (err) => runtimeErrors.push(err));
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1920,
      height: 1080,
      deviceScaleFactor: 1,
      mobile: false,
    });

    async function goto(query) {
      await cdp.send("Page.navigate", { url: `${baseUrl}${query}` });
      await waitFor(cdp, `Boolean(document.querySelector('[data-media-screen]'))`);
      await sleep(450);
    }

    // 1. S1 EmbyView selected
    await goto("?screen=media&mediaState=s1&mediaCard=embyview");
    const s1Ev = await cdp.eval(`(() => {
      const gamesTab = document.querySelector('[data-top-tab="games"]');
      const mediaTab = document.querySelector('[data-top-tab="media"]');
      const evCard = document.querySelector('[data-media-card="embyview"]');
      const webCard = document.querySelector('[data-media-card="emby-web"]');
      const hints = document.querySelectorAll('[data-media-hints] > span');
      const hero = document.querySelector('[data-media-hero]');
      return {
        hasTabs: Boolean(gamesTab && mediaTab && mediaTab.getAttribute('aria-current') === 'page'),
        evW: Math.round(evCard?.getBoundingClientRect().width || 0),
        evH: Math.round(evCard?.getBoundingClientRect().height || 0),
        webW: Math.round(webCard?.getBoundingClientRect().width || 0),
        webH: Math.round(webCard?.getBoundingClientRect().height || 0),
        railTop: Math.round(document.querySelector('[data-media-rail]')?.getBoundingClientRect().top || 0),
        hintCount: hints.length,
        heroText: hero?.innerText || '',
      };
    })()`);
    assertCheck(
      "S1 EmbyView layout & dimensions",
      s1Ev.hasTabs &&
        s1Ev.evW === 246 &&
        s1Ev.evH === 246 &&
        s1Ev.webW === 174 &&
        s1Ev.webH === 174 &&
        s1Ev.railTop === 150 &&
        s1Ev.hintCount <= 3 &&
        s1Ev.heroText.includes("EmbyView") &&
        s1Ev.heroText.includes("影视"),
      JSON.stringify(s1Ev),
    );
    await cdp.screenshot("s1-media-embyview");

    // 1b. TopBar sectionTab checks (rail focus -> media tab focus -> games tab focus)
    const inspectTopTabs = `(() => {
      const inspect = (id) => {
        const el = document.querySelector(\`[data-top-tab="\${id}"]\`);
        const underline = el?.querySelector('span[aria-hidden="true"]') || null;
        const focusRing = el?.querySelector('.focus-ring') || null;
        const underlineRadius = underline ? getComputedStyle(underline).borderRadius : null;
        return {
          width: Math.round(el?.getBoundingClientRect().width || 0),
          hasFocusRing: Boolean(focusRing),
          hasUnderline: Boolean(underline),
          underlineRounded: Boolean(underline && underlineRadius && parseFloat(underlineRadius) >= 100),
        };
      };
      return { games: inspect('games'), media: inspect('media') };
    })()`;

    const topRailState = await cdp.eval(inspectTopTabs);
    assertCheck(
      "TopBar rail focus: media has rounded underline & no focus ring",
      topRailState.media.width >= 84 &&
        !topRailState.media.hasFocusRing &&
        topRailState.media.hasUnderline &&
        topRailState.media.underlineRounded &&
        !topRailState.games.hasFocusRing &&
        !topRailState.games.hasUnderline,
      JSON.stringify(topRailState),
    );
    await cdp.screenshot("topbar-rail-focus");

    await cdp.sendKey("ArrowUp");
    await sleep(350);
    const topMediaState = await cdp.eval(inspectTopTabs);
    assertCheck(
      "TopBar media focus: width >= 84, focus ring present, underline hidden",
      topMediaState.media.width >= 84 &&
        topMediaState.media.hasFocusRing &&
        !topMediaState.media.hasUnderline &&
        !topMediaState.games.hasFocusRing &&
        !topMediaState.games.hasUnderline,
      JSON.stringify(topMediaState),
    );
    await cdp.screenshot("topbar-media-focus");

    await cdp.sendKey("ArrowLeft");
    await sleep(350);
    const topGamesState = await cdp.eval(inspectTopTabs);
    assertCheck(
      "TopBar games focus: games has focus ring, media keeps active underline",
      topGamesState.games.width >= 84 &&
        topGamesState.games.hasFocusRing &&
        !topGamesState.games.hasUnderline &&
        !topGamesState.media.hasFocusRing &&
        topGamesState.media.hasUnderline &&
        topGamesState.media.underlineRounded,
      JSON.stringify(topGamesState),
    );
    await cdp.screenshot("topbar-games-focus");

    // 2. S1 Emby Web selected
    await goto("?screen=media&mediaState=s1&mediaCard=emby-web");
    const s1Web = await cdp.eval(`(() => {
      const evCard = document.querySelector('[data-media-card="embyview"]');
      const webCard = document.querySelector('[data-media-card="emby-web"]');
      const hero = document.querySelector('[data-media-hero]');
      return {
        evW: Math.round(evCard?.getBoundingClientRect().width || 0),
        webW: Math.round(webCard?.getBoundingClientRect().width || 0),
        heroText: hero?.innerText || '',
      };
    })()`);
    assertCheck(
      "S1 Emby Web layout & dimensions",
      s1Web.evW === 174 &&
        s1Web.webW === 246 &&
        s1Web.heroText.includes("Emby 网页") &&
        s1Web.heroText.includes("从未打开"),
      JSON.stringify(s1Web),
    );
    await cdp.screenshot("s1-media-emby-web");

    // 3. S2 Launching
    await goto("?screen=media&mediaState=s2");
    const s2 = await cdp.eval(`(() => {
      const el = document.querySelector('[data-media-launching]');
      const dots = document.querySelectorAll('[data-media-dots] > i');
      return { visible: Boolean(el), dots: dots.length, text: el?.innerText || '' };
    })()`);
    assertCheck(
      "S2 Launching transition screen",
      s2.visible && s2.dots === 3 && s2.text.includes("正在打开 EmbyView") && s2.text.includes("取消"),
      JSON.stringify(s2),
    );
    await cdp.screenshot("s2-launching");

    // 4. S3 Not found
    await goto("?screen=media&mediaState=s3-not-found");
    const s3NotFound = await cdp.eval(`document.body.innerText`);
    assertCheck(
      "S3 Not found dialog copy & buttons",
      s3NotFound.includes("EmbyView 没能打开") &&
        s3NotFound.includes("重新查找") &&
        s3NotFound.includes("返回"),
    );
    await cdp.screenshot("s3-not-found");

    // 5. S3 Unresponsive (15s timeout)
    await goto("?screen=media&mediaState=s3-timeout");
    const s3Timeout = await cdp.eval(`document.body.innerText`);
    assertCheck(
      "S3 Unresponsive dialog copy & buttons",
      s3Timeout.includes("EmbyView 没有响应") &&
        s3Timeout.includes("已经等了 15 秒还没打开。") &&
        s3Timeout.includes("再等等") &&
        s3Timeout.includes("关掉并返回"),
    );
    await cdp.screenshot("s3-unresponsive");

    // 6. S3 Crashed (non-zero exit code)
    await goto("?screen=media&mediaState=s3-crashed");
    const s3Crashed = await cdp.eval(`document.body.innerText`);
    assertCheck(
      "S3 Crashed dialog copy & buttons",
      s3Crashed.includes("EmbyView 意外退出了") &&
        s3Crashed.includes("再打开一次") &&
        s3Crashed.includes("返回"),
    );
    await cdp.screenshot("s3-crashed");

    assertCheck("Zero uncaught runtime exceptions", runtimeErrors.length === 0, runtimeErrors.join(" | "));
    console.log(`All 6 screenshots written to: ${SHOTS_DIR}`);
  } finally {
    try {
      cdp?.close();
    } catch {}
    try {
      edge.kill();
    } catch {}
    await sleep(300);
    try {
      fs.rmSync(TMP_ROOT, { recursive: true, force: true });
    } catch {}
  }
}

run().catch((err) => {
  console.error("MEDIA UI VERIFICATION FAILED:", err);
  process.exit(1);
});
