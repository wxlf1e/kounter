<script lang="ts">
  import { AlertTriangle, FolderOpen, Plus, RefreshCw } from '@lucide/svelte';
  import { onMount, type Component } from 'svelte';
  import { api, getAppInfo, isTauri, subscribeStudioEvents } from './lib/api';
  import AntigravityDrawer from './lib/components/AntigravityDrawer.svelte';
  import Header from './lib/components/Header.svelte';
  import KounterIcon from './lib/components/KounterIcon.svelte';
  import KounterLogo from './lib/components/KounterLogo.svelte';
  import OnboardingReadinessCard from './lib/components/OnboardingReadinessCard.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import StatusBar from './lib/components/StatusBar.svelte';
  import Workspace from './lib/components/Workspace.svelte';
  import Button from './lib/components/ui/Button.svelte';
  import ConfirmDialog from './lib/components/ui/ConfirmDialog.svelte';
  import Lightbox from './lib/components/ui/Lightbox.svelte';
  import ToastStack from './lib/components/ui/ToastStack.svelte';
  import { dragdrop } from './lib/stores/dragdrop.svelte';
  import { agent } from './lib/stores/agent.svelte';
  import { gitStore } from './lib/stores/git.svelte';
  import { notifications } from './lib/stores/notifications.svelte';
  import { tasks } from './lib/stores/tasks.svelte';
  import { terminalStore } from './lib/stores/terminal.svelte';
  import { toasts } from './lib/stores/toasts.svelte';
  import { ui } from './lib/stores/ui.svelte';
  import type { EnvCheckResponse, TabId } from './lib/types';

  const TAB_KEYS: TabId[] = ['bugfix', 'bizflow', 'vdi', 'inputs', 'live', 'tlgp'];

  let TerminalPaneComp = $state<Component<{ repoPath?: string }> | null>(null);
  let loadingTerminalPane = false;
  let SettingsDialogComp = $state<Component | null>(null);
  let loadingSettingsDialog = false;
  let CommandPaletteComp = $state<Component | null>(null);
  let loadingCommandPalette = false;

  // Lazy-load xterm.js + FitAddon + CSS only on the first time the user opens Terminal (Ctrl+`).
  $effect(() => {
    if (!ui.terminalOpen || TerminalPaneComp || loadingTerminalPane) return;
    loadingTerminalPane = true;
    void import('./lib/components/workbench/TerminalPane.svelte')
      .then((mod) => {
        TerminalPaneComp = mod.default;
      })
      .finally(() => {
        loadingTerminalPane = false;
      });
  });

  $effect(() => {
    if (!ui.settingsOpen || SettingsDialogComp || loadingSettingsDialog) return;
    loadingSettingsDialog = true;
    void import('./lib/components/SettingsDialog.svelte')
      .then((mod) => {
        SettingsDialogComp = mod.default;
      })
      .catch((err) => {
        ui.settingsOpen = false;
        toasts.error(err instanceof Error ? err.message : 'Không thể nạp hộp thoại Cài đặt.');
      })
      .finally(() => {
        loadingSettingsDialog = false;
      });
  });

  $effect(() => {
    if (!ui.paletteOpen || CommandPaletteComp || loadingCommandPalette) return;
    loadingCommandPalette = true;
    void import('./lib/components/CommandPalette.svelte')
      .then((mod) => {
        CommandPaletteComp = mod.default;
      })
      .catch((err) => {
        ui.paletteOpen = false;
        toasts.error(err instanceof Error ? err.message : 'Không thể nạp Bảng lệnh.');
      })
      .finally(() => {
        loadingCommandPalette = false;
      });
  });

  ui.applyTheme();

  // Keep global always-on Git Guard synchronized whenever active Feature or repo path changes
  $effect(() => {
    const repo = tasks.selected?.repoPath || ui.appInfo.defaultRepoPath || tasks.defaultRepoPath;
    const tid = tasks.selectedId ?? '';
    if (repo || tid) {
      void gitStore.refresh(repo, tid, true);
    }
  });

  async function refreshAppInfo(): Promise<void> {
    try {
      const info = await getAppInfo();
      ui.appInfo = info;
      if (isTauri) {
        const nextBridge = info.bridgeOnline ? 'online' : 'offline';
        const changedToOffline = ui.bridge !== 'offline' && nextBridge === 'offline';
        ui.bridge = nextBridge;
        if (changedToOffline && info.bridgeError) {
          notifications.push({
            title: 'Figma Bridge (:4789)',
            message: info.bridgeError,
            category: 'figma',
            tone: 'danger',
          });
        }
      } else if (!info.bridgeOnline) {
        ui.bridge = 'offline';
      }
    } catch {
      ui.bridge = 'offline';
    }
  }

  async function loadActiveAgent(): Promise<void> {
    try {
      const res = await api<{ activeAgent?: { provider: string } | null }>('/api/settings');
      ui.activeAgentProvider = res.activeAgent?.provider ?? '';
    } catch {
      // keep the neutral "AI" label if settings are not reachable yet
    }
  }

  async function runInitialEnvCheck(): Promise<void> {
    try {
      ui.envCheck = await api<EnvCheckResponse>('/api/env-check');
    } catch {
      // ignore if backend not ready yet
    }
  }

  onMount(() => {
    const unsubscribe = subscribeStudioEvents(
      (ev) => {
        if (ev.event === 'bridge-status') {
          const prev = ui.bridge;
          ui.bridge = ev.data.online ? 'online' : 'offline';
          ui.appInfo = { ...ui.appInfo, bridgeOnline: ev.data.online, bridgeError: ev.data.error || '' };
          if (prev !== 'connecting' && prev !== ui.bridge) {
            notifications.push({
              title: 'Figma Bridge',
              message: ev.data.online
                ? `Đã kết nối lại Figma Bridge tại cổng :${ev.data.port}`
                : `Figma Bridge cổng :${ev.data.port} tạm mất kết nối`,
              category: 'figma',
              tone: ev.data.online ? 'success' : 'danger',
            });
          }
          return;
        }
        if (ev.event === 'settings-updated') {
          ui.appInfo = { ...ui.appInfo, defaultRepoPath: ev.data.defaultRepoPath };
          return;
        }
        if (ev.event === 'git-updated') {
          ui.lastGitRepo = ev.data.repoPath ?? '';
          ui.lastGitAt = ev.data.ts ?? '';
          ui.gitTick += 1;
          void gitStore.refresh(ev.data.repoPath || undefined, undefined, true);
          return;
        }
        if (ev.event === 'branch-switched') {
          gitStore.handleBranchSwitched(ev.data);
          return;
        }
        if (ev.event === 'terminal-data') {
          terminalStore.handleData(ev.data.termId, ev.data.dataB64);
          return;
        }
        if (ev.event === 'terminal-exit') {
          terminalStore.handleExit(ev.data.termId);
          return;
        }
        tasks.handleEvent(ev);
      },
      (state) => {
        ui.bridge = state;
      },
    );
    let disposeDrop: (() => void) | null = null;
    void dragdrop.init().then((fn) => (disposeDrop = fn));
    void refreshAppInfo();
    void runInitialEnvCheck();
    void loadActiveAgent();
    void agent.loadCapabilities();
    void tasks.load();
    const timer = setInterval(refreshAppInfo, 60000);
    return () => {
      unsubscribe();
      disposeDrop?.();
      clearInterval(timer);
    };
  });

  function anyDialogOpen(): boolean {
    return (
      ui.paletteOpen ||
      ui.settingsOpen ||
      (ui.agentDrawerOpen && !ui.agentDocked) ||
      ui.lightboxSrc !== null ||
      ui.confirmRequest !== null
    );
  }

  function isEditableTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return (
      tag === 'INPUT' ||
      tag === 'TEXTAREA' ||
      tag === 'SELECT' ||
      target.isContentEditable ||
      Boolean(target.closest('.cm-editor, .xterm'))
    );
  }

  function onKeydown(e: KeyboardEvent): void {
    // Ctrl+` (or Cmd+`) toggles integrated bottom Terminal globally
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === '`' || e.code === 'Backquote')) {
      e.preventDefault();
      ui.toggleTerminal();
      return;
    }
    // Never hijack Ctrl+<key> readline sequences while typing inside the embedded PTY terminal
    if (e.ctrlKey && !e.metaKey && e.target instanceof HTMLElement && e.target.closest('.xterm')) {
      return;
    }
    if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !anyDialogOpen() && !isEditableTarget(e.target)) {
      e.preventDefault();
      ui.paletteOpen = true;
      return;
    }
    const mod = e.metaKey || e.ctrlKey;
    if (!mod || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === 'k') {
      e.preventDefault();
      ui.paletteOpen = !ui.paletteOpen;
      return;
    }
    if (key === ',') {
      e.preventDefault();
      ui.settingsOpen = !ui.settingsOpen;
      return;
    }
    if (key === 'j') {
      e.preventDefault();
      ui.agentDrawerOpen = !ui.agentDrawerOpen;
      return;
    }
    if (anyDialogOpen()) return;
    if (key === 'b') {
      e.preventDefault();
      ui.toggleSidebar();
      return;
    }
    if (key === 'n') {
      e.preventDefault();
      void tasks.create();
      return;
    }
    const n = Number(e.key);
    if (Number.isInteger(n) && n >= 1 && n <= TAB_KEYS.length && tasks.selected) {
      e.preventDefault();
      ui.setTab(TAB_KEYS[n - 1]);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<!-- LearnHarness-inspired Flush Full-Bleed Editorial Shell -->
<div class="flex h-full w-full overflow-hidden bg-bg text-fg">
  <Sidebar />

  <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-bg">
    <Header task={tasks.selected} />

    <div class="flex min-h-0 flex-1 overflow-hidden">
      <!-- Center Workbench Column: Active View + Collapsible Bottom PTY Terminal -->
      <div class="flex min-w-0 flex-1 flex-col overflow-hidden">
        {#if tasks.selected}
          <Workspace task={tasks.selected} />
        {:else if tasks.loadError}
          <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-6">
            <div role="alert" class="flex w-full max-w-md flex-col items-center gap-4 rounded-card border border-line bg-surface px-7 py-8 text-center">
              <span class="flex size-10 items-center justify-center rounded-md border border-danger/40 bg-danger-soft text-danger">
                <AlertTriangle size={18} aria-hidden="true" />
              </span>
              <div>
                <h1 class="font-title text-[19px] text-fg-strong">Không thể tải danh sách Feature</h1>
                <p class="font-prose mt-1.5 text-[13.5px] text-muted">{tasks.loadError}</p>
              </div>
              <div class="flex flex-wrap items-center justify-center gap-2">
                <Button variant="primary" icon={RefreshCw} loading={tasks.loading} onclick={() => void tasks.load()}>
                  Thử lại
                </Button>
                <Button variant="secondary" icon={FolderOpen} onclick={() => (ui.settingsOpen = true)}>
                  Kiểm tra Cài đặt
                </Button>
              </div>
            </div>
          </div>
        {:else}
          <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-6">
            <div class="flex w-full max-w-2xl flex-col items-center gap-7 text-center">
              <div class="flex flex-col items-center gap-3">
                <KounterLogo size={38} class="text-fg-strong" />
                <h1 class="font-title text-[26px] leading-tight text-fg-strong">
                  {tasks.loading ? 'Đang khởi tạo Kounter…' : 'Kounter Workspace'}
                </h1>
                <p class="font-prose max-w-lg text-[15px] text-muted">
                  Không gian làm việc phẳng, tối giản cho Fix Bug, Hiểu nghiệp vụ và Đóng gói VDI — kèm bộ công cụ Figma &amp; TLGP khi làm feature mới.
                </p>
              </div>

              <OnboardingReadinessCard />

              <!-- Direct entry points: users pick the job they came for; the Feature workspace is created behind the scenes. -->
              <div class="grid w-full grid-cols-1 gap-3 text-left sm:grid-cols-3">
                {#each [
                  { tab: 'bugfix' as const, title: 'Fix Bug', desc: 'Dán bug từ tester, biết ngay lỗi do FE hay BE, AI sửa đúng chỗ và soạn sẵn câu trả lời.' },
                  { tab: 'bizflow' as const, title: 'Hiểu nghiệp vụ', desc: 'Gộp tài liệu nghiệp vụ, API và Figma thành sổ tay: màn nào gọi API nào, tra cứu trong 5 giây lúc họp.' },
                  { tab: 'vdi' as const, title: 'Đóng gói VDI', desc: 'Chép code mới sang máy VDI không mạng mà không ghi đè code đồng nghiệp, chạy thử trước khi gửi.' },
                ] as card (card.tab)}
                  <button
                    type="button"
                    disabled={tasks.loading}
                    onclick={() => void tasks.create(undefined, card.tab)}
                    class="group flex flex-col gap-2 rounded-card border border-line bg-surface p-4 text-left transition-colors hover:border-line-strong hover:bg-surface-2 disabled:opacity-50"
                  >
                    <div class="flex items-center gap-2 text-fg-strong">
                      <KounterIcon name={card.tab} size={15} />
                      <span class="text-[12px] font-semibold">{card.title}</span>
                    </div>
                    <p class="font-prose text-[13.5px] leading-relaxed text-muted">{card.desc}</p>
                    <span class="mt-auto text-[11.5px] font-medium text-fg-strong group-hover:underline">Bắt đầu →</span>
                  </button>
                {/each}
              </div>
              <p class="flex flex-wrap items-center justify-center gap-x-3 gap-y-1 text-[12px] text-muted">
                <span>Khi làm màn hình mới:</span>
                <button type="button" class="text-fg hover:underline" onclick={() => void tasks.create(undefined, 'inputs')}>Figma → Code</button>
                <button type="button" class="text-fg hover:underline" onclick={() => void tasks.create(undefined, 'live')}>Soi CSS so với Figma</button>
                <button type="button" class="text-fg hover:underline" onclick={() => void tasks.create(undefined, 'tlgp')}>Viết tài liệu giải pháp (TLGP)</button>
              </p>
            </div>
          </div>
        {/if}

        {#if ui.terminalOpen && TerminalPaneComp}
          <TerminalPaneComp repoPath={tasks.selected?.repoPath || ui.appInfo.defaultRepoPath || ''} />
        {/if}
      </div>

      <!-- Resizable Right Docked Split Chat (auto-pops to overlay/fullscreen when undocked) -->
      <AntigravityDrawer task={tasks.selected} docked />
    </div>

    <StatusBar />
  </div>
</div>

{#if CommandPaletteComp}
  <CommandPaletteComp />
{/if}
{#if SettingsDialogComp}
  <SettingsDialogComp />
{/if}
<ConfirmDialog />
<Lightbox />
<ToastStack />
