import type { Run, Screen, Task } from './types';

export function formatKb(bytes?: number): string {
  return `${Math.max(1, Math.round((bytes || 0) / 1024))} KB`;
}

export function formatDateTime(iso?: string): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return d.toLocaleString('vi-VN', { hour12: false });
}

export function relativeTime(iso?: string): string {
  if (!iso) return '';
  const t = new Date(iso).getTime();
  if (Number.isNaN(t)) return '';
  const diff = Math.round((Date.now() - t) / 1000);
  if (diff < 60) return 'vừa xong';
  if (diff < 3600) return `${Math.floor(diff / 60)} phút trước`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} giờ trước`;
  return `${Math.floor(diff / 86400)} ngày trước`;
}

export function cx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(' ');
}

export function screenSize(s?: Screen | null): string {
  return `${s?.meta?.width || '?'}×${s?.meta?.height || '?'}`;
}

export function lastRun(task?: Task | null): Run | undefined {
  const runs = task?.runs || [];
  return runs.length > 0 ? runs[runs.length - 1] : undefined;
}

export function runMetaText(run?: Run): string {
  if (!run) return '';
  const dur = run.durationSeconds ? `${run.durationSeconds.toFixed(1)}s` : '';
  const tok = run.usage?.total_tokens ? `${run.usage.total_tokens.toLocaleString('vi-VN')} tokens` : '';
  return [run.mode, run.status, dur, tok].filter(Boolean).join(' · ');
}

export type Tone = 'neutral' | 'accent' | 'orchid' | 'indigo' | 'fuchsia' | 'success' | 'warning' | 'danger' | 'info';

export function statusTone(status?: string): Tone {
  switch (status) {
    case 'running':
      return 'orchid';
    case 'done':
      return 'success';
    case 'error':
      return 'danger';
    default:
      return 'neutral';
  }
}

export function statusLabel(status?: string): string {
  switch (status) {
    case 'running':
      return 'Đang chạy';
    case 'done':
      return 'Hoàn tất';
    case 'error':
      return 'Lỗi';
    case 'idle':
    case undefined:
    case '':
      return 'Chờ';
    default:
      return status;
  }
}

/** Lightweight fuzzy matcher: returns a score (higher = better) or -1 when no match. */
export function fuzzyScore(query: string, text: string): number {
  const q = normalize(query);
  const t = normalize(text);
  if (!q) return 0;
  const idx = t.indexOf(q);
  if (idx >= 0) return 1000 - idx * 2 - (t.length - q.length) * 0.1;
  let score = 0;
  let ti = 0;
  let streak = 0;
  for (const ch of q) {
    const found = t.indexOf(ch, ti);
    if (found < 0) return -1;
    streak = found === ti ? streak + 1 : 0;
    score += 10 + streak * 5 - Math.min(found - ti, 10);
    ti = found + 1;
  }
  return score;
}

/** Lowercase + strip Vietnamese diacritics so "dong goi" matches "Đóng gói". */
export function normalize(s: string): string {
  return s
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd');
}

export function splitLines(value: string): string[] {
  return value
    .split(/\r?\n+/)
    .map((x) => x.trim())
    .filter(Boolean);
}

export function errMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}

export const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
export const modKey = isMac ? '⌘' : 'Ctrl';

/**
 * Guard for custom Enter/Escape shortcuts so Vietnamese/CJK IME composition
 * (Telex, VNI, macOS input methods) never triggers premature submission.
 */
export function isImeComposing(e: KeyboardEvent): boolean {
  return e.isComposing || e.keyCode === 229;
}
