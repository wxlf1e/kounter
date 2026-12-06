export interface TerminalTab {
  id: string;
  title: string;
  cwd: string;
  shell: string;
  alive: boolean;
}

type DataListener = (bytes: Uint8Array) => void;
type ExitListener = () => void;

const MAX_PENDING_BYTES = 64 * 1024;

export function decodeBase64Bytes(b64: string): Uint8Array {
  if (!b64) return new Uint8Array(0);
  try {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i += 1) {
      out[i] = bin.charCodeAt(i);
    }
    return out;
  } catch {
    return new Uint8Array(0);
  }
}

class TerminalStore {
  tabs = $state<TerminalTab[]>([]);
  activeId = $state<string | null>(null);

  private seq = 1;
  private dataListeners = new Map<string, Set<DataListener>>();
  private exitListeners = new Map<string, Set<ExitListener>>();
  private pendingChunks = new Map<string, Uint8Array[]>();

  ensureInitialTab(cwd: string): TerminalTab {
    if (this.tabs.length > 0) {
      const existing = this.tabs.find((t) => t.id === this.activeId) ?? this.tabs[0];
      this.activeId = existing.id;
      return existing;
    }
    return this.createTab(cwd);
  }

  createTab(cwd: string): TerminalTab {
    const num = this.seq;
    this.seq += 1;
    const id = `term-${num}`;
    const tab: TerminalTab = {
      id,
      title: `Shell ${num}`,
      cwd,
      shell: 'zsh',
      alive: true,
    };
    this.tabs = [...this.tabs, tab];
    this.activeId = id;
    return tab;
  }

  setActive(id: string): void {
    if (this.tabs.some((t) => t.id === id)) {
      this.activeId = id;
    }
  }

  updateMeta(id: string, patch: Partial<Pick<TerminalTab, 'cwd' | 'shell' | 'alive' | 'title'>>): void {
    this.tabs = this.tabs.map((t) => (t.id === id ? { ...t, ...patch } : t));
  }

  removeTab(id: string): void {
    const idx = this.tabs.findIndex((t) => t.id === id);
    if (idx < 0) return;
    const next = this.tabs.filter((t) => t.id !== id);
    this.tabs = next;
    this.dataListeners.delete(id);
    this.exitListeners.delete(id);
    this.pendingChunks.delete(id);
    if (this.activeId === id) {
      const fallback = next[Math.min(idx, next.length - 1)] ?? null;
      this.activeId = fallback ? fallback.id : null;
    }
  }

  subscribe(termId: string, onData: DataListener, onExit: ExitListener): () => void {
    let dSet = this.dataListeners.get(termId);
    if (!dSet) {
      dSet = new Set();
      this.dataListeners.set(termId, dSet);
    }
    dSet.add(onData);

    let eSet = this.exitListeners.get(termId);
    if (!eSet) {
      eSet = new Set();
      this.exitListeners.set(termId, eSet);
    }
    eSet.add(onExit);

    const buffered = this.pendingChunks.get(termId);
    if (buffered && buffered.length > 0) {
      this.pendingChunks.delete(termId);
      for (const chunk of buffered) {
        onData(chunk);
      }
    }

    return () => {
      this.dataListeners.get(termId)?.delete(onData);
      this.exitListeners.get(termId)?.delete(onExit);
    };
  }

  handleData(termId: string, dataB64: string): void {
    const bytes = decodeBase64Bytes(dataB64);
    if (bytes.length === 0) return;
    const listeners = this.dataListeners.get(termId);
    if (listeners && listeners.size > 0) {
      for (const fn of listeners) fn(bytes);
      return;
    }
    const queue = this.pendingChunks.get(termId) ?? [];
    queue.push(bytes);
    let total = queue.reduce((acc, c) => acc + c.length, 0);
    while (total > MAX_PENDING_BYTES && queue.length > 1) {
      const dropped = queue.shift();
      if (dropped) total -= dropped.length;
    }
    this.pendingChunks.set(termId, queue);
  }

  handleExit(termId: string): void {
    this.updateMeta(termId, { alive: false });
    const listeners = this.exitListeners.get(termId);
    if (listeners) {
      for (const fn of listeners) fn();
    }
  }
}

export const terminalStore = new TerminalStore();
