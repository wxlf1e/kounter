import { humanizeError } from '../errorTranslate';
import type { Tone } from '../utils';
import { notifications, type NotificationCategory } from './notifications.svelte';

export interface Toast {
  id: number;
  message: string;
  hint?: string;
  rawError?: string;
  area?: string;
  tone: Tone;
}

let nextId = 1;

class ToastStore {
  items = $state<Toast[]>([]);

  show(
    message: string,
    tone: Tone = 'neutral',
    timeoutMs = 3400,
    opts?: { category?: NotificationCategory; title?: string; silentLog?: boolean; hint?: string; rawError?: string },
  ): void {
    const id = nextId++;
    this.items = [
      ...this.items.slice(-4),
      { id, message, hint: opts?.hint, rawError: opts?.rawError, area: opts?.title, tone },
    ];
    if (!opts?.silentLog) {
      notifications.push({ message, tone, category: opts?.category, title: opts?.title });
    }
    setTimeout(() => this.dismiss(id), timeoutMs);
  }

  success(message: string, opts?: { category?: NotificationCategory; title?: string }): void {
    this.show(message, 'success', 3400, opts);
  }

  error(message: string, opts?: { category?: NotificationCategory; title?: string }): void {
    const friendly = humanizeError(message);
    const display =
      friendly.message && friendly.message !== friendly.title
        ? `${friendly.title}: ${friendly.message}`
        : friendly.title;
    this.show(display, 'danger', 8000, {
      ...opts,
      hint: friendly.hint,
      rawError: friendly.raw || message,
    });
  }

  dismiss(id: number): void {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new ToastStore();
