#!/usr/bin/env node
/**
 * Generic, config-driven Chrome CDP live screen & DOM bounding-rect capturer for Viettel OA TLGP.
 * Eliminates ad-hoc per-screen capture scripts: takes a declarative JSON capture plan,
 * launches headless Chrome once, auto-widens horizontal-scroll tables so all columns fit,
 * executes UI actions (click/fill/wait/fetch), captures @2x PNGs, and outputs `captured_dom_rects.json`.
 *
 * Usage:
 *   node tlgp_live_capture.mjs --plan capture_plan.json --out-dir ./raw
 */
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { spawn } from 'node:child_process';

const WINDOWS_CHROME_PATHS =
  process.platform === 'win32'
    ? [
        process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, 'Google/Chrome/Application/chrome.exe'),
        process.env['PROGRAMFILES(X86)'] &&
          path.join(process.env['PROGRAMFILES(X86)'], 'Google/Chrome/Application/chrome.exe'),
        process.env.LOCALAPPDATA && path.join(process.env.LOCALAPPDATA, 'Google/Chrome/Application/chrome.exe'),
        process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, 'Microsoft/Edge/Application/msedge.exe'),
        process.env['PROGRAMFILES(X86)'] &&
          path.join(process.env['PROGRAMFILES(X86)'], 'Microsoft/Edge/Application/msedge.exe'),
        process.env.PROGRAMFILES &&
          path.join(process.env.PROGRAMFILES, 'BraveSoftware/Brave-Browser/Application/brave.exe'),
      ]
    : [];

const DEFAULT_CHROME_PATHS = [
  process.env.CHROME_BIN,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/Applications/Brave Browser.app/Contents/MacOS/Brave Browser',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
  ...WINDOWS_CHROME_PATHS,
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
].filter(Boolean);

function resolveChromeBin() {
  for (const p of DEFAULT_CHROME_PATHS) {
    if (p && fs.existsSync(p)) return p;
  }
  throw new Error('Không tìm thấy trình duyệt Chrome/Chromium. Đặt biến môi trường CHROME_BIN nếu cài ở vị trí khác.');
}

function parseArgs(argv) {
  const args = {};
  for (let i = 2; i < argv.length; i++) {
    const k = argv[i];
    if (k.startsWith('--')) {
      const key = k.slice(2);
      const val = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : 'true';
      args[key] = val;
    }
  }
  return args;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

class CdpClient {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve);
      this.ws.addEventListener('error', reject);
    });
    this.ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(JSON.stringify(msg.error)));
        else resolve(msg.result);
      }
    });
  }

  async send(method, params = {}) {
    await this.ready;
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(expression) {
    const res = await this.send('Runtime.evaluate', {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error('Eval error: ' + JSON.stringify(res.exceptionDetails));
    }
    return res.result?.value;
  }

  async setViewport(width, height, dpr = 2) {
    await this.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: dpr,
      mobile: false,
    });
  }

  async screenshot(absPath) {
    const { data } = await this.send('Page.captureScreenshot', { format: 'png' });
    fs.mkdirSync(path.dirname(absPath), { recursive: true });
    fs.writeFileSync(absPath, Buffer.from(data, 'base64'));
    return absPath;
  }

  close() {
    try {
      this.ws.close();
    } catch {}
  }
}

async function launchChrome(profileDir, initWidth = 1440, initHeight = 960) {
  const chromeBin = resolveChromeBin();
  fs.rmSync(profileDir, { recursive: true, force: true });
  fs.mkdirSync(profileDir, { recursive: true });

  const proc = spawn(
    chromeBin,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      '--remote-debugging-port=0',
      `--user-data-dir=${profileDir}`,
      `--window-size=${initWidth},${initHeight}`,
      '--hide-scrollbars',
      'about:blank',
    ],
    { stdio: ['ignore', 'pipe', 'pipe'] },
  );

  const wsUrl = await new Promise((resolve, reject) => {
    let stderr = '';
    const timer = setTimeout(() => reject(new Error('Chrome startup timeout: ' + stderr)), 15000);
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
      reject(new Error(`Chrome exited early (${code}): ${stderr}`));
    });
  });

  const port = new URL(wsUrl).port;
  const targets = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json());
  const pageTarget = targets.find((t) => t.type === 'page');
  if (!pageTarget) throw new Error('No Chrome page target found');
  return { proc, pageWsUrl: pageTarget.webSocketDebuggerUrl };
}

