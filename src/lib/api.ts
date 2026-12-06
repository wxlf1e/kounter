import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { AppInfo, StudioEvent } from './types';

/** Bridge used when running in a plain browser (vite dev without Tauri). */
export const BRIDGE_ORIGIN = 'http://localhost:4789';

export const isTauri: boolean =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in (window as unknown as Record<string, unknown>);

const isWindowsWebView: boolean =
  typeof navigator !== 'undefined' && /windows/i.test(navigator.userAgent);

interface ApiResult {
  status: number;
  data: unknown;
}

interface ApiOptions {
  method?: string;
  body?: unknown;
  signal?: AbortSignal;
}

const inflightGets = new Map<string, Promise<unknown>>();

function errorFrom(status: number, data: unknown): Error | null {
  const obj = (data && typeof data === 'object' ? data : {}) as { ok?: boolean; error?: string };
  if (status >= 400 || obj.ok === false) {
    return new Error(obj.error || `HTTP ${status}`);
  }
  return null;
}

/**
 * Calls the single backend router. In Tauri: `invoke('api_request')`; in a browser: fetch the
 * :4789 bridge. Supports AbortSignal and deduplicates identical concurrent GET requests.
 */
export async function api<T = any>(url: string, opts: ApiOptions = {}): Promise<T> {
  const method = (opts.method || 'GET').toUpperCase();
  const body = opts.body ?? {};
  const signal = opts.signal;

  if (signal?.aborted) {
    throw new DOMException('Request aborted', 'AbortError');
  }

  const canDedupe = method === 'GET' && !signal;
  if (canDedupe) {
    const existing = inflightGets.get(url);
    if (existing) return existing as Promise<T>;
  }

  const run = async (): Promise<T> => {
    let result: ApiResult;
    if (isTauri) {
      result = await invoke<ApiResult>('api_request', { method, url, body });
      if (signal?.aborted) {
        throw new DOMException('Request aborted', 'AbortError');
      }
    } else {
      const res = await fetch(`${BRIDGE_ORIGIN}${url}`, {
        method,
        headers: { 'Content-Type': 'application/json' },
        body: method === 'GET' || method === 'HEAD' ? undefined : JSON.stringify(body),
        signal,
      });
      let data: unknown = {};
      try {
        data = await res.json();
      } catch {
        data = { ok: res.ok };
      }
      result = { status: res.status, data };
    }
    const err = errorFrom(result.status, result.data);
    if (err) throw err;
    return result.data as T;
  };

  if (!canDedupe) return run();
  const p = run().finally(() => {
    inflightGets.delete(url);
  });
  inflightGets.set(url, p);
  return p;
}

function encodeRel(rel: string): string {
  return rel
    .split('/')
    .filter((seg) => seg.length > 0)
    .map((seg) => encodeURIComponent(seg))
    .join('/');
}

/**
 * URL for a file inside a task folder. `bust` is appended as `?t=` for cache busting.
 * Tauri: `studio-file://localhost/<taskId>/<rel>`; browser: bridge `/api/tasks/:id/files/*`.
 */
export function taskFileUrl(taskId: string, rel: string, bust?: string): string {
  const id = encodeURIComponent(taskId);
  const relPath = encodeRel(rel);
  const query = bust ? `?t=${encodeURIComponent(bust)}` : '';
  if (isTauri) {
    // Tauri v2 WebView2 on Windows serves custom URI schemes via `http://<scheme>.localhost/...`
    const origin = isWindowsWebView ? 'http://studio-file.localhost' : 'studio-file://localhost';
    return `${origin}/${id}/${relPath}${query}`;
  }
  return `${BRIDGE_ORIGIN}/api/tasks/${id}/files/${relPath}${query}`;
}

/** Reads a task text file (raw.html, raw.css, design-ir.json ...). */
export async function fetchTaskText(taskId: string, rel: string): Promise<string> {
  const res = await fetch(taskFileUrl(taskId, rel, String(Date.now())));
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.text();
}

export type BridgeState = 'connecting' | 'online' | 'offline';

/**
 * Subscribes to studio events. Returns an unsubscribe function.
 * Tauri: `studio-event` webview event. Browser: SSE on the bridge.
 */
export function subscribeStudioEvents(
  handler: (ev: StudioEvent) => void,
  onState: (state: BridgeState) => void,
): () => void {
  if (isTauri) {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<StudioEvent>('studio-event', (e) => handler(e.payload))
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => onState('offline'));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }

  const es = new EventSource(`${BRIDGE_ORIGIN}/api/events`);
  es.addEventListener('connected', () => onState('online'));
  es.onopen = () => onState('online');
  es.onerror = () => onState('offline');
  const names: StudioEvent['event'][] = [
    'figma-received',
    'task-updated',
    'task-deleted',
    'agy-event',
    'agy-done',
    'agy-permission',
    'agy-permission-resolved',
    'studio-focus',
    'gdocs-auth',
    'bridge-status',
    'settings-updated',
    'git-updated',
    'branch-switched',
    'terminal-data',
    'terminal-exit',
  ];
  for (const name of names) {
    es.addEventListener(name, (e) => {
      try {
        handler({ event: name, data: JSON.parse((e as MessageEvent).data) } as StudioEvent);
      } catch {
        // ignore malformed SSE frames
      }
    });
  }
  return () => es.close();
}

/** `app_info` command (Tauri) or a lightweight `/api/health` probe of the bridge (browser). */
export async function getAppInfo(): Promise<AppInfo> {
  if (isTauri) return invoke<AppInfo>('app_info');
  try {
    const data = await api<{ defaultRepoPath?: string; version?: string }>('/api/health');
    return {
      bridgePort: 4789,
      bridgeOnline: true,
      defaultRepoPath: data.defaultRepoPath,
      version: data.version || 'browser',
    };
  } catch {
    return { bridgePort: 4789, bridgeOnline: false, version: 'browser' };
  }
}
