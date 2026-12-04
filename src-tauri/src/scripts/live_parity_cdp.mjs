#!/usr/bin/env node
/**
 * Kounter Live Visual Parity Chrome CDP Capturer + DOM/Style Auditor.
 *
 * Connection priority:
 * 1. User's ALREADY SIGNED-IN Google Chrome (Chrome 144+ `chrome://inspect/#remote-debugging`
 *    via `DevToolsActivePort` browser WebSocket + `Target.attachToTarget` flatten session)
 *    -> preserves 100% of cookies, localStorage, SSO, and real app data without relogging in!
 * 2. Kounter's dedicated persistent login Chrome window (`http://127.0.0.1:<cdpPort>`).
 * 3. Isolated headless Chrome fallback (only for URL/batch modes when no Chrome session is connected).
 *
 * On every capture, also extracts a lightweight `live-dom-audit.json` snapshot (visible text,
 * font-size, font-weight, color, background-color, border-radius, bounding rect) so Kounter can
 * immediately report what MATCHES vs what is MISMATCHED/MISSING for user self-checking!
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function parseArgs(argv) {
  const out = {};
  for (let i = 2; i < argv.length; i++) {
    const k = argv[i];
    if (k.startsWith('--')) {
      const key = k.slice(2);
      const val = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : 'true';
      out[key] = val;
    }
  }
  return out;
}

class CdpSession {
  constructor(wsUrl) {
    if (typeof WebSocket === 'undefined') {
      throw new Error('Phiên bản Node.js hiện tại chưa có WebSocket tích hợp (cần Node >= 22).');
    }
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve);
      this.ws.addEventListener('error', (err) =>
        reject(new Error(`Không kết nối được CDP WebSocket: ${err?.message || 'error'}`)),
      );
    });
    this.ws.addEventListener('message', (ev) => {
      let msg;
      try {
        msg = JSON.parse(String(ev.data));
      } catch {
        return;
      }
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(msg.error.message || JSON.stringify(msg.error)));
        else resolve(msg.result);
      }
    });
  }

  async send(method, params = {}, sessionId = null) {
    await this.ready;
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id);
          reject(new Error(`CDP timeout khi gọi ${method}`));
        }
      }, 28000);
      this.pending.set(id, {
        resolve: (res) => {
          clearTimeout(timer);
          resolve(res);
        },
        reject: (err) => {
          clearTimeout(timer);
          reject(err);
        },
      });
      const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
      this.ws.send(JSON.stringify(payload));
    });
  }

  async evalJs(expression, sessionId = null) {
    const res = await this.send(
      'Runtime.evaluate',
      {
        expression,
        awaitPromise: true,
        returnByValue: true,
      },
      sessionId,
    );
    if (res?.exceptionDetails) {
      throw new Error(res.exceptionDetails.text || 'Lỗi đánh giá JS trên trang Live App');
    }
    return res?.result?.value;
  }

  close() {
    try {
      this.ws.close();
    } catch {
      // ignore
    }
  }
}

async function fetchJson(url, timeoutMs = 1500) {
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const res = await fetch(url, { signal: ctl.signal });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  } finally {
    clearTimeout(t);
  }
}

function defaultMainChromePortFile() {
  const home = os.homedir();
  if (process.platform === 'darwin') {
    return path.join(home, 'Library', 'Application Support', 'Google', 'Chrome', 'DevToolsActivePort');
  }
  if (process.platform === 'win32') {
    const local = process.env.LOCALAPPDATA || path.join(home, 'AppData', 'Local');
    return path.join(local, 'Google', 'Chrome', 'User Data', 'DevToolsActivePort');
  }
  return path.join(home, '.config', 'google-chrome', 'DevToolsActivePort');
}

function readMainChromeWsUrl(customPath) {
  const filePath = customPath || defaultMainChromePortFile();
  try {
    if (!fs.existsSync(filePath)) return null;
    const raw = fs.readFileSync(filePath, 'utf8');
    const lines = raw
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean);
    if (lines.length < 2) return null;
    const port = Number(lines[0]);
    const wsPath = lines[1];
    if (!Number.isInteger(port) || port <= 0 || port > 65535 || !wsPath.startsWith('/')) {
      return null;
    }
    return { port, wsUrl: `ws://127.0.0.1:${port}${wsPath}` };
  } catch {
    return null;
  }
}

function filterPageList(targets) {
  return (targets || [])
    .filter((t) => {
      const url = String(t?.url || '');
      return (
        t &&
        t.type === 'page' &&
        !url.startsWith('devtools://') &&
        !url.startsWith('chrome-extension://')
      );
    })
    .map((t) => ({
      id: String(t.targetId || t.id || ''),
      title: String(t.title || 'Tab'),
      url: String(t.url || ''),
      webSocketDebuggerUrl: t.webSocketDebuggerUrl || '',
    }));
}

function pickBestPage(pages, preferredTabId) {
  if (!pages || pages.length === 0) return null;
  if (preferredTabId) {
    const exact = pages.find((p) => p.id === preferredTabId);
    if (exact) return exact;
  }
  const localhostTab = pages.find((p) =>
    /^https?:\/\/(localhost|127\.0\.0\.1)(:|\/|$)/i.test(String(p.url || '')),
  );
  if (localhostTab) return localhostTab;
  const nonBlank = pages.find(
    (p) => String(p.url || '') && !String(p.url || '').startsWith('chrome://') && p.url !== 'about:blank',
  );
  return nonBlank || pages[0];
}

async function createBackgroundTab(cdp, source, port, tabs) {
  try {
    const created = await cdp.send('Target.createTarget', {
      url: 'about:blank',
      background: true,
    });
    const targetId = created?.targetId;
    if (!targetId) return null;
    const attached = await cdp.send('Target.attachToTarget', {
      targetId,
      flatten: true,
    });
    const sessionId = attached?.sessionId;
    if (!sessionId) {
      await cdp.send('Target.closeTarget', { targetId }).catch(() => {});
      return null;
    }
    return {
      cdp,
      sessionId,
      source,
      port,
      tabs,
      activeTab: null,
      backgroundTargetId: targetId,
      cleanup: async () => {
        await cdp.send('Target.closeTarget', { targetId }).catch(() => {});
      },
    };
  } catch {
    return null;
  }
}

async function tryConnectMainChrome(portFilePath, preferredTabId, needAttach = true, useBackgroundTab = false) {
  const info = readMainChromeWsUrl(portFilePath);
  if (!info) return null;
  const cdp = new CdpSession(info.wsUrl);
  try {
    const res = await cdp.send('Target.getTargets');
    const pages = filterPageList(res?.targetInfos || []);
    if (!needAttach) {
      return { cdp, sessionId: null, source: 'main-chrome', port: info.port, tabs: pages, activeTab: null };
    }
    if (useBackgroundTab) {
      const bg = await createBackgroundTab(cdp, 'main-chrome', info.port, pages);
      if (bg) return bg;
    }
    const chosen = pickBestPage(pages, preferredTabId);
    if (!chosen) {
      cdp.close();
      return null;
    }
    const attached = await cdp.send('Target.attachToTarget', {
      targetId: chosen.id,
      flatten: true,
    });
    const sessionId = attached?.sessionId;
    if (!sessionId) {
      cdp.close();
      return null;
    }
    return {
      cdp,
      sessionId,
      source: 'main-chrome',
      port: info.port,
      tabs: pages,
      activeTab: chosen,
    };
  } catch {
    cdp.close();
    return null;
  }
}

async function tryConnectKounterChrome(cdpPort, preferredTabId, needAttach = true, useBackgroundTab = false) {
  const list = await fetchJson(`http://127.0.0.1:${cdpPort}/json/list`, 1000);
  const pages = filterPageList(list).filter((p) => Boolean(p.webSocketDebuggerUrl));
  if (pages.length === 0) return null;
  if (!needAttach) {
    return { cdp: null, sessionId: null, source: 'kounter-chrome', port: cdpPort, tabs: pages, activeTab: null };
  }
  if (useBackgroundTab) {
    const ver = await fetchJson(`http://127.0.0.1:${cdpPort}/json/version`, 1000);
    if (ver?.webSocketDebuggerUrl) {
      const browserCdp = new CdpSession(ver.webSocketDebuggerUrl);
      const bg = await createBackgroundTab(browserCdp, 'kounter-chrome', cdpPort, pages);
      if (bg) return bg;
      browserCdp.close();
    }
  }
  const chosen = pickBestPage(pages, preferredTabId);
  if (!chosen?.webSocketDebuggerUrl) return null;
  const cdp = new CdpSession(chosen.webSocketDebuggerUrl);
  return {
    cdp,
    sessionId: null,
    source: 'kounter-chrome',
    port: cdpPort,
    tabs: pages,
    activeTab: chosen,
  };
}

async function launchIsolatedHeadless(chromeBin, width, height) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'kounter-parity-'));
  const proc = spawn(
    chromeBin,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      '--hide-scrollbars',
      '--remote-debugging-port=0',
      `--user-data-dir=${tmpDir}`,
      `--window-size=${width},${height}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'pipe', 'pipe'] },
  );

  const wsBrowserUrl = await new Promise((resolve, reject) => {
    let stderr = '';
    const timer = setTimeout(() => {
      try {
        proc.kill('SIGKILL');
      } catch {}
      reject(new Error(`Hết thời gian khởi động Chrome headless (${stderr.slice(0, 200)})`));
    }, 15000);
    proc.stderr.on('data', (chunk) => {
      stderr += chunk.toString();
      const m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m) {
        clearTimeout(timer);
        resolve(m[1]);
      }
    });
    proc.on('exit', (code) => {
      clearTimeout(timer);
      reject(new Error(`Chrome headless thoát sớm (mã ${code}): ${stderr.slice(0, 240)}`));
    });
  });

  const port = new URL(wsBrowserUrl).port;
  let target = null;
  for (let i = 0; i < 20; i++) {
    const list = await fetchJson(`http://127.0.0.1:${port}/json/list`, 1000);
    const pages = filterPageList(list).filter((p) => Boolean(p.webSocketDebuggerUrl));
    target = pickBestPage(pages, null);
    if (target) break;
    await sleep(150);
  }
  if (!target) {
    try {
      proc.kill('SIGKILL');
    } catch {}
    fs.rmSync(tmpDir, { recursive: true, force: true });
    throw new Error('Không tìm thấy page target trong Chrome headless.');
  }

  return {
    cdp: new CdpSession(target.webSocketDebuggerUrl),
    sessionId: null,
    source: 'headless',
    cleanup: () => {
      try {
        proc.kill('SIGKILL');
      } catch {}
      try {
        fs.rmSync(tmpDir, { recursive: true, force: true });
      } catch {}
    },
  };
}

async function waitPageReady(cdp, sessionId, waitMs) {
  const deadline = Date.now() + 12000;
  while (Date.now() < deadline) {
    try {
      const ready = await cdp.evalJs('document.readyState', sessionId);
      if (ready === 'complete' || ready === 'interactive') break;
    } catch {
      // navigation still transitioning
    }
    await sleep(150);
  }
  await sleep(Math.max(400, Math.min(8000, Number(waitMs) || 1800)));
}

async function measureSelectorClip(cdp, sessionId, selector) {
  const clean = String(selector || '').trim();
  if (!clean) return null;
  const rect = await cdp.evalJs(
    `(() => {
    const el = document.querySelector(${JSON.stringify(clean)});
    if (!el) return null;
    try { el.scrollIntoView({ block: 'center', inline: 'center' }); } catch {}
    const r = el.getBoundingClientRect();
    if (!r || r.width < 4 || r.height < 4) return null;
    return {
      x: Math.max(0, Math.floor(r.left + window.scrollX)),
      y: Math.max(0, Math.floor(r.top + window.scrollY)),
      width: Math.ceil(r.width),
      height: Math.ceil(r.height),
    };
  })()`,
    sessionId,
  );
  if (!rect) {
    throw new Error(`Không tìm thấy phần tử khớp CSS selector "${clean}" trên trang hiện tại.`);
  }
  await sleep(120);
  return { ...rect, scale: 1 };
}

async function extractLiveDomSnapshot(cdp, sessionId, selector) {
  const expr = `(() => {
    const rootSel = ${JSON.stringify(String(selector || '').trim())};
    const root = (rootSel ? document.querySelector(rootSel) : null) || document.body;
    if (!root) return { url: location.href, title: document.title, elements: [] };

    const isTransparent = (bg) => {
      if (!bg) return true;
      const b = String(bg).toLowerCase().replace(/\\s+/g, '');
      return b === 'transparent' || b === 'rgba(0,0,0,0)';
    };

    const roundHalf = (v) => Math.round((parseFloat(v || '0') || 0) * 2) / 2;

    const shortSelector = (el) => {
      if (!el || !el.tagName) return '';
      const tag = el.tagName.toLowerCase();
      const rawCls = typeof el.className === 'string' ? el.className : '';
      const classes = rawCls
        .split(/\\s+/)
        .map((c) => c.trim())
        .filter((c) => c && !c.startsWith('ng-') && !c.startsWith('_ng') && c.length <= 36)
        .slice(0, 2);
      return classes.length > 0 ? tag + '.' + classes.join('.') : tag;
    };

    const extractBorder = (cs) => {
      const sides = [
        { w: parseFloat(cs.borderTopWidth || '0') || 0, s: cs.borderTopStyle || 'none', c: cs.borderTopColor || '' },
        { w: parseFloat(cs.borderRightWidth || '0') || 0, s: cs.borderRightStyle || 'none', c: cs.borderRightColor || '' },
        { w: parseFloat(cs.borderBottomWidth || '0') || 0, s: cs.borderBottomStyle || 'none', c: cs.borderBottomColor || '' },
        { w: parseFloat(cs.borderLeftWidth || '0') || 0, s: cs.borderLeftStyle || 'none', c: cs.borderLeftColor || '' },
      ];
      const active = sides.find((x) => x.w > 0 && x.s !== 'none' && x.s !== 'hidden' && !isTransparent(x.c));
      if (!active) return { width: 0, style: 'none', color: '' };
      return { width: roundHalf(active.w), style: active.s, color: active.c };
    };

    const readBoxMetrics = (cur) => {
      const cs = getComputedStyle(cur);
      const rect = cur.getBoundingClientRect();
      const hasBg = !isTransparent(cs.backgroundColor);
      const bgImg = cs.backgroundImage && cs.backgroundImage !== 'none' && cs.backgroundImage.includes('gradient')
        ? cs.backgroundImage
        : '';
      const border = extractBorder(cs);
      const br = roundHalf(cs.borderTopLeftRadius);
      const shadow = cs.boxShadow && cs.boxShadow !== 'none' ? cs.boxShadow : '';
      const padding = [
        roundHalf(cs.paddingTop),
        roundHalf(cs.paddingRight),
        roundHalf(cs.paddingBottom),
        roundHalf(cs.paddingLeft),
      ];
      const isFlexOrGrid = cs.display.includes('flex') || cs.display.includes('grid');
      const gap = isFlexOrGrid ? [roundHalf(cs.rowGap), roundHalf(cs.columnGap)] : [0, 0];
      const hasPadding = padding.some((p) => p > 0);
      const hasGap = gap.some((g) => g > 0);
      const tag = (cur.tagName || '').toLowerCase();
      const isSemantic = ['button', 'a', 'input', 'select', 'textarea'].includes(tag) ||
        ['button', 'tab', 'dialog', 'alertdialog', 'menuitem'].includes(cur.getAttribute('role') || '');
      const hasVisual = hasBg || Boolean(bgImg) || border.width > 0 || br > 0 || Boolean(shadow) || hasPadding || hasGap || isSemantic;
      if (!hasVisual) return null;
      return {
        selector: shortSelector(cur),
        tag,
        width: Math.round(rect.width),
        height: Math.round(rect.height),
        backgroundColor: hasBg ? cs.backgroundColor : '',
        backgroundImage: bgImg,
        borderWidth: border.width,
        borderStyle: border.style,
        borderColor: border.color,
        borderRadius: cs.borderTopLeftRadius || '0px',
        borderRadiusPx: br,
        boxShadow: shadow,
        padding,
        gap,
        textLen: ((cur.innerText || '').trim()).length,
      };
    };

    const collectVisualBoxes = (el) => {
      const boxes = [];
      let cur = el;
      const vw = window.innerWidth || 1440;
      const vh = window.innerHeight || 900;
      for (let depth = 0; depth < 5 && cur && cur !== document.body && cur !== document.documentElement; depth++) {
        const rect = cur.getBoundingClientRect();
        if (depth > 0 && rect.width >= vw * 0.96 && rect.height >= vh * 0.92) break;
        const m = readBoxMetrics(cur);
        if (m) boxes.push(m);
        if (boxes.length >= 4) break;
        cur = cur.parentElement;
      }
      return boxes;
    };

    const isGlobalShell = (el) =>
      Boolean(
        el &&
          el.closest &&
          el.closest('header.oa-header, .oa-header, nav.oa-header, .oa-nav-item, .oa-header__nav'),
      );

    const elements = [];
    const seen = new Set();
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode()) && elements.length < 380) {
      const text = (node.nodeValue || '').replace(/\\s+/g, ' ').trim();
      if (!text || text.length < 1 || text.length > 120) continue;
      const el = node.parentElement;
      if (!el || isGlobalShell(el)) continue;
      const tag = (el.tagName || '').toLowerCase();
      if (tag === 'script' || tag === 'style' || tag === 'noscript' || tag === 'svg') continue;
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity || '1') <= 0.02) continue;
      const r = el.getBoundingClientRect();
      if (!r || r.width < 1 || r.height < 1) continue;
      const key = text + '@' + Math.round(r.left / 8) + ',' + Math.round(r.top / 8);
      if (seen.has(key)) continue;
      seen.add(key);
      const boxes = collectVisualBoxes(el);
      const primaryBox = boxes.find((b) => b.backgroundColor || b.borderWidth > 0 || b.borderRadiusPx > 0 || b.boxShadow) || boxes[0] || null;
      elements.push({
        tag,
        selector: shortSelector(el),
        role: el.getAttribute('role') || '',
        text,
        fontFamily: cs.fontFamily || '',
        fontSize: cs.fontSize || '',
        fontWeight: cs.fontWeight || '',
        lineHeight: cs.lineHeight || '',
        letterSpacing: cs.letterSpacing || '',
        color: cs.color || '',
        backgroundColor: primaryBox?.backgroundColor || '',
        backgroundImage: primaryBox?.backgroundImage || '',
        borderWidth: primaryBox?.borderWidth || 0,
        borderColor: primaryBox?.borderColor || '',
        borderRadius: primaryBox?.borderRadius || '0px',
        boxShadow: primaryBox?.boxShadow || '',
        padding: primaryBox?.padding || [0, 0, 0, 0],
        gap: primaryBox?.gap || [0, 0],
        boxHeight: primaryBox?.height || Math.round(r.height),
        boxWidth: primaryBox?.width || Math.round(r.width),
        boxes,
        rect: {
          x: Math.round(r.left),
          y: Math.round(r.top),
          width: Math.round(r.width),
          height: Math.round(r.height),
        },
      });
    }

    // Also include visible input placeholders
    const inputs = root.querySelectorAll('input[placeholder], textarea[placeholder]');
    for (const inp of inputs) {
      if (elements.length >= 420) break;
      const ph = (inp.getAttribute('placeholder') || '').trim();
      if (!ph) continue;
      const cs = getComputedStyle(inp);
      if (cs.display === 'none' || cs.visibility === 'hidden') continue;
      const r = inp.getBoundingClientRect();
      if (!r || r.width < 2 || r.height < 2) continue;
      const boxes = collectVisualBoxes(inp);
      const primaryBox = boxes[0] || null;
      elements.push({
        tag: 'placeholder',
        selector: shortSelector(inp),
        role: 'placeholder',
        text: ph,
        fontFamily: cs.fontFamily || '',
        fontSize: cs.fontSize || '',
        fontWeight: cs.fontWeight || '',
        lineHeight: cs.lineHeight || '',
        letterSpacing: cs.letterSpacing || '',
        color: cs.color || '',
        backgroundColor: primaryBox?.backgroundColor || cs.backgroundColor || '',
        backgroundImage: primaryBox?.backgroundImage || '',
        borderWidth: primaryBox?.borderWidth || 0,
        borderColor: primaryBox?.borderColor || cs.borderTopColor || '',
        borderRadius: primaryBox?.borderRadius || cs.borderTopLeftRadius || '0px',
        boxShadow: primaryBox?.boxShadow || '',
        padding: primaryBox?.padding || [0, 0, 0, 0],
        gap: primaryBox?.gap || [0, 0],
        boxHeight: primaryBox?.height || Math.round(r.height),
        boxWidth: primaryBox?.width || Math.round(r.width),
        boxes,
        rect: {
          x: Math.round(r.left),
          y: Math.round(r.top),
          width: Math.round(r.width),
          height: Math.round(r.height),
        },
      });
    }

    return {
      url: location.href,
      title: document.title,
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
      elements,
    };
  })()`;
  // Wait for web fonts to settle before reading getComputedStyle so font-family/height never flicker
  await cdp
    .evalJs(
      `Promise.race([document.fonts ? document.fonts.ready : Promise.resolve(), new Promise((r) => setTimeout(r, 1500))])`,
      sessionId,
    )
    .catch(() => {});
  return cdp.evalJs(expr, sessionId).catch(() => null);
}

async function captureToPng(cdp, sessionId, outPng, opts) {
  const selector = String(opts.selector || '').trim();
  const clip = selector ? await measureSelectorClip(cdp, sessionId, selector) : null;
  const params = {
    format: 'png',
    fromSurface: true,
    ...(clip ? { clip, captureBeyondViewport: true } : {}),
  };
  const res = await cdp.send('Page.captureScreenshot', params, sessionId);
  if (!res?.data) {
    throw new Error('Chrome không trả về dữ liệu ảnh chụp.');
  }
  fs.mkdirSync(path.dirname(outPng), { recursive: true });
  const tmpPng = `${outPng}.tmp`;
  fs.writeFileSync(tmpPng, Buffer.from(res.data, 'base64'));
  fs.renameSync(tmpPng, outPng);

  // Extract live DOM + computed styles for instant Self-Check audit
  const domSnap = await extractLiveDomSnapshot(cdp, sessionId, selector);
  if (domSnap) {
    const outDomJson = opts.outDomJson || path.join(path.dirname(outPng), 'live-dom-audit.json');
    const tmpJson = `${outDomJson}.tmp`;
    fs.writeFileSync(tmpJson, JSON.stringify(domSnap));
    fs.renameSync(tmpJson, outDomJson);
  }

  const info = await cdp
    .evalJs(
      `({
    url: location.href,
    title: document.title,
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight
  })`,
      sessionId,
    )
    .catch(() => ({
      url: domSnap?.url || '',
      title: domSnap?.title || '',
      innerWidth: opts.width || 1440,
      innerHeight: opts.height || 900,
    }));

  return {
    capturedUrl: info?.url || opts.url || '',
    pageTitle: info?.title || '',
    width: clip ? clip.width : Number(opts.width || info?.innerWidth || 1440),
    height: clip ? clip.height : Number(opts.height || info?.innerHeight || 900),
    cropped: Boolean(clip),
    domElementCount: Array.isArray(domSnap?.elements) ? domSnap.elements.length : 0,
  };
}

async function main() {
  const args = parseArgs(process.argv);
  if (!args.job || !fs.existsSync(args.job)) {
    throw new Error('Thiếu file --job cho live_parity_cdp.mjs');
  }
  const job = JSON.parse(fs.readFileSync(args.job, 'utf8'));
  const mode = job.mode || 'url';
  const cdpPort = Number(job.cdpPort) || 9229;
  const chromeBin = job.chromeBin || '';
  const mainPortFile = job.mainChromePortFile || '';

  // Fast list-tabs mode (used to inspect Main Chrome or Kounter Chrome open tabs)
  if (mode === 'list-tabs') {
    const mainConn = await tryConnectMainChrome(mainPortFile, null, false);
    if (mainConn) {
      mainConn.cdp?.close();
      process.stdout.write(
        JSON.stringify({
          ok: true,
          running: true,
          source: 'main-chrome',
          port: mainConn.port,
          tabs: mainConn.tabs.map(({ id, title, url }) => ({ id, title, url })),
        }),
      );
      return;
    }
    const kounterConn = await tryConnectKounterChrome(cdpPort, null, false);
    if (kounterConn) {
      process.stdout.write(
        JSON.stringify({
          ok: true,
          running: true,
          source: 'kounter-chrome',
          port: kounterConn.port,
          tabs: kounterConn.tabs.map(({ id, title, url }) => ({ id, title, url })),
        }),
      );
      return;
    }
    process.stdout.write(JSON.stringify({ ok: true, running: false, source: 'none', tabs: [] }));
    return;
  }

  // Use a silent background tab (`background: true`) for URL & batch modes so we never hijack the user's active tab!
  const wantBackgroundTab = (mode === 'batch' || mode === 'url') && !job.tabId;

  // Prefer User's ALREADY SIGNED-IN Main Chrome (`DevToolsActivePort`), then Kounter Chrome (:9229)
  let conn = await tryConnectMainChrome(mainPortFile, job.tabId || null, true, wantBackgroundTab);
  if (!conn) {
    conn = await tryConnectKounterChrome(cdpPort, job.tabId || null, true, wantBackgroundTab);
  }
  let cleanup = conn?.cleanup || null;

  if (mode === 'active-tab' && !conn) {
    throw new Error(
      'Chưa kết nối được Chrome. Trên Chrome đang đăng nhập, mở chrome://inspect/#remote-debugging → bật "Allow remote debugging" (hoặc bấm "Mở Chrome Kounter riêng").',
    );
  }

  if (!conn) {
    if (!chromeBin || !fs.existsSync(chromeBin)) {
      throw new Error('Không tìm thấy Google Chrome / Chromium trên máy để chụp Live App.');
    }
    const initW = Number(job.width || job.items?.[0]?.width || 1440);
    const initH = Number(job.height || job.items?.[0]?.height || 900);
    const launched = await launchIsolatedHeadless(chromeBin, initW, initH);
    conn = launched;
    cleanup = launched.cleanup;
  }

  const { cdp, sessionId, source } = conn;
  const usingPersistent = source === 'main-chrome' || source === 'kounter-chrome';
  const usedBackgroundTab = Boolean(conn.backgroundTargetId);
  try {
    await cdp.send('Page.enable', {}, sessionId);
    await cdp.send('Runtime.enable', {}, sessionId);
    if (usedBackgroundTab) {
      // Ensure Angular/charts render smoothly inside the hidden background tab without stealing OS focus
      await cdp.send('Emulation.setFocusEmulationEnabled', { enabled: true }, sessionId).catch(() => {});
    }

    if (mode === 'active-tab') {
      const resizeViewport = Boolean(job.resizeViewport);
      const width = Number(job.width) || 1440;
      const height = Number(job.height) || 900;
      if (resizeViewport) {
        await cdp.send(
          'Emulation.setDeviceMetricsOverride',
          {
            width,
            height,
            deviceScaleFactor: 2,
            mobile: width <= 600,
          },
          sessionId,
        );
        await sleep(250);
      }
      const meta = await captureToPng(cdp, sessionId, job.outPng, {
        width: resizeViewport ? width : 0,
        height: resizeViewport ? height : 0,
        selector: job.selector || '',
        outDomJson: job.outDomJson || '',
      });
      if (resizeViewport) {
        await cdp.send('Emulation.clearDeviceMetricsOverride', {}, sessionId).catch(() => {});
      }
      process.stdout.write(
        JSON.stringify({ ok: true, usedPersistentChrome: true, chromeSource: source, ...meta }),
      );
      return;
    }

    if (mode === 'url') {
      const width = Number(job.width) || 1440;
      const height = Number(job.height) || 900;
      await cdp.send(
        'Emulation.setDeviceMetricsOverride',
        {
          width,
          height,
          deviceScaleFactor: 2,
          mobile: width <= 600,
        },
        sessionId,
      );
      await cdp.send('Page.navigate', { url: job.url }, sessionId);
      await waitPageReady(cdp, sessionId, job.waitMs);
      const meta = await captureToPng(cdp, sessionId, job.outPng, {
        url: job.url,
        width,
        height,
        selector: job.selector || '',
        outDomJson: job.outDomJson || '',
      });
      if (usingPersistent) {
        await cdp.send('Emulation.clearDeviceMetricsOverride', {}, sessionId).catch(() => {});
      }
      process.stdout.write(
        JSON.stringify({
          ok: true,
          usedPersistentChrome: usingPersistent,
          usedBackgroundTab,
          chromeSource: source,
          ...meta,
        }),
      );
      return;
    }

    if (mode === 'batch') {
      const items = Array.isArray(job.items) ? job.items : [];
      const results = [];
      for (const item of items) {
        const width = Number(item.width) || 1440;
        const height = Number(item.height) || 900;
        try {
          await cdp.send(
            'Emulation.setDeviceMetricsOverride',
            {
              width,
              height,
              deviceScaleFactor: 2,
              mobile: width <= 600,
            },
            sessionId,
          );
          await cdp.send('Page.navigate', { url: item.url }, sessionId);
          await waitPageReady(cdp, sessionId, item.waitMs || 1800);
          const meta = await captureToPng(cdp, sessionId, item.outPng, {
            url: item.url,
            width,
            height,
            selector: item.selector || '',
            outDomJson: item.outDomJson || '',
          });
          results.push({ screenId: item.screenId, ok: true, ...meta });
        } catch (err) {
          results.push({ screenId: item.screenId, ok: false, error: err?.message || String(err) });
        }
      }
      if (usingPersistent && !usedBackgroundTab) {
        await cdp.send('Emulation.clearDeviceMetricsOverride', {}, sessionId).catch(() => {});
      }
      process.stdout.write(
        JSON.stringify({
          ok: true,
          usedPersistentChrome: usingPersistent,
          usedBackgroundTab,
          chromeSource: source,
          results,
        }),
      );
      return;
    }

    throw new Error(`Chế độ chụp không hợp lệ: ${mode}`);
  } finally {
    if (cleanup) {
      await Promise.resolve(cleanup()).catch(() => {});
    }
    cdp.close();
  }
}

main().catch((err) => {
  process.stderr.write(`${err?.message || String(err)}\n`);
  process.exit(1);
});