async function waitForSelector(cdp, selector, timeoutMs = 20000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    const ok = await cdp.eval(`Boolean(document.querySelector(${JSON.stringify(selector)}))`);
    if (ok) return;
    await sleep(200);
  }
  const url = await cdp.eval('location.href');
  throw new Error(`Timeout waiting for selector ${selector} at ${url}`);
}

async function runAction(cdp, act) {
  if (act.type === 'navigate') {
    await cdp.send('Page.navigate', { url: act.url });
  } else if (act.type === 'waitFor') {
    await waitForSelector(cdp, act.selector, act.timeoutMs ?? 20000);
  } else if (act.type === 'sleep') {
    await sleep(act.ms ?? 300);
  } else if (act.type === 'click') {
    const idx = act.index ?? 0;
    await cdp.eval(`(() => {
      const list = Array.from(document.querySelectorAll(${JSON.stringify(act.selector)}));
      const el = list[${idx}];
      if (el) el.click();
    })()`);
  } else if (act.type === 'clickAll') {
    await cdp.eval(`(() => {
      const list = Array.from(document.querySelectorAll(${JSON.stringify(act.selector)}));
      const limit = ${act.limit ?? 'list.length'};
      list.slice(0, limit).forEach((el) => el.click());
    })()`);
  } else if (act.type === 'fill') {
    await cdp.eval(`(() => {
      const inp = document.querySelector(${JSON.stringify(act.selector)});
      if (inp) {
        inp.value = ${JSON.stringify(act.value ?? '')};
        inp.dispatchEvent(new Event('input', { bubbles: true }));
        inp.dispatchEvent(new Event('change', { bubbles: true }));
      }
    })()`);
  } else if (act.type === 'eval') {
    await cdp.eval(act.expression);
  }
  if (act.afterMs) await sleep(act.afterMs);
}

