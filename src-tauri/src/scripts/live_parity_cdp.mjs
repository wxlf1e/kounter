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
    this.listeners = new Map();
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
        return;
      }
      if (!msg.id && msg.method) {
        const fns = this.listeners.get(msg.method);
        if (fns) {
          for (const fn of [...fns]) {
            try {
              fn(msg.params || {}, msg.sessionId || null);
            } catch {
              // ignore listener errors
            }
          }
        }
      }
    });
  }

  on(method, fn) {
    let set = this.listeners.get(method);
    if (!set) {
      set = new Set();
      this.listeners.set(method, set);
    }
    set.add(fn);
  }

  off(method, fn) {
    const set = this.listeners.get(method);
    if (set) {
      set.delete(fn);
      if (set.size === 0) this.listeners.delete(method);
    }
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

async function launchIsolatedHeadless(chromeBin, width, height, opts = {}) {
  const persistentDir = opts.profileDir && !opts.ephemeralProfile ? String(opts.profileDir).trim() : '';
  const isTempDir = !persistentDir;
  const userDataDir = persistentDir || fs.mkdtempSync(path.join(os.tmpdir(), 'kounter-parity-'));
  fs.mkdirSync(userDataDir, { recursive: true });
  const proc = spawn(
    chromeBin,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      '--ignore-certificate-errors',
      '--hide-scrollbars',
      '--remote-debugging-port=0',
      `--user-data-dir=${userDataDir}`,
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
    if (isTempDir) {
      fs.rmSync(userDataDir, { recursive: true, force: true });
    }
    throw new Error('Không tìm thấy page target trong Chrome headless.');
  }

  return {
    cdp: new CdpSession(target.webSocketDebuggerUrl),
    sessionId: null,
    source: persistentDir ? 'headless-profile' : 'headless',
    cleanup: async () => {
      if (proc.exitCode === null) {
        try {
          proc.kill('SIGTERM');
        } catch {}
        await new Promise((resolve) => {
          const t = setTimeout(() => {
            try {
              proc.kill('SIGKILL');
            } catch {}
            resolve();
          }, 800);
          proc.once('exit', () => {
            clearTimeout(t);
            resolve();
          });
        });
      }
      if (isTempDir) {
        try {
          fs.rmSync(userDataDir, { recursive: true, force: true });
        } catch {}
      }
    },
  };
}

function isDataApiUrl(rawUrl) {
  const u = String(rawUrl || '').trim();
  if (!/^https?:\/\//i.test(u)) return false;
  let pathname = '';
  try {
    pathname = new URL(u).pathname.toLowerCase();
  } catch {
    pathname = u.toLowerCase();
  }
  const staticExts = [
    '.js', '.mjs', '.css', '.scss', '.png', '.jpg', '.jpeg', '.webp', '.gif', '.svg',
    '.woff', '.woff2', '.ttf', '.eot', '.ico', '.map',
  ];
  if (staticExts.some((ext) => pathname.endsWith(ext))) return false;
  if (
    pathname.includes('/assets/') ||
    pathname.includes('/i18n/') ||
    pathname.includes('sockjs') ||
    pathname.includes('hot-update') ||
    pathname.includes('/@vite')
  ) {
    return false;
  }
  const authOrShellSegs = [
    '/auth', '/login', '/logout', '/token', '/refresh',
    '/me', '/profile', '/user-info', '/permission', '/permissions',
    '/menu', '/menus', '/config', '/health',
  ];
  if (authOrShellSegs.some((seg) => pathname === seg || pathname.endsWith(seg) || pathname.includes(`${seg}/`))) {
    return false;
  }
  return true;
}

const LIST_ARRAY_KEYS = new Set([
  'content', 'items', 'records', 'rows', 'list', 'results', 'data',
  'employees', 'packages', 'orders', 'members', 'notifications',
]);
const LIST_COUNT_KEYS = new Set([
  'total', 'totalelements', 'totalcount', 'totalitems', 'totalrecords', 'count', 'totalpages',
]);
const LIST_NESTED_KEYS = new Set(['data', 'result', 'payload', 'page']);

function emptyJsonListEnvelope(val, depth = 0) {
  if (depth > 3 || val == null) return { changed: false, value: val };
  if (Array.isArray(val)) {
    return { changed: true, value: [] };
  }
  if (typeof val !== 'object') return { changed: false, value: val };
  let changed = false;
  const out = {};
  for (const [k, v] of Object.entries(val)) {
    const low = k.toLowerCase();
    if (Array.isArray(v) && LIST_ARRAY_KEYS.has(low)) {
      out[k] = [];
      changed = true;
    } else if (typeof v === 'number' && LIST_COUNT_KEYS.has(low)) {
      out[k] = 0;
      if (v !== 0) changed = true;
    } else if (v && typeof v === 'object' && LIST_NESTED_KEYS.has(low)) {
      const sub = emptyJsonListEnvelope(v, depth + 1);
      out[k] = sub.value;
      if (sub.changed) changed = true;
    } else {
      out[k] = v;
    }
  }
  return { changed, value: out };
}

async function setupApiIntercept(cdp, sessionId, rawMode) {
  const apiMode = String(rawMode || 'none').trim().toLowerCase();
  if (!apiMode || apiMode === 'none') {
    return { cleanup: async () => {}, interceptedCount: () => 0 };
  }

  let count = 0;
  const heldRequests = new Set();
  const stage = apiMode === 'empty' ? 'Response' : 'Request';

  const onPaused = (params, evSessionId) => {
    if (sessionId && evSessionId && evSessionId !== sessionId) return;
    const requestId = params.requestId;
    if (!requestId) return;
    const url = params.request?.url || '';
    const method = String(params.request?.method || 'GET').toUpperCase();
    const isResponseStage = typeof params.responseStatusCode === 'number';

    const fallbackContinue = () =>
      (isResponseStage
        ? cdp.send('Fetch.continueResponse', { requestId }, sessionId)
        : cdp.send('Fetch.continueRequest', { requestId }, sessionId)
      ).catch(() => {});

    void (async () => {
      try {
        if (method === 'OPTIONS' || !isDataApiUrl(url)) {
          await fallbackContinue();
          return;
        }

        if (apiMode === 'error') {
          if (method !== 'GET' && method !== 'POST') {
            await fallbackContinue();
            return;
          }
          count += 1;
          const reqOrigin = params.request?.headers?.Origin || params.request?.headers?.origin || '';
          const corsHeaders = reqOrigin
            ? [
                { name: 'access-control-allow-origin', value: String(reqOrigin) },
                { name: 'access-control-allow-credentials', value: 'true' },
              ]
            : [{ name: 'access-control-allow-origin', value: '*' }];
          const body = Buffer.from(
            JSON.stringify({ code: 'INTERNAL_ERROR', message: 'Simulated 500 error' }),
            'utf8',
          ).toString('base64');
          await cdp.send(
            'Fetch.fulfillRequest',
            {
              requestId,
              responseCode: 500,
              responseHeaders: [
                { name: 'content-type', value: 'application/json; charset=utf-8' },
                ...corsHeaders,
              ],
              body,
            },
            sessionId,
          );
          return;
        }

        if (apiMode === 'loading') {
          if (method !== 'GET' && method !== 'POST') {
            await fallbackContinue();
            return;
          }
          count += 1;
          heldRequests.add(requestId);
          return;
        }

        if (apiMode === 'empty') {
          const status = Number(params.responseStatusCode || 0);
          const rawHeaders = Array.isArray(params.responseHeaders) ? params.responseHeaders : [];
          const ct = rawHeaders.find((h) => String(h.name || '').toLowerCase() === 'content-type')?.value || '';
          if (status < 200 || status >= 300 || !String(ct).toLowerCase().includes('json')) {
            await fallbackContinue();
            return;
          }
          const bodyRes = await cdp.send('Fetch.getResponseBody', { requestId }, sessionId);
          const rawStr = bodyRes?.base64Encoded
            ? Buffer.from(bodyRes.body || '', 'base64').toString('utf8')
            : String(bodyRes?.body || '');
          let parsed;
          try {
            parsed = JSON.parse(rawStr);
          } catch {
            await fallbackContinue();
            return;
          }
          const emptied = emptyJsonListEnvelope(parsed);
          if (!emptied.changed) {
            await fallbackContinue();
            return;
          }
          count += 1;
          const jsonStr = JSON.stringify(emptied.value);
          const nextHeaders = rawHeaders.filter((h) => {
            const n = String(h.name || '').toLowerCase();
            return n !== 'content-length' && n !== 'content-encoding' && n !== 'transfer-encoding';
          });
          await cdp.send(
            'Fetch.fulfillRequest',
            {
              requestId,
              responseCode: status,
              responseHeaders: nextHeaders,
              body: Buffer.from(jsonStr, 'utf8').toString('base64'),
            },
            sessionId,
          );
          return;
        }

        await fallbackContinue();
      } catch {
        await fallbackContinue();
      }
    })();
  };

  cdp.on('Fetch.requestPaused', onPaused);
  await cdp.send(
    'Fetch.enable',
    {
      patterns: [
        { urlPattern: '*', resourceType: 'XHR', requestStage: stage },
        { urlPattern: '*', resourceType: 'Fetch', requestStage: stage },
      ],
    },
    sessionId,
  );

  return {
    interceptedCount: () => count,
    cleanup: async () => {
      cdp.off('Fetch.requestPaused', onPaused);
      for (const reqId of heldRequests) {
        await cdp.send('Fetch.failRequest', { requestId: reqId, errorReason: 'Aborted' }, sessionId).catch(() => {});
      }
      heldRequests.clear();
      await cdp.send('Fetch.disable', {}, sessionId).catch(() => {});
    },
  };
}

async function tryClickTrigger(cdp, sessionId, rawTrigger) {
  const trigger = String(rawTrigger || '').trim();
  if (!trigger) return { triggered: true, matchedText: '' };
  const res = await cdp
    .evalJs(
      `(() => {
    const fold = (s) => String(s || '')
      .normalize('NFD')
      .replace(/[\\u0300-\\u036f]/g, '')
      .replace(/đ/g, 'd')
      .replace(/Đ/g, 'd')
      .toLowerCase()
      .replace(/\\s+/g, ' ')
      .trim();
    const needle = fold(${JSON.stringify(trigger)});
    if (!needle) return { triggered: false, reason: 'Thiếu tên nút kích hoạt.' };
    const candidates = Array.from(document.querySelectorAll('button, a, [role="button"], [role="tab"], [role="menuitem"], .ant-btn, .btn, [data-testid]'));
    const visible = candidates.filter((el) => {
      if (el.disabled || el.getAttribute('aria-disabled') === 'true') return false;
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity || '1') <= 0.02) return false;
      const r = el.getBoundingClientRect();
      return Boolean(r && r.width > 4 && r.height > 4);
    });
    const labelOf = (el) => fold(el.innerText || el.textContent || el.getAttribute('aria-label') || el.getAttribute('title') || el.getAttribute('data-testid') || '');
    const DESTRUCTIVE_SHORT = new Set(['xoa', 'delete', 'remove', 'huy', 'cancel', 'dong', 'close']);
    let chosen = visible.find((el) => labelOf(el) === needle);
    if (!chosen) {
      chosen = visible.find((el) => {
        const lbl = labelOf(el);
        return lbl && (lbl.startsWith(needle) || needle.startsWith(lbl + ' '));
      });
    }
    if (!chosen) {
      chosen = visible.find((el) => {
        const lbl = labelOf(el);
        if (!lbl || lbl.length < 4 || DESTRUCTIVE_SHORT.has(lbl)) return false;
        return lbl.includes(needle);
      });
    }
    if (!chosen) {
      return { triggered: false, reason: 'Không tìm thấy nút "' + ${JSON.stringify(trigger)} + '" để tự mở component — cần mở tay rồi bấm "Soi màn đang mở".' };
    }
    try { chosen.scrollIntoView({ block: 'center', inline: 'center' }); } catch {}
    chosen.click();
    return { triggered: true, matchedText: (chosen.innerText || chosen.textContent || '').trim() };
  })()`,
      sessionId,
    )
    .catch((err) => ({ triggered: false, reason: err?.message || 'Lỗi click trigger tự động.' }));
  if (res?.triggered) {
    await sleep(650);
  }
  return res || { triggered: false, reason: 'Không kích hoạt được nút mở component.' };
}

async function navigateAndWaitReady(cdp, sessionId, url, waitMs, forceBlankReset = false) {
  if (forceBlankReset) {
    await cdp.send('Page.navigate', { url: 'about:blank' }, sessionId).catch(() => {});
    await sleep(120);
  }
  let loadFired = false;
  const onLoad = (_params, evSessionId) => {
    if (!sessionId || !evSessionId || evSessionId === sessionId) {
      loadFired = true;
    }
  };
  cdp.on('Page.loadEventFired', onLoad);
  try {
    await cdp.send('Page.navigate', { url }, sessionId);
    const deadline = Date.now() + 12000;
    while (Date.now() < deadline && !loadFired) {
      try {
        const ready = await cdp.evalJs('document.readyState', sessionId);
        if (ready === 'complete') break;
      } catch {
        // navigation still transitioning
      }
      await sleep(150);
    }
  } finally {
    cdp.off('Page.loadEventFired', onLoad);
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
    const rootRect = rootSel && root !== document.body ? root.getBoundingClientRect() : null;
    const baseLeft = rootRect ? rootRect.left : 0;
    const baseTop = rootRect ? rootRect.top : 0;
    const baseW = rootRect ? Math.max(1, rootRect.width) : (window.innerWidth || 1440);
    const baseH = rootRect ? Math.max(1, rootRect.height) : (window.innerHeight || 900);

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

    const RE_SHARED_HOST_TAG = /^(?:app-(?:base|shared|common|ui|core)-|app-(?:button|modal-layout|popup-confirm|schedule-popup|upload-modal|stepper-|sticker|image-cropper|loading-overlay|header|sidebar|navbar|footer|toast|confirm|dialog|table|pagination|breadcrumb|dropdown|select|datepicker|date-range|badge|status|chip|tag|avatar|tabs|card|empty|skeleton)|nz-|p-|mat-|cdk-|el-|mui-|ant-)/i;
    const RE_SHARED_CLASS = /^(?:ant-|nz-|p-|mat-|cdk-|el-|ngx-toastr|toast-|oa-(?:header|nav|page|title|content|create-btn|table|status|btn|modal|card|badge|chip|input|select|tab|filter|pagination)|base-|shared-|common-|ui-)/i;

    const detectSharedComponent = (el) => {
      let cur = el;
      let fallbackClass = '';
      for (let depth = 0; depth < 12 && cur && cur !== document.body && cur !== document.documentElement; depth++) {
        const tag = (cur.tagName || '').toLowerCase();
        if (tag.includes('-') && RE_SHARED_HOST_TAG.test(tag)) {
          return tag;
        }
        if (depth <= 3 && !fallbackClass) {
          const rawCls = typeof cur.className === 'string' ? cur.className : '';
          const hit = rawCls
            .split(/\\s+/)
            .map((c) => c.trim())
            .find((c) => c && RE_SHARED_CLASS.test(c));
          if (hit) {
            fallbackClass = '.' + hit;
          }
        }
        cur = cur.parentElement;
      }
      return fallbackClass;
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
        rect: {
          x: Math.round(rect.left - baseLeft),
          y: Math.round(rect.top - baseTop),
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        },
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
        sharedComponent: detectSharedComponent(el),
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
          x: Math.round(r.left - baseLeft),
          y: Math.round(r.top - baseTop),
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
        sharedComponent: detectSharedComponent(inp),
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
          x: Math.round(r.left - baseLeft),
          y: Math.round(r.top - baseTop),
          width: Math.round(r.width),
          height: Math.round(r.height),
        },
      });
    }

    return {
      url: location.href,
      title: document.title,
      viewportWidth: Math.round(baseW),
      viewportHeight: Math.round(baseH),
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
  const wantBeyond = Boolean(clip || Number(opts.height || 0) > 1600 || opts.fullPage);
  const params = {
    format: 'png',
    fromSurface: true,
    ...(clip ? { clip } : {}),
    ...(wantBeyond ? { captureBeyondViewport: true } : {}),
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

  if (mode === 'refresh-gdocs-toc') {
    const docUrl = String(job.url || '').trim();
    const searchText = String(job.tocSearchText || '').trim();
    if (!docUrl) {
      process.stdout.write(JSON.stringify({ ok: false, refreshed: false, reason: 'missing_url' }));
      return;
    }

    const withTimeout = (promise, ms) =>
      new Promise((resolve) => {
        let settled = false;
        const t = setTimeout(() => {
          if (!settled) {
            settled = true;
            resolve(null);
          }
        }, ms);
        promise
          .then((v) => {
            if (!settled) {
              settled = true;
              clearTimeout(t);
              resolve(v);
            }
          })
          .catch(() => {
            if (!settled) {
              settled = true;
              clearTimeout(t);
              resolve(null);
            }
          });
      });

    // Prefer already-signed-in Main Chrome (fast 4.5s guard against unapproved consent prompt),
    // then Kounter persistent Chrome (:9229). Never spawn an unauthenticated headless browser.
    let tocConn = await withTimeout(tryConnectMainChrome(mainPortFile, null, true, true), 4500);
    if (!tocConn) {
      tocConn = await withTimeout(tryConnectKounterChrome(cdpPort, null, true, true), 3000);
    }
    if (!tocConn) {
      process.stdout.write(
        JSON.stringify({ ok: false, refreshed: false, reason: 'no_chrome_cdp' }),
      );
      return;
    }

    const { cdp: tCdp, sessionId: tSid, source: tSource, cleanup: tCleanup } = tocConn;
    try {
      await tCdp.send('Page.enable', {}, tSid);
      await tCdp.send('Runtime.enable', {}, tSid);
      await tCdp.send('Emulation.setFocusEmulationEnabled', { enabled: true }, tSid).catch(() => {});
      await tCdp.send('Page.navigate', { url: docUrl }, tSid);

      // Wait for Google Docs editor canvas or detect sign-in redirect early.
      let editorReady = false;
      let redirectedToLogin = false;
      for (let i = 0; i < 30; i++) {
        await sleep(500);
        const st = await tCdp
          .evalJs(
            `(() => ({
              url: String(location.href || ''),
              hasEditor: Boolean(document.querySelector('.kix-appview-editor, .kix-page-paginated')),
              canEdit: !document.querySelector('.docs-readonly-mode-badge'),
            }))()`,
            tSid,
          )
          .catch(() => null);
        if (st && /accounts\.google\.com/i.test(st.url)) {
          redirectedToLogin = true;
          break;
        }
        if (st && st.hasEditor) {
          editorReady = true;
          break;
        }
      }

      if (redirectedToLogin) {
        process.stdout.write(
          JSON.stringify({ ok: false, refreshed: false, reason: 'not_signed_in', chromeSource: tSource }),
        );
        return;
      }
      if (!editorReady) {
        process.stdout.write(
          JSON.stringify({ ok: false, refreshed: false, reason: 'editor_timeout', chromeSource: tSource }),
        );
        return;
      }

      await sleep(1400);

      const findRefreshBtnRect = async () =>
        tCdp
          .evalJs(
            `(() => {
              const sels = [
                '[aria-label*="Cập nhật mục lục" i]',
                '[aria-label*="Update table of contents" i]',
                '[data-tooltip*="Cập nhật mục lục" i]',
                '[data-tooltip*="Update table of contents" i]',
                '.kix-toc-refresh-button',
              ];
              for (const sel of sels) {
                const nodes = document.querySelectorAll(sel);
                for (const el of nodes) {
                  const r = el.getBoundingClientRect();
                  const st = getComputedStyle(el);
                  if (r.width > 4 && r.height > 4 && st.visibility !== 'hidden' && st.display !== 'none') {
                    return { x: r.left + r.width / 2, y: r.top + r.height / 2, sel };
                  }
                }
              }
              return null;
            })()`,
            tSid,
          )
          .catch(() => null);

      const dispatchKey = async (key, code, keyCode, modifiers = 0) => {
        await tCdp.send('Input.dispatchKeyEvent', {
          type: 'keyDown',
          key,
          code,
          windowsVirtualKeyCode: keyCode,
          nativeVirtualKeyCode: keyCode,
          modifiers,
        }, tSid);
        await tCdp.send('Input.dispatchKeyEvent', {
          type: 'keyUp',
          key,
          code,
          windowsVirtualKeyCode: keyCode,
          nativeVirtualKeyCode: keyCode,
          modifiers,
        }, tSid);
      };

      const clickPoint = async (x, y) => {
        await tCdp.send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x,
          y,
          button: 'none',
        }, tSid);
        await tCdp.send('Input.dispatchMouseEvent', {
          type: 'mousePressed',
          x,
          y,
          button: 'left',
          clickCount: 1,
        }, tSid);
        await tCdp.send('Input.dispatchMouseEvent', {
          type: 'mouseReleased',
          x,
          y,
          button: 'left',
          clickCount: 1,
        }, tSid);
      };

      let btn = await findRefreshBtnRect();

      // Try clicking any rendered TOC overlay element if present in DOM.
      if (!btn) {
        const tocBox = await tCdp
          .evalJs(
            `(() => {
              const el = document.querySelector('.kix-toc-overlay, .kix-toc-renderer, [class*="kix-toc"]');
              if (!el) return null;
              const r = el.getBoundingClientRect();
              return r.width > 10 && r.height > 10 ? { x: r.left + 20, y: r.top + 16 } : null;
            })()`,
            tSid,
          )
          .catch(() => null);
        if (tocBox) {
          await clickPoint(tocBox.x, tocBox.y);
          await sleep(500);
          btn = await findRefreshBtnRect();
        }
      }

      // Reliable Canvas-editor path: open Docs Find (Cmd/Ctrl+F) with the first TOC entry text,
      // press Enter then Escape so the editor caret lands directly inside the TOC and displays ↻.
      if (!btn && searchText) {
        const isMac = process.platform === 'darwin';
        const findMod = isMac ? 4 : 2; // 4 = Meta, 2 = Ctrl
        await dispatchKey('f', 'KeyF', 70, findMod);
        await sleep(450);

        const focusedFind = await tCdp
          .evalJs(
            `(() => {
              const inp = document.querySelector('input.docs-findinput-input, input[aria-label*="Find in document" i], input[aria-label*="Tìm trong tài liệu" i]');
              if (!inp) return false;
              inp.focus();
              inp.select();
              return true;
            })()`,
            tSid,
          )
          .catch(() => false);

        if (focusedFind) {
          await tCdp.send('Input.insertText', { text: searchText }, tSid);
          await sleep(300);

          for (let attempt = 0; attempt < 3 && !btn; attempt++) {
            await dispatchKey('Enter', 'Enter', 13, 0);
            await sleep(450);
            await dispatchKey('Escape', 'Escape', 27, 0);
            await sleep(600);
            btn = await findRefreshBtnRect();
            if (!btn && attempt < 2) {
              await dispatchKey('f', 'KeyF', 70, findMod);
              await sleep(300);
            }
          }
        }
      }

      if (!btn) {
        process.stdout.write(
          JSON.stringify({ ok: false, refreshed: false, reason: 'toc_button_not_found', chromeSource: tSource }),
        );
        return;
      }

      await clickPoint(btn.x, btn.y);
      await tCdp
        .evalJs(
          `(() => {
            const el = document.querySelector(${JSON.stringify(btn.sel)});
            if (el && typeof el.click === 'function') el.click();
          })()`,
          tSid,
        )
        .catch(() => {});

      // Wait briefly for Google Docs to persist the refreshed TOC to Drive.
      for (let i = 0; i < 10; i++) {
        await sleep(350);
        const saved = await tCdp
          .evalJs(
            `(() => {
              const el = document.querySelector('.docs-save-indicator-caption, [aria-label*="Saved to Drive" i], [aria-label*="Đã lưu vào Drive" i]');
              const t = (el?.textContent || el?.getAttribute?.('aria-label') || '').toLowerCase();
              return t.includes('saved') || t.includes('đã lưu');
            })()`,
            tSid,
          )
          .catch(() => false);
        if (saved && i >= 3) break;
      }

      process.stdout.write(
        JSON.stringify({ ok: true, refreshed: true, chromeSource: tSource }),
      );
      return;
    } finally {
      if (tCleanup) {
        await Promise.resolve(tCleanup()).catch(() => {});
      }
      tCdp.close();
    }
  }

  // Isolate headless test runs when requested so personal/Kounter Chrome tabs are untouched.
  const headlessOnly = Boolean(job.headlessOnly);
  const ephemeralProfile = Boolean(job.ephemeralProfile);
  const headlessProfileDir = !ephemeralProfile && job.headlessProfileDir ? String(job.headlessProfileDir).trim() : '';

  // Use a silent background tab (`background: true`) for URL & batch modes so we never hijack the user's active tab!
  const wantBackgroundTab = (mode === 'batch' || mode === 'url') && !job.tabId;

  // Prefer User's ALREADY SIGNED-IN Main Chrome (`DevToolsActivePort`), then Kounter Chrome (:9229)
  let conn = headlessOnly ? null : await tryConnectMainChrome(mainPortFile, job.tabId || null, true, wantBackgroundTab);
  if (!conn && (!headlessOnly || headlessProfileDir)) {
    // Reuse running Kounter Chrome (:9229) via silent background tab when it holds the persistent profile lock
    conn = await tryConnectKounterChrome(cdpPort, headlessOnly ? null : (job.tabId || null), true, wantBackgroundTab || headlessOnly);
  }
  let cleanup = conn?.cleanup || null;

  if (mode === 'active-tab' && !conn) {
    throw new Error(
      'Chưa kết nối được Chrome. Trên Chrome đang đăng nhập, mở chrome://inspect/#remote-debugging → bật "Allow remote debugging" (hoặc bấm "Mở Chrome Kounter riêng").',
    );
  }

  if (!conn) {
    const resolvedBin =
      chromeBin && fs.existsSync(chromeBin)
        ? chromeBin
        : ['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome', '/usr/bin/chromium'].find(
            (p) => fs.existsSync(p),
          ) || '';
    if (!resolvedBin) {
      throw new Error('Không tìm thấy Google Chrome / Chromium trên máy để chụp Live App.');
    }
    const initW = Number(job.width || job.items?.[0]?.width || 1440);
    const initH = Number(job.height || job.items?.[0]?.height || 900);
    const launched = await launchIsolatedHeadless(resolvedBin, initW, initH, {
      profileDir: headlessProfileDir,
      ephemeralProfile,
    });
    conn = launched;
    cleanup = launched.cleanup;
  }

  const { cdp, sessionId, source } = conn;
  const usingPersistent = source === 'main-chrome' || source === 'kounter-chrome' || source === 'headless-profile';
  const usedBackgroundTab = Boolean(conn.backgroundTargetId);
  try {
    await cdp.send('Page.enable', {}, sessionId);
    await cdp.send('Runtime.enable', {}, sessionId);
    await cdp.send('Security.setIgnoreCertificateErrors', { ignore: true }, sessionId).catch(() => {});
    if (job.initStorage && typeof job.initStorage === 'object' && Object.keys(job.initStorage).length > 0) {
      const storageJson = JSON.stringify(job.initStorage);
      await cdp
        .send(
          'Page.addScriptToEvaluateOnNewDocument',
          {
            source: `(() => {
              try {
                const entries = ${storageJson};
                for (const [k, v] of Object.entries(entries)) {
                  localStorage.setItem(k, typeof v === 'string' ? v : JSON.stringify(v));
                }
              } catch {}
            })();`,
          },
          sessionId,
        )
        .catch(() => {});
    }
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
      const apiMode = job.apiMode || 'none';
      const triggerText = job.triggerText || '';
      const intercept = await setupApiIntercept(cdp, sessionId, apiMode);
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
        const effWait = apiMode === 'loading' ? Math.min(Number(job.waitMs) || 700, 800) : job.waitMs;
        await navigateAndWaitReady(cdp, sessionId, job.url, effWait, false);
        if (triggerText) {
          const trig = await tryClickTrigger(cdp, sessionId, triggerText);
          if (!trig.triggered) {
            throw new Error(trig.reason || 'Không kích hoạt được nút mở component.');
          }
        }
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
            apiMode,
            interceptedCount: intercept.interceptedCount(),
            ...meta,
          }),
        );
      } finally {
        await intercept.cleanup();
      }
      return;
    }

    if (mode === 'batch') {
      const items = Array.isArray(job.items) ? job.items : [];
      const results = [];
      let prevUrl = '';
      for (const item of items) {
        const width = Number(item.width) || 1440;
        const height = Number(item.height) || 900;
        const apiMode = item.apiMode || 'none';
        const triggerText = item.triggerText || '';
        const sameUrlAsPrev = Boolean(prevUrl && prevUrl === item.url);
        prevUrl = item.url;
        const intercept = await setupApiIntercept(cdp, sessionId, apiMode);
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
          const effWait = apiMode === 'loading' ? Math.min(Number(item.waitMs) || 700, 800) : (item.waitMs || 1800);
          await navigateAndWaitReady(cdp, sessionId, item.url, effWait, sameUrlAsPrev);
          if (triggerText) {
            const trig = await tryClickTrigger(cdp, sessionId, triggerText);
            if (!trig.triggered) {
              results.push({
                screenId: item.screenId,
                ok: false,
                status: 'needs_manual',
                apiMode,
                interceptedCount: intercept.interceptedCount(),
                error: trig.reason || 'Cần mở tay component trên Chrome rồi bấm "Soi màn đang mở".',
              });
              continue;
            }
          }
          const meta = await captureToPng(cdp, sessionId, item.outPng, {
            url: item.url,
            width,
            height,
            selector: item.selector || '',
            outDomJson: item.outDomJson || '',
          });
          results.push({
            screenId: item.screenId,
            ok: true,
            status: 'ok',
            apiMode,
            interceptedCount: intercept.interceptedCount(),
            triggeredText: triggerText || undefined,
            ...meta,
          });
        } catch (err) {
          results.push({
            screenId: item.screenId,
            ok: false,
            status: 'error',
            apiMode,
            error: err?.message || String(err),
          });
        } finally {
          await intercept.cleanup();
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
