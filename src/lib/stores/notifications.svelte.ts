import type { TabId } from '../types';
import type { Tone } from '../utils';

export type NotificationCategory = 'figma' | 'vdi' | 'tlgp' | 'antigravity' | 'system';

export interface AppNotification {
  id: number;
  title: string;
  message: string;
  category: NotificationCategory;
  tone: Tone;
  createdAt: number;
  read: boolean;
  tab?: TabId;
}

let nextNotifId = 1;

function inferCategory(message: string): NotificationCategory {
  const low = message.toLowerCase();
  if (low.includes('vdi') || low.includes('.ps1')) return 'vdi';
  if (low.includes('tlgp') || low.includes('google docs') || low.includes('gdocs') || low.includes('docx') || low.includes('annotator')) {
    return 'tlgp';
  }
  if (low.includes('figma') || low.includes('màn hình') || low.includes('svg')) return 'figma';
  if (low.includes('antigravity') || low.includes('agent') || low.includes('prompt')) return 'antigravity';
  return 'system';
}

function inferTitle(category: NotificationCategory, tone: Tone): string {
  if (tone === 'danger') {
    switch (category) {
      case 'vdi':
        return 'Lỗi đóng gói VDI';
      case 'tlgp':
        return 'Lỗi tài liệu TLGP';
      case 'figma':
        return 'Lỗi đồng bộ Figma';
      case 'antigravity':
        return 'Antigravity báo lỗi';
      default:
        return 'Cảnh báo hệ thống';
    }
  }
  switch (category) {
    case 'figma':
      return 'Figma → Code';
    case 'vdi':
      return 'Đóng gói VDI';
    case 'tlgp':
      return 'Tài liệu TLGP';
    case 'antigravity':
      return 'Antigravity';
    default:
      return 'Kounter';
  }
}

class NotificationStore {
  items = $state<AppNotification[]>([]);

  unreadCount = $derived(this.items.filter((n) => !n.read).length);

  push(opts: {
    message: string;
    title?: string;
    tone?: Tone;
    category?: NotificationCategory;
    tab?: TabId;
  }): void {
    const tone = opts.tone ?? 'neutral';
    const category = opts.category ?? inferCategory(opts.message);
    const title = opts.title ?? inferTitle(category, tone);
    const entry: AppNotification = {
      id: nextNotifId++,
      title,
      message: opts.message,
      category,
      tone,
      createdAt: Date.now(),
      read: false,
      tab: opts.tab ?? (category === 'vdi' ? 'vdi' : category === 'tlgp' ? 'tlgp' : category === 'figma' ? 'inputs' : undefined),
    };
    this.items = [entry, ...this.items].slice(0, 40);
  }

  markRead(id: number): void {
    this.items = this.items.map((n) => (n.id === id ? { ...n, read: true } : n));
  }

  markAllRead(): void {
    if (this.unreadCount === 0) return;
    this.items = this.items.map((n) => (n.read ? n : { ...n, read: true }));
  }

  remove(id: number): void {
    this.items = this.items.filter((n) => n.id !== id);
  }

  clear(): void {
    this.items = [];
  }
}

export const notifications = new NotificationStore();