async function measureRects(cdp, specMap, dpr) {
  return await cdp.eval(`(() => {
    const dpr = ${dpr};
    const rectOf = (el, pad = 2, trim = null) => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return null;
      let x1 = (r.left - pad) * dpr;
      let y1 = (r.top - pad) * dpr;
      let x2 = (r.right + pad) * dpr;
      let y2 = (r.bottom + pad) * dpr;
      if (trim) {
        if (typeof trim.left === 'number') x1 += trim.left * dpr;
        if (typeof trim.top === 'number') y1 += trim.top * dpr;
        if (typeof trim.right === 'number') x2 -= trim.right * dpr;
        if (typeof trim.bottom === 'number') y2 -= trim.bottom * dpr;
      }
      return [Math.max(0, Math.round(x1)), Math.max(0, Math.round(y1)), Math.round(x2), Math.round(y2)];
    };
    const textRectOf = (el, pad = 2) => {
      if (!el) return null;
      const range = document.createRange();
      range.selectNodeContents(el);
      const r = range.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return rectOf(el, pad);
      return [
        Math.max(0, Math.round((r.left - pad) * dpr)),
        Math.max(0, Math.round((r.top - pad) * dpr)),
        Math.round((r.right + pad) * dpr),
        Math.round((r.bottom + pad) * dpr),
      ];
    };
    const out = {};
    const specs = ${JSON.stringify(specMap || {})};
    for (const [key, def] of Object.entries(specs)) {
      if (typeof def === 'string') {
        out[key] = rectOf(document.querySelector(def));
      } else if (def.union) {
        const rects = def.union.map((sel) => {
          if (typeof sel === 'string') return rectOf(document.querySelector(sel), def.pad ?? 2);
          const list = Array.from(document.querySelectorAll(sel.selector));
          return rectOf(list[sel.index ?? 0], def.pad ?? 2);
        }).filter(Boolean);
        if (rects.length) {
          out[key] = [
            Math.min(...rects.map((r) => r[0])),
            Math.min(...rects.map((r) => r[1])),
            Math.max(...rects.map((r) => r[2])),
            Math.max(...rects.map((r) => r[3])),
          ];
        } else {
          out[key] = null;
        }
      } else if (def.selector) {
        const list = Array.from(document.querySelectorAll(def.selector));
        const el = list[def.index ?? 0];
        out[key] = def.textTight ? textRectOf(el, def.pad ?? 2) : rectOf(el, def.pad ?? 2, def.trim ?? null);
      }
    }
    const missing = Object.entries(out).filter(([k, v]) => !k.startsWith('_') && v === null).map(([k]) => k);
    if (missing.length > 0) {
      out._missingKeys = missing;
      const hints = [];
      const nodes = document.querySelectorAll('h1,h2,h3,button,a,input,select,textarea,table,th,[role="dialog"],[role="menu"],[class*="modal"],[class*="drawer"],[class*="filter"],[class*="bulk"]');
      for (const el of nodes) {
        if (hints.length >= 25) break;
        const r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) continue;
        const cls = typeof el.className === 'string' ? el.className.trim().split(/\\s+/).slice(0, 3).join('.') : '';
        const txt = (el.textContent || el.getAttribute('placeholder') || el.getAttribute('aria-label') || '').trim().replace(/\\s+/g, ' ').slice(0, 36);
        hints.push(el.tagName.toLowerCase() + (el.id ? '#' + el.id : '') + (cls ? '.' + cls : '') + (txt ? ' [' + txt + ']' : ''));
      }
      out._hintElements = hints;
    }
    out._viewport = { width: Math.round(window.innerWidth * dpr), height: Math.round(window.innerHeight * dpr) };
    return out;
  })()`);
}

async function isHttpAlive(urlStr) {
  try {
    const r = await fetch(urlStr, { method: 'GET' });
    return r.status < 500;
  } catch {
    return false;
  }
}

async function waitForHttpReady(urlStr, timeoutMs = 90000, serverProc = null) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (serverProc && serverProc.exitCode !== null) {
      throw new Error(`Dev server exited early with code ${serverProc.exitCode} while waiting for ${urlStr}`);
    }
    if (await isHttpAlive(urlStr)) return;
    await sleep(200);
  }
  throw new Error(`Timeout waiting for dev server at ${urlStr}`);
}

