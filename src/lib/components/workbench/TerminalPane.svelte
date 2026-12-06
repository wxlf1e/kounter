<script lang="ts">
  import { Eraser, FolderGit2, Plus, RotateCw, Terminal as TerminalIcon, X } from '@lucide/svelte';
  import { FitAddon } from '@xterm/addon-fit';
  import { Terminal, type ITheme } from '@xterm/xterm';
  import '@xterm/xterm/css/xterm.css';
  import { onDestroy, tick } from 'svelte';
  import { api } from '../../api';
  import { decodeBase64Bytes, terminalStore } from '../../stores/terminal.svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { cx, errMessage } from '../../utils';

  let { repoPath = '' }: { repoPath?: string } = $props();

  interface OpenTerminalResponse {
    ok: boolean;
    termId: string;
    cwd: string;
    shell: string;
    reused: boolean;
    scrollbackB64: string;
  }

  let hostEl = $state<HTMLDivElement | null>(null);
  let resizing = $state(false);
  let connecting = $state(false);
  let errorMsg = $state('');

  let term: Terminal | null = null;
  let fitAddon: FitAddon | null = null;
  let resizeObserver: ResizeObserver | null = null;
  let unsubStream: (() => void) | null = null;
  let mountedTermId = '';
  let inputChain = Promise.resolve();
  let resizeTimer: ReturnType<typeof setTimeout> | null = null;

  const activeTab = $derived(
    terminalStore.tabs.find((t) => t.id === terminalStore.activeId) ?? null,
  );

  const cwdShort = $derived.by(() => {
    const raw = (activeTab?.cwd || repoPath || '').trim();
    if (!raw) return '~';
    return raw.split('/').filter(Boolean).pop() || raw;
  });

  function buildXtermTheme(): ITheme {
    if (ui.theme === 'light') {
      return {
        background: '#f5f5f3',
        foreground: '#1a1a1a',
        cursor: '#1a1a1a',
        cursorAccent: '#f5f5f3',
        selectionBackground: 'rgba(26, 26, 26, 0.18)',
        black: '#1a1a1a',
        red: '#b91c1c',
        green: '#15803d',
        yellow: '#a16207',
        blue: '#1d4ed8',
        magenta: '#7e22ce',
        cyan: '#0e7490',
        white: '#6b7280',
        brightBlack: '#52525b',
        brightRed: '#dc2626',
        brightGreen: '#16a34a',
        brightYellow: '#ca8a04',
        brightBlue: '#2563eb',
        brightMagenta: '#9333ea',
        brightCyan: '#0891b2',
        brightWhite: '#18181b',
      };
    }
    return {
      background: '#141414',
      foreground: '#e5e5e3',
      cursor: '#e5e5e3',
      cursorAccent: '#141414',
      selectionBackground: 'rgba(229, 229, 227, 0.2)',
      black: '#1f1f1f',
      red: '#f87171',
      green: '#4ade80',
      yellow: '#facc15',
      blue: '#60a5fa',
      magenta: '#c084fc',
      cyan: '#22d3ee',
      white: '#d4d4d8',
      brightBlack: '#71717a',
      brightRed: '#fca5a5',
      brightGreen: '#86efac',
      brightYellow: '#fde047',
      brightBlue: '#93c5fd',
      brightMagenta: '#d8b4fe',
      brightCyan: '#67e8f9',
      brightWhite: '#fafaf9',
    };
  }

  function disposeTerminalView(): void {
    if (resizeTimer) {
      clearTimeout(resizeTimer);
      resizeTimer = null;
    }
    resizeObserver?.disconnect();
    resizeObserver = null;
    unsubStream?.();
    unsubStream = null;
    term?.dispose();
    term = null;
    fitAddon = null;
    mountedTermId = '';
  }

  function queueInput(termId: string, data: string): void {
    if (!data) return;
    inputChain = inputChain
      .then(() =>
        api('/api/terminal/input', {
          method: 'POST',
          body: { termId, data },
        }),
      )
      .catch(() => {
        // Ignore transient write failures if shell exited
      });
  }

  function schedulePtyResize(termId: string): void {
    if (!term || !fitAddon) return;
    try {
      fitAddon.fit();
    } catch {
      return;
    }
    const cols = Math.max(20, term.cols);
    const rows = Math.max(6, term.rows);
    if (resizeTimer) clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      void api('/api/terminal/resize', {
        method: 'POST',
        body: { termId, cols, rows },
      }).catch(() => {
        // ignore resize errors on closed shell
      });
    }, 80);
  }

  async function mountSession(termId: string, cwd: string): Promise<void> {
    if (!hostEl) return;
    disposeTerminalView();
    mountedTermId = termId;
    connecting = true;
    errorMsg = '';

    const nextTerm = new Terminal({
      cursorBlink: true,
      fontFamily:
        "'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
      fontSize: 12.5,
      lineHeight: 1.38,
      scrollback: 5000,
      theme: buildXtermTheme(),
      allowProposedApi: false,
    });
    const nextFit = new FitAddon();
    nextTerm.loadAddon(nextFit);
    hostEl.innerHTML = '';
    nextTerm.open(hostEl);
    try {
      nextFit.fit();
    } catch {
      // will refit on ResizeObserver
    }

    term = nextTerm;
    fitAddon = nextFit;

    unsubStream = terminalStore.subscribe(
      termId,
      (bytes) => {
        nextTerm.write(bytes);
      },
      () => {
        nextTerm.write('\r\n\x1b[90m[Tiến trình shell đã kết thúc — bấm Khởi động lại để mở phiên mới]\x1b[0m\r\n');
      },
    );

    nextTerm.onData((data) => {
      queueInput(termId, data);
    });

    resizeObserver = new ResizeObserver(() => {
      schedulePtyResize(termId);
    });
    resizeObserver.observe(hostEl);

    try {
      const cols = Math.max(40, nextTerm.cols || 100);
      const rows = Math.max(8, nextTerm.rows || 18);
      const res = await api<OpenTerminalResponse>('/api/terminal/open', {
        method: 'POST',
        body: { termId, cwd, cols, rows },
      });
      if (mountedTermId !== termId) return;
      terminalStore.updateMeta(termId, {
        cwd: res.cwd || cwd,
        shell: res.shell || 'zsh',
        alive: true,
        title: `${res.shell || 'zsh'} ${termId.replace(/^term-/, '')}`,
      });
      if (res.scrollbackB64) {
        const hist = decodeBase64Bytes(res.scrollbackB64);
        if (hist.length > 0) nextTerm.write(hist);
      }
      nextTerm.focus();
      schedulePtyResize(termId);
    } catch (err) {
      errorMsg = errMessage(err);
      toasts.error(errorMsg, { title: 'Không thể khởi tạo Terminal' });
    } finally {
      if (mountedTermId === termId) connecting = false;
    }
  }

  async function addTab(): Promise<void> {
    const tab = terminalStore.createTab(repoPath);
    await tick();
    if (hostEl && ui.terminalOpen) {
      void mountSession(tab.id, tab.cwd);
    }
  }

  async function killTab(id: string, e?: MouseEvent): Promise<void> {
    e?.stopPropagation();
    try {
      await api('/api/terminal/kill', { method: 'POST', body: { termId: id } });
    } catch {
      // ignore if already dead
    }
    if (mountedTermId === id) {
      disposeTerminalView();
    }
    terminalStore.removeTab(id);
    if (terminalStore.tabs.length === 0) {
      ui.terminalOpen = false;
    }
  }

  async function restartActiveTab(): Promise<void> {
    const tab = activeTab;
    if (!tab) return;
    try {
      await api('/api/terminal/kill', { method: 'POST', body: { termId: tab.id } });
    } catch {
      // ignore
    }
    await mountSession(tab.id, tab.cwd || repoPath);
  }

  function clearActiveTerminal(): void {
    term?.clear();
    term?.focus();
  }

  function startHeightResize(e: PointerEvent): void {
    e.preventDefault();
    resizing = true;
    const startY = e.clientY;
    const startH = ui.terminalHeight;
    let rafId = 0;
    let latestH = startH;

    function onMove(ev: PointerEvent): void {
      latestH = startH + (startY - ev.clientY);
      if (rafId) return;
      rafId = requestAnimationFrame(() => {
        rafId = 0;
        ui.setTerminalHeight(latestH, false);
      });
    }
    function onUp(): void {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      ui.setTerminalHeight(latestH, true);
      resizing = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      if (mountedTermId) schedulePtyResize(mountedTermId);
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  }

  // Mount/switch terminal when pane opens or active tab changes
  $effect(() => {
    if (!ui.terminalOpen) {
      disposeTerminalView();
      return;
    }
    const ensured = terminalStore.ensureInitialTab(repoPath);
    const tid = ensured.id;
    const cwd = ensured.cwd || repoPath;
    if (hostEl && mountedTermId !== tid) {
      void mountSession(tid, cwd);
    }
  });

  // Dynamically sync xterm theme when Kounter light/dark theme switches
  $effect(() => {
    void ui.theme;
    void ui.themePreset;
    if (term) {
      term.options.theme = buildXtermTheme();
    }
  });

  onDestroy(() => {
    disposeTerminalView();
  });
</script>

{#if ui.terminalOpen}
  <section
    aria-label="Terminal nhúng Kounter"
    style={`height: ${ui.terminalHeight}px;`}
    class="relative flex shrink-0 flex-col border-t border-line bg-bg select-none"
  >
    <!-- Top Drag-Resize Handle -->
    <button
      type="button"
      aria-label="Kéo thay đổi chiều cao Terminal"
      onpointerdown={startHeightResize}
      class={cx(
        'absolute -top-1 right-0 left-0 z-20 h-2 cursor-row-resize bg-transparent transition-colors hover:bg-fg/25',
        resizing && 'bg-fg/35',
      )}
    ></button>

    <!-- Quiet LearnHarness Terminal Tab Strip -->
    <header class="flex h-8 shrink-0 items-center justify-between gap-2 border-b border-line/80 bg-surface px-2.5">
      <div class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
        <span class="mr-1 inline-flex shrink-0 items-center gap-1 font-mono text-[11px] font-medium text-muted">
          <TerminalIcon size={12} aria-hidden="true" />
          <span class="hidden sm:inline">Terminal</span>
        </span>

        {#each terminalStore.tabs as tab (tab.id)}
          {@const active = tab.id === terminalStore.activeId}
          <div
            class={cx(
              'group inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] border px-2 font-mono text-[11px] transition-colors',
              active
                ? 'border-line-strong bg-bg text-fg-strong'
                : 'border-transparent text-muted hover:bg-surface-2 hover:text-fg-strong',
            )}
          >
            <button
              type="button"
              onclick={() => terminalStore.setActive(tab.id)}
              class="inline-flex items-center gap-1.5 text-left"
              title={`${tab.title} — ${tab.cwd || '~'}`}
            >
              <span>{tab.title}</span>
              {#if !tab.alive}
                <span class="text-[9.5px] text-warning">(đã dừng)</span>
              {/if}
            </button>
            <button
              type="button"
              onclick={(e) => void killTab(tab.id, e)}
              aria-label={`Đóng ${tab.title}`}
              title={`Đóng và tắt tiến trình ${tab.title}`}
              class="flex size-3.5 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-danger-soft hover:text-danger"
            >
              <X size={10} />
            </button>
          </div>
        {/each}

        <button
          type="button"
          onclick={() => void addTab()}
          aria-label="Mở tab Terminal mới"
          title="Mở tab Terminal mới"
          class="flex size-6 shrink-0 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <Plus size={12} />
        </button>
      </div>

      <div class="flex shrink-0 items-center gap-1">
        <span
          class="hidden max-w-[160px] items-center gap-1 truncate rounded-[4px] bg-bg px-1.5 py-0.5 font-mono text-[10px] text-muted md:inline-flex"
          title={activeTab?.cwd || repoPath || '~'}
        >
          <FolderGit2 size={10} aria-hidden="true" class="shrink-0" />
          <span class="truncate">{cwdShort}</span>
        </span>

        {#if activeTab && !activeTab.alive}
          <button
            type="button"
            onclick={() => void restartActiveTab()}
            aria-label="Khởi động lại shell"
            title="Khởi động lại phiên shell"
            class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 font-mono text-[10.5px] text-fg transition-colors hover:bg-surface-2 hover:text-fg-strong"
          >
            <RotateCw size={10} />
            <span>Khởi động lại</span>
          </button>
        {/if}

        <button
          type="button"
          onclick={clearActiveTerminal}
          aria-label="Xóa màn hình terminal"
          title="Xóa màn hình (Clear)"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <Eraser size={12} />
        </button>

        <button
          type="button"
          onclick={() => ui.toggleTerminal()}
          aria-label="Ẩn Terminal"
          title="Ẩn Terminal (Ctrl+` — phiên vẫn chạy nền)"
          class="flex size-6 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        >
          <X size={13} />
        </button>
      </div>
    </header>

    <!-- Live xterm.js Canvas -->
    <div class="relative min-h-0 flex-1 overflow-hidden px-2.5 py-1.5 select-text">
      {#if errorMsg}
        <div class="flex h-full items-center justify-center p-4 text-center">
          <div class="max-w-md rounded-md border border-danger/40 bg-danger-soft px-4 py-3 text-[12px] text-danger">
            {errorMsg}
          </div>
        </div>
      {/if}
      <div
        bind:this={hostEl}
        class={cx('h-full w-full overflow-hidden', errorMsg && 'hidden')}
      ></div>
      {#if connecting}
        <div class="pointer-events-none absolute right-3 bottom-2 rounded-[4px] border border-line bg-surface px-2 py-0.5 font-mono text-[10px] text-muted">
          Đang khởi tạo PTY…
        </div>
      {/if}
    </div>
  </section>
{/if}
