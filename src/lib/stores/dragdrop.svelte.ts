import { isTauri } from '../api';
import type { DocCategory } from '../types';
import { tasks } from './tasks.svelte';

/**
 * In Tauri, native file drops are intercepted by the webview (HTML5 `drop` gets no files), so we
 * listen to `onDragDropEvent`, hit-test the cursor against `[data-drop-category]` zones and attach
 * the dropped absolute paths as `{localPath}` docs.
 */
class DragDropStore {
  hover = $state<DocCategory | null>(null);

  private zoneAt(x: number, y: number): DocCategory | null {
    const dpr = window.devicePixelRatio || 1;
    const el = document.elementFromPoint(x / dpr, y / dpr);
    const zone = el?.closest<HTMLElement>('[data-drop-category]');
    const cat = zone?.dataset.dropCategory;
    return cat === 'tlnv' || cat === 'api' ? cat : null;
  }

  async init(): Promise<() => void> {
    if (!isTauri) return () => {};
    const { getCurrentWebview } = await import('@tauri-apps/api/webview');
    const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      const p = event.payload;
      if (p.type === 'enter' || p.type === 'over') {
        this.hover = this.zoneAt(p.position.x, p.position.y);
      } else if (p.type === 'drop') {
        const cat = this.zoneAt(p.position.x, p.position.y);
        this.hover = null;
        if (cat && p.paths.length > 0) void tasks.addLocalDocPaths(cat, p.paths);
      } else {
        this.hover = null;
      }
    });
    return unlisten;
  }
}

export const dragdrop = new DragDropStore();