function buildInitDocumentScript(plan) {
  const storage = plan.initStorage || null;
  const mockApis = Array.isArray(plan.mockApis) ? plan.mockApis : [];
  const customInit = typeof plan.initScript === 'string' ? plan.initScript : '';
  if (!storage && mockApis.length === 0 && !customInit) return '';

  return `(() => {
    try {
      const st = ${JSON.stringify(storage)};
      if (st && typeof st === 'object') {
        let localObj = null;
        if (st.localStorage && typeof st.localStorage === 'object') {
          localObj = st.localStorage;
        } else if (st.local && typeof st.local === 'object') {
          localObj = st.local;
        } else if (!st.local && !st.session && !st.localStorage && !st.sessionStorage) {
          localObj = st;
        }
        let sessObj = null;
        if (st.sessionStorage && typeof st.sessionStorage === 'object') {
          sessObj = st.sessionStorage;
        } else if (st.session && typeof st.session === 'object') {
          sessObj = st.session;
        }
        if (localObj) {
          for (const [k, v] of Object.entries(localObj)) {
            window.localStorage.setItem(k, typeof v === 'string' ? v : JSON.stringify(v));
          }
        }
        if (sessObj) {
          for (const [k, v] of Object.entries(sessObj)) {
            window.sessionStorage.setItem(k, typeof v === 'string' ? v : JSON.stringify(v));
          }
        }
      }
    } catch {}

    const MOCK_RULES = ${JSON.stringify(mockApis)};
    function matchMock(method, url) {
      const m = String(method || 'GET').toUpperCase();
      const u = String(url || '');
      for (const rule of MOCK_RULES) {
        if (rule.method && String(rule.method).toUpperCase() !== m) continue;
        if (rule.urlIncludes && !u.includes(rule.urlIncludes)) continue;
        if (rule.urlRegex) {
          try { if (!new RegExp(rule.urlRegex).test(u)) continue; } catch { continue; }
        }
        return rule;
      }
      return null;
    }

    if (MOCK_RULES.length > 0) {
      const origFetch = window.fetch ? window.fetch.bind(window) : null;
      if (origFetch) {
        window.fetch = async (input, init) => {
          const url = typeof input === 'string' ? input : (input && input.url) || '';
          const method = (init && init.method) || (typeof input === 'object' && input && input.method) || 'GET';
          const hit = matchMock(method, url);
          if (hit) {
            const bodyStr = typeof hit.body === 'string' ? hit.body : JSON.stringify(hit.body ?? {});
            return new Response(bodyStr, {
              status: hit.status ?? 200,
              headers: Object.assign({ 'Content-Type': 'application/json' }, hit.headers || {}),
            });
          }
          return origFetch(input, init);
        };
      }

      const origOpen = XMLHttpRequest.prototype.open;
      const origSend = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.open = function(method, url, ...rest) {
        this.__kounterMethod = method;
        this.__kounterUrl = typeof url === 'string' ? url : String(url || '');
        return origOpen.call(this, method, url, ...rest);
      };
      XMLHttpRequest.prototype.send = function(body) {
        const hit = matchMock(this.__kounterMethod, this.__kounterUrl);
        if (hit) {
          const status = hit.status ?? 200;
          const bodyStr = typeof hit.body === 'string' ? hit.body : JSON.stringify(hit.body ?? {});
          const rawHeaders = 'content-type: application/json\\r\\n';
          setTimeout(() => {
            try {
              const respVal = this.responseType === 'json'
                ? (typeof hit.body === 'string' ? JSON.parse(hit.body) : (hit.body ?? {}))
                : bodyStr;
              Object.defineProperty(this, 'readyState', { value: 4, configurable: true });
              Object.defineProperty(this, 'status', { value: status, configurable: true });
              Object.defineProperty(this, 'statusText', { value: status >= 200 && status < 300 ? 'OK' : 'Error', configurable: true });
              Object.defineProperty(this, 'responseURL', { value: this.__kounterUrl, configurable: true });
              Object.defineProperty(this, 'responseText', { value: bodyStr, configurable: true });
              Object.defineProperty(this, 'response', { value: respVal, configurable: true });
              this.getAllResponseHeaders = () => rawHeaders;
              this.getResponseHeader = (h) => String(h || '').toLowerCase() === 'content-type' ? 'application/json' : null;
              this.dispatchEvent(new Event('readystatechange'));
              this.dispatchEvent(new ProgressEvent('load'));
              this.dispatchEvent(new ProgressEvent('loadend'));
            } catch {}
          }, 15);
          return;
        }
        return origSend.call(this, body);
      };
    }

    ${customInit}
  })();`;
}

function stopProcessTree(proc) {
  if (!proc || proc.exitCode !== null) return;
  try {
    if (process.platform !== 'win32' && proc.pid) {
      process.kill(-proc.pid, 'SIGTERM');
    } else {
      proc.kill('SIGTERM');
    }
  } catch {
    try { proc.kill('SIGTERM'); } catch {}
  }
}

