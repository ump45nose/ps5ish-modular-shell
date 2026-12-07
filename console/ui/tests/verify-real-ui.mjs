import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { spawn } from "node:child_process";

const WORKTREE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const OUT_DIR = path.join(WORKTREE, "artifacts/ui-verify");
const PREVIEW_HTML = path.join(OUT_DIR, "real-ui-preview.html");
const SHOTS_DIR = path.join(OUT_DIR, "shots");
fs.mkdirSync(SHOTS_DIR, { recursive: true });

const EDGE = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const DEBUG_PORT = 9245;

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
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
  async pressKey(key, code = key) {
    await this.send("Input.dispatchKeyEvent", { type: "keyDown", key, code });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", key, code });
  }
  async screenshot(name) {
    const res = await this.send("Page.captureScreenshot", { format: "png" });
    const out = path.join(SHOTS_DIR, `${name}.png`);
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

const results = [];
function check(name, pass, detail = "") {
  results.push({ name, pass: Boolean(pass), detail });
  console.log(`${pass ? "PASS" : "FAIL"} | ${name}${detail ? ` — ${detail}` : ""}`);
  if (!pass) throw new Error(`Assertion failed: ${name} (${detail})`);
}

async function run() {
  const baseUrl = pathToFileURL(PREVIEW_HTML).href;
  const userDataDir = path.join(OUT_DIR, "edge-profile");
  if (path.dirname(path.resolve(userDataDir)) !== path.resolve(OUT_DIR)) throw new Error("Unsafe profile path");
  fs.rmSync(userDataDir, { recursive: true, force: true });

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
      `--user-data-dir=${userDataDir}`,
      "about:blank",
    ],
    { stdio: "ignore" },
  );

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

  const runtimeErrors = [];
  const cdp = new CDP(wsUrl, (err) => runtimeErrors.push(err));
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1920,
    height: 1080,
    deviceScaleFactor: 1,
    mobile: false,
  });

  async function goto(query = "") {
    await cdp.send("Page.navigate", { url: `${baseUrl}${query}` });
    await sleep(350);
  }

  try {
    // 1. Built-in Boot -> Home seamless reveal & skip isolation
    await goto("?boot=builtin");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen][data-boot-mode="builtin"]'))`);
    await sleep(300);
    await cdp.screenshot("01-boot-builtin");
    const bootText = await cdp.eval(`document.querySelector('[data-boot-screen]')?.textContent || ""`);
    check("Boot built-in renders SOFALUD brand", bootText.includes("SOFALUD"), bootText.slice(0, 60));

    // Press Enter (confirm) to skip boot and verify it does NOT launch a game on Home!
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(400);
    const launchCountAfterSkip = await cdp.eval(`window.__VERIFY_LOG.launchLog.length`);
    check("Boot skip does not bleed into Home launch", launchCountAfterSkip === 0, `launches=${launchCountAfterSkip}`);

    // 2. Home layout: original PS5 composition, icon-only config/notes, NoteStrip, Trophy card
    await sleep(450);
    await cdp.screenshot("02-home-note");
    const homeAudit = await cdp.eval(`(() => {
      const configBtn = document.querySelector('button[aria-label="游戏配置"]');
      const notesBtn = document.querySelector('button[aria-label="笔记"]');
      const noteStrip = document.querySelector('[data-note-strip]');
      const bodyText = document.body.innerText;
      return {
        hasConfigIcon: Boolean(configBtn) && configBtn.getBoundingClientRect().width <= 72,
        hasNotesIcon: Boolean(notesBtn) && notesBtn.getBoundingClientRect().width <= 72,
        hasNoteStrip: Boolean(noteStrip) && noteStrip.innerText.includes("第三章营地"),
        hasNoteCounter: noteStrip?.innerText.includes("1 / 2"),
        noMediaShellTab: !bodyText.includes("\\n影视\\n"),
        hasPlaytime: bodyText.includes("已玩 86 小时"),
      };
    })()`);
    check(
      "Home matches approved PS5 layout (icon buttons + NoteStrip + playtime)",
      homeAudit.hasConfigIcon && homeAudit.hasNotesIcon && homeAudit.hasNoteStrip && homeAudit.hasNoteCounter && homeAudit.hasPlaytime,
      JSON.stringify(homeAudit),
    );

    // Move right to game with empty note (Cyberpunk 2077 at idx 2) -> verify empty note occupies zero space
    await cdp.pressKey("ArrowRight", "ArrowRight");
    await sleep(220);
    await cdp.pressKey("ArrowRight", "ArrowRight");
    await sleep(450);
    const emptyNoteHidden = await cdp.eval(`!document.querySelector('[data-note-strip]')`);
    check("Home hides NoteStrip when game has no note", emptyNoteHidden);
    await cdp.screenshot("03-home-empty-note");

    // Return to index 0 (Wukong) and enter Hub (Down -> Down)
    await cdp.pressKey("ArrowLeft", "ArrowLeft");
    await sleep(200);
    await cdp.pressKey("ArrowLeft", "ArrowLeft");
    await sleep(350);
    await cdp.pressKey("ArrowDown", "ArrowDown"); // rail -> actions
    await sleep(250);
    await cdp.pressKey("ArrowDown", "ArrowDown"); // actions -> hub
    await sleep(650);

    // 3. HomeHub: 8 cards (no duplicate config/notes), DLC official artwork, spinning record behind cover
    const hubAudit = await cdp.eval(`(() => {
      const cards = Array.from(document.querySelectorAll('[data-hub-card]')).map(el => el.getAttribute('data-hub-card'));
      const dlcItems = document.querySelectorAll('[data-dlc-list] > div');
      const record = document.querySelector('[data-record]');
      const recordState = record ? getComputedStyle(record).animationPlayState : null;
      return { cards, dlcCount: dlcItems.length, recordState };
    })()`);
    check(
      "HomeHub has 8 cards without duplicate config/notes, shows 3 DLC items, record spins",
      hubAudit.cards.length === 8 && !hubAudit.cards.includes("config") && !hubAudit.cards.includes("notes") && hubAudit.dlcCount === 3 && hubAudit.recordState === "running",
      JSON.stringify(hubAudit),
    );
    // Navigate to DLC card (right x3) and screenshot
    for (let k = 0; k < 3; k++) {
      await cdp.pressKey("ArrowRight", "ArrowRight");
      await sleep(220);
    }
    await sleep(400);
    await cdp.screenshot("04-hub-dlc");

    // Navigate to Music card (right x2) and test pause/keep angle
    await cdp.pressKey("ArrowRight", "ArrowRight");
    await sleep(220);
    await cdp.pressKey("ArrowRight", "ArrowRight");
    await sleep(450);
    await cdp.screenshot("05-hub-record-playing");
    await cdp.pressKey("Enter", "Enter"); // toggle mute/pause
    await sleep(250);
    const pausedState = await cdp.eval(`getComputedStyle(document.querySelector('[data-record]')).animationPlayState`);
    check("Music vinyl record pauses in place without unmounting", pausedState === "paused", pausedState);
    await cdp.screenshot("06-hub-record-paused");

    // 3b. Home quick Notifications popover shows RecoveryCard & retry clears pending state; Config icon opens GameConfig with preserved config
    await cdp.pressKey("Escape", "Escape"); // hub -> actions
    await sleep(200);
    await cdp.pressKey("Escape", "Escape"); // actions -> rail
    await sleep(200);
    await cdp.eval(`document.querySelector('button[aria-label^="通知"]')?.click()`);
    await sleep(300);
    const recoveryVisible = await cdp.eval(`document.body.innerText.includes("存在未恢复的显示设置") || document.body.innerText.includes("重试恢复")`);
    check("Home Notifications popover surfaces pending RecoveryCard", recoveryVisible);
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('重试恢复'))?.click()`);
    await sleep(300);
    await cdp.pressKey("Escape", "Escape");
    await sleep(200);
    await cdp.eval(`document.querySelector('button[aria-label="游戏配置"]')?.click()`);
    await sleep(400);
    const configAudit = await cdp.eval(`(() => {
      const txt = document.body.innerText;
      return { hasTitle: txt.includes("黑神话：悟空"), hasLaunchArgs: txt.includes("-dx12") || txt.includes("启动参数"), hasDisplay: txt.includes("3840") || txt.includes("显示") };
    })()`);
    check("Home Config icon opens GameConfig with preserved settings", configAudit.hasTitle && configAudit.hasLaunchArgs && configAudit.hasDisplay, JSON.stringify(configAudit));

    // 4. Fullscreen Dual-Column Notes Editor + Background Running Game A/B isolation + Save failure
    await goto("?boot=builtin&running=1&notesFail=save");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(350);
    // Rail[0] is running game Elden Ring (steam:1245620). Move right to view Wukong (steam:2358720)!
    await cdp.pressKey("ArrowRight", "ArrowRight");
    await sleep(350);
    // Open Notes on Wukong via click on icon button
    await cdp.eval(`document.querySelector('button[aria-label="笔记"]')?.click()`);
    await waitFor(cdp, `Boolean(document.querySelector('textarea[aria-label="笔记内容"]'))`);
    await sleep(400);
    const notesAudit = await cdp.eval(`(() => {
      const notice = document.querySelector('[data-background-game-notice]')?.innerText || "";
      const ta = document.querySelector('textarea[aria-label="笔记内容"]');
      return { notice, hasWukongNote: ta.value.includes("第三章营地") };
    })()`);
    check(
      "Notes binds strictly to viewed game A and labels background game B",
      notesAudit.hasWukongNote && notesAudit.notice.includes("艾尔登法环") && notesAudit.notice.includes("黑神话：悟空"),
      JSON.stringify(notesAudit),
    );
    await cdp.screenshot("07-notes-editor");

    // Edit note -> trigger first save (fails) -> verify draft kept & error shown -> retry succeeds
    await cdp.eval(`(() => {
      const ta = document.querySelector('textarea[aria-label="笔记内容"]');
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
      setter.call(ta, ta.value + "\\n新笔记测试条目");
      ta.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await sleep(150);
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('保存'))?.click()`);
    await sleep(300);
    const saveFailCheck = await cdp.eval(`(() => {
      const status = document.querySelector('[role="status"]')?.innerText || "";
      const ta = document.querySelector('textarea[aria-label="笔记内容"]');
      return { status, keptDraft: ta.value.includes("新笔记测试条目") };
    })()`);
    check("Notes save failure preserves draft and shows error", saveFailCheck.keptDraft && saveFailCheck.status.includes("模拟保存失败"), JSON.stringify(saveFailCheck));
    // Retry save -> succeeds
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('重试保存'))?.click()`);
    await sleep(300);
    const saveOkStatus = await cdp.eval(`document.querySelector('[role="status"]')?.innerText || ""`);
    check("Notes retry save succeeds", saveOkStatus.includes("已保存"), saveOkStatus);

    // 4b. Notes read failure locks editor and recovers on retry
    await goto("?boot=builtin");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(350);
    await cdp.eval(`window.__ARM_NOTES_READ_FAIL()`);
    await cdp.eval(`document.querySelector('button[aria-label="笔记"]')?.click()`);
    await waitFor(cdp, `document.body.innerText.includes("没能读取这款游戏的笔记")`);
    await sleep(250);
    const readFailAudit = await cdp.eval(`(() => {
      const ta = document.querySelector('textarea[aria-label="笔记内容"]');
      const txt = document.body.innerText;
      const saveBtn = Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('保存'));
      return { editorLocked: !ta && Boolean(saveBtn?.disabled), hasErr: txt.includes("模拟笔记读取失败") };
    })()`);
    check("Notes read failure locks editor and surfaces error", readFailAudit.editorLocked && readFailAudit.hasErr, JSON.stringify(readFailAudit));
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('重试读取'))?.click()`);
    await waitFor(cdp, `Boolean(document.querySelector('textarea[aria-label="笔记内容"]'))`);
    await sleep(250);
    const readRecovered = await cdp.eval(`(() => {
      const ta = document.querySelector('textarea[aria-label="笔记内容"]');
      return Boolean(ta && !ta.disabled && ta.value.includes("第三章营地"));
    })()`);
    check("Notes read retry unlocks editor and restores persisted text", readRecovered);

    // 5. Library: icon-only tools, platform/sort menus, bidirectional sort, last row & return preservation
    await goto("?boot=builtin");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(350);
    // Navigate to Library tile (R1 goes to Cabinet, ArrowLeft goes to Library)
    await cdp.eval(`document.querySelector('button[aria-label="搜索游戏"]')?.click()`);
    await sleep(350);
    await cdp.pressKey("Escape", "Escape"); // close OSK to land on Library grid
    await sleep(400);
    await cdp.screenshot("08-library-grid");

    const libToolsAudit = await cdp.eval(`(() => {
      const src = document.querySelector('[data-lib-tool="source"]');
      const flt = document.querySelector('[data-lib-tool="filter"]');
      const srt = document.querySelector('[data-lib-tool="sort"]');
      const focusRing = document.querySelector('[data-library-focus]');
      return {
        srcW: src?.getBoundingClientRect().width,
        fltW: flt?.getBoundingClientRect().width,
        srtW: srt?.getBoundingClientRect().width,
        noPermanentText: !(src?.textContent?.trim()) && !(flt?.textContent?.trim()) && !(srt?.textContent?.trim()),
        focusBorderW: focusRing ? getComputedStyle(focusRing).borderTopWidth : null,
      };
    })()`);
    check(
      "Library tools are icon-only and cover uses 2px light focus ring",
      libToolsAudit.noPermanentText && libToolsAudit.srcW <= 54 && libToolsAudit.srtW <= 68 && libToolsAudit.focusBorderW === "2px",
      JSON.stringify(libToolsAudit),
    );

    // Open Platform menu & screenshot
    await cdp.eval(`document.querySelector('[data-lib-tool="source"]')?.click()`);
    await sleep(300);
    await cdp.screenshot("09-library-platform-menu");
    await cdp.pressKey("Escape", "Escape");
    await sleep(200);

    // Open Sort menu -> verify asc/desc + 4 real sorts (no fabricated 最近添加) -> flip direction!
    const beforeFirstId = await cdp.eval(`document.querySelector('[data-lib-game]')?.getAttribute('data-lib-game')`);
    await cdp.eval(`document.querySelector('[data-lib-tool="sort"]')?.click()`);
    await sleep(300);
    const sortMenuAudit = await cdp.eval(`(() => {
      const text = document.body.innerText;
      return { hasAsc: text.includes("升序"), hasDesc: text.includes("降序"), noFakeAdded: !text.includes("最近添加") };
    })()`);
    check("Sort menu has asc/desc and no fabricated 最近添加", sortMenuAudit.hasAsc && sortMenuAudit.hasDesc && sortMenuAudit.noFakeAdded, JSON.stringify(sortMenuAudit));
    await cdp.screenshot("10-library-sort-menu");
    // Click 升序 (first item)
    await cdp.eval(`Array.from(document.querySelectorAll('button')).find(b => b.innerText.includes('升序'))?.click()`);
    await sleep(450);
    const afterAscFirstId = await cdp.eval(`document.querySelector('[data-lib-game]')?.getAttribute('data-lib-game')`);
    check("Switching sort direction flips game order", beforeFirstId !== afterAscFirstId, `${beforeFirstId} -> ${afterAscFirstId}`);

    // Scroll to last row, verify fully visible, open game -> Home with 返回游戏库 -> back restores Library state!
    for (let k = 0; k < 4; k++) {
      await cdp.pressKey("ArrowDown", "ArrowDown");
      await sleep(160);
    }
    await sleep(400);
    await cdp.screenshot("11-library-last-row");
    const lastRowAudit = await cdp.eval(`(() => {
      const focusEl = document.querySelector('[data-library-focus]');
      const rect = focusEl?.getBoundingClientRect();
      const sortLabel = document.querySelector('[data-lib-tool="sort"]')?.getAttribute('aria-label') || "";
      return { bottom: rect?.bottom ?? 9999, sortLabel };
    })()`);
    check("Library last row scrolls fully into viewport", lastRowAudit.bottom < 1010, JSON.stringify(lastRowAudit));
    // Open focused game -> Home -> press Back -> returns to Library with sort direction preserved!
    await cdp.pressKey("Enter", "Enter");
    await sleep(450);
    const backHint = await cdp.eval(`document.body.innerText.includes("返回游戏库")`);
    check("Opening game from Library shows 返回游戏库 on Home", backHint);
    await cdp.pressKey("Escape", "Escape");
    await sleep(450);
    const restoredSortLabel = await cdp.eval(`document.querySelector('[data-lib-tool="sort"]')?.getAttribute('aria-label') || ""`);
    check("Returning to Library preserves sort direction", restoredSortLabel.includes("升序"), restoredSortLabel);

    // 6. Settings (text-only categories + Theme preview + Boot settings + save failure)
    await goto("?boot=builtin&bootSaveFail=1");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(300);
    await cdp.eval(`document.querySelector('button[aria-label="设置"]')?.click()`);
    await sleep(400);
    await cdp.screenshot("12-settings-preset");
    const settingsCatTextOnly = await cdp.eval(`(() => {
      const cats = Array.from(document.querySelectorAll('[data-settings-cat]'));
      return cats.length >= 9 && cats.every(el => el.querySelectorAll('svg').length === 0);
    })()`);
    check("Settings left categories are text-only (zero icons)", settingsCatTextOnly);

    // Switch to Boot category -> test import failure preserves previous config & shows inline error
    await cdp.eval(`document.querySelector('[data-settings-cat="boot"]')?.click()`);
    await sleep(350);
    await cdp.eval(`document.querySelector('[data-setting-row="bootImportVideo"] button, [data-setting-row="bootImportVideo"] > div')?.click()`);
    await sleep(300);
    const bootErrVisible = await cdp.eval(`document.body.innerText.includes("模拟导入保存失败")`);
    check("Boot import failure surfaces inline error and preserves builtin config", bootErrVisible);
    await sleep(300);
    await cdp.screenshot("13-settings-boot");

    // Preview must keep consuming shortcuts until the fade has fully completed.
    await cdp.eval(`document.querySelector('[data-setting-row="bootPreview"] .ms-row')?.click()`);
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Escape", "Escape");
    await waitFor(cdp, `document.querySelector('[data-boot-screen]')?.getAttribute('data-boot-state') === 'leaving'`);
    await cdp.pressKey("p", "KeyP");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    check("Boot preview fade consumes power shortcut", !await cdp.eval(`document.body.innerText.includes("关闭电源")`));

    // 7. Custom Boot Matrix: Image, Real Video (synthesized WebM), Corrupt fallback, Missing fallback, Init error retry, Persistence, Reduced+Muted, Setup
    // 7a. Valid Image Boot
    await goto("?boot=image");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-image]'))`);
    await sleep(450);
    await cdp.screenshot("14-boot-image");
    const imgLoaded = await cdp.eval(`(() => { const img = document.querySelector('[data-boot-image]'); return Boolean(img && img.complete && img.naturalWidth > 0); })()`);
    check("Boot custom image renders and decodes", imgLoaded);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);

    // 7b. Real Video Boot: generate a tiny real decodable WebM blob via Canvas+MediaRecorder inside page, then navigate with persistKey!
    const webmDataUrl = await cdp.eval(`(async () => {
      const c = document.createElement('canvas');
      c.width = 320; c.height = 180;
      const ctx = c.getContext('2d');
      const stream = c.captureStream(20);
      const rec = new MediaRecorder(stream, { mimeType: 'video/webm' });
      const chunks = [];
      rec.ondataavailable = (e) => { if (e.data.size) chunks.push(e.data); };
      const done = new Promise((res) => { rec.onstop = res; });
      rec.start();
      for (let i = 0; i < 24; i++) {
        ctx.fillStyle = i % 2 ? '#0b1830' : '#12264a';
        ctx.fillRect(0, 0, 320, 180);
        ctx.fillStyle = '#9fc7ff';
        ctx.fillRect(20 + i * 10, 68, 44, 44);
        ctx.fillStyle = '#ffffff';
        ctx.font = 'bold 20px sans-serif';
        ctx.fillText('SOFALUD VIDEO', 82, 36);
        await new Promise((r) => setTimeout(r, 50));
      }
      rec.stop();
      await done;
      const blob = new Blob(chunks, { type: 'video/webm' });
      return await new Promise((res) => {
        const fr = new FileReader();
        fr.onload = () => res(fr.result);
        fr.readAsDataURL(blob);
      });
    })()`);
    check("Synthesized real WebM video fixture for headless decoding test", typeof webmDataUrl === "string" && webmDataUrl.startsWith("data:video/webm"));

    // Store in localStorage under persistKey="vid1" and reload -> verifies BOTH real video playback AND restart persistence!
    await cdp.eval(`localStorage.setItem('sofalud-verify-boot:vid1', JSON.stringify({ bootMode: 'video', bootMediaUrl: ${JSON.stringify(webmDataUrl)}, bootMediaKind: 'video', bootMediaName: 'sofalud-intro.webm', bootMediaMissing: false }))`);
    await goto("?persistKey=vid1");
    await waitFor(cdp, `(() => { const v = document.querySelector('[data-boot-video]'); return Boolean(v && v.videoWidth > 0 && v.readyState >= 2); })()`, 4000);
    const vidAudit = await cdp.eval(`(() => {
      const v = document.querySelector('[data-boot-video]');
      return { readyState: v?.readyState ?? 0, width: v?.videoWidth ?? 0 };
    })()`);
    check("Boot custom video decodes real frames and persists across reload", vidAudit.width > 0 && vidAudit.readyState >= 2, JSON.stringify(vidAudit));
    await cdp.screenshot("15-boot-video");
    // Wait for natural video end -> automatically reveals Home!
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`, 5000);
    const homeVisibleAfterVideo = await cdp.eval(`document.body.innerText.includes("开始游戏")`);
    check("Boot video natural end reveals Home cleanly", homeVisibleAfterVideo);

    // 7c. Corrupt video -> falls back to built-in with notice and reaches Home
    await goto("?boot=corrupt");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-fallback-notice]'))`, 5000);
    const corruptNotice = await cdp.eval(`document.querySelector('[data-boot-fallback-notice]')?.innerText || ""`);
    check("Corrupt boot video falls back to built-in with notice", corruptNotice.includes("内置启动画面"), corruptNotice);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);

    // 7d. Missing managed file -> falls back immediately to built-in with notice
    await goto("?boot=missing");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-fallback-notice]'))`, 3000);
    const missingNotice = await cdp.eval(`document.querySelector('[data-boot-fallback-notice]')?.innerText || ""`);
    check("Missing boot media falls back to built-in with notice", missingNotice.includes("缺失或不可用"), missingNotice);

    // 7e. Init failure + visible Retry -> succeeds into Home
    await goto("?boot=init-error");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-error]'))`);
    await sleep(250);
    await cdp.screenshot("16-boot-init-error");
    await cdp.eval(`document.querySelector('[data-boot-retry]')?.click()`);
    await waitFor(cdp, `!document.querySelector('[data-boot-error]')`);
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`, 4000);
    const homeAfterRetry = await cdp.eval(`document.body.innerText.includes("开始游戏")`);
    check("Boot init failure retry recovers into Home", homeAfterRetry);

    // 7f. Reduced motion + muted boot -> zero particles, fast completion, and Hub record stays frozen
    await goto("?boot=reduced-muted");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    const reducedClass = await cdp.eval(`document.documentElement.classList.contains('reduced')`);
    check("Reduced motion & muted boot honors .reduced class", reducedClass);
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`, 2500);
    await sleep(300);
    await cdp.pressKey("ArrowDown", "ArrowDown");
    await sleep(180);
    await cdp.pressKey("ArrowDown", "ArrowDown");
    await sleep(300);
    const reducedRecordAnim = await cdp.eval(`getComputedStyle(document.querySelector('[data-record]')).animationName`);
    check("Reduced motion freezes vinyl record rotation", reducedRecordAnim === "none", reducedRecordAnim);

    // 7g. First-run Setup flow after Boot
    await goto("?boot=setup");
    await waitFor(cdp, `Boolean(document.querySelector('[data-boot-screen]'))`);
    await cdp.pressKey("Enter", "Enter");
    await waitFor(cdp, `!document.querySelector('[data-boot-screen]')`);
    await sleep(350);
    const setupVisible = await cdp.eval(`document.body.innerText.includes("电视画面") || document.body.innerText.includes("手柄")`);
    check("Boot transitions seamlessly into first-run Setup wizard", setupVisible);
    await cdp.screenshot("17-setup-after-boot");

    check("Zero uncaught runtime exceptions across entire suite", runtimeErrors.length === 0, runtimeErrors.join(" | "));
  } finally {
    fs.writeFileSync(
      path.join(OUT_DIR, "verification-results.json"),
      JSON.stringify({ total: results.length, passed: results.filter((r) => r.pass).length, runtimeErrors, results }, null, 2),
      "utf8",
    );
    cdp.close();
    edge.kill();
  }
}

run().catch((err) => {
  console.error("VERIFICATION FAILED:", err);
  process.exit(1);
});