async function main() {
  const args = parseArgs(process.argv);
  if (!args.plan || !args['out-dir']) {
    console.error('Usage: node tlgp_live_capture.mjs --plan <plan.json> --out-dir <raw_dir>');
    process.exit(2);
  }
  const plan = JSON.parse(fs.readFileSync(path.resolve(args.plan), 'utf-8'));
  const outDir = path.resolve(args['out-dir']);
  fs.mkdirSync(outDir, { recursive: true });

  const firstNav = (plan.captures || [])
    .flatMap((c) => c.actions || [])
    .find((a) => a.type === 'navigate' && a.url);
  const readyUrl = plan.devServer?.readyUrl || firstNav?.url || '';
  let devServerProc = null;

  if (plan.devServer?.command && readyUrl && !(await isHttpAlive(readyUrl))) {
    devServerProc = spawn(plan.devServer.command, {
      cwd: plan.devServer.cwd || process.cwd(),
      shell: true,
      detached: process.platform !== 'win32',
      stdio: ['ignore', 'pipe', 'pipe'],
      env: process.env,
    });
    devServerProc.stderr?.on('data', () => {});
    devServerProc.stdout?.on('data', () => {});
  }

  try {
    if (readyUrl) {
      await waitForHttpReady(readyUrl, plan.devServer?.timeoutMs ?? 120000, devServerProc);
    }

    const dpr = Number(plan.dpr ?? 2);
    const profileDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tlgp-chrome-'));
    const { proc, pageWsUrl } = await launchChrome(profileDir, plan.initWidth ?? 1440, plan.initHeight ?? 960);
    const cdp = new CdpClient(pageWsUrl);
    const results = {};

    try {
      await cdp.send('Page.enable');
      await cdp.send('Runtime.enable');

      const initJs = buildInitDocumentScript(plan);
      if (initJs) {
        await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: initJs });
      }

      for (const cap of plan.captures || []) {
        const vpW = cap.viewport?.width ?? 1440;
        const vpH = cap.viewport?.height ?? 900;
        await cdp.setViewport(vpW, vpH, dpr);

        for (const act of cap.actions || []) {
          await runAction(cdp, act);
        }

        // Auto-widen viewport for wide horizontal-scroll tables so ALL columns are visible without clipping
        if (cap.autoWidenSelector) {
          const ov = await cdp.eval(`(() => {
            const el = document.querySelector(${JSON.stringify(cap.autoWidenSelector)});
            if (!el) return null;
            return { clientW: el.clientWidth, scrollW: el.scrollWidth };
          })()`);
          if (ov && ov.scrollW > ov.clientW + 4) {
            const extra = ov.scrollW - ov.clientW + (cap.autoWidenPad ?? 48);
            await cdp.setViewport(vpW + extra, vpH, dpr);
            await sleep(300);
          }
        }

        const pngPath = path.join(outDir, cap.filename || `${cap.id}.png`);
        await cdp.screenshot(pngPath);
        const rects = await measureRects(cdp, cap.rects || {}, dpr);

        for (const act of cap.cleanup || []) {
          await runAction(cdp, act);
        }

        results[cap.id] = { image: pngPath, rects };
      }

      const metaPath = path.join(outDir, 'captured_dom_rects.json');
      fs.writeFileSync(metaPath, JSON.stringify(results, null, 2), 'utf-8');
      console.log(JSON.stringify({ ok: true, count: Object.keys(results).length, metaPath }, null, 2));
    } finally {
      cdp.close();
      proc.kill('SIGTERM');
      await new Promise((resolve) => {
        const t = setTimeout(resolve, 1500);
        proc.once('exit', () => {
          clearTimeout(t);
          resolve();
        });
      });
      try {
        fs.rmSync(profileDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
      } catch {}
    }
  } finally {
    stopProcessTree(devServerProc);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
