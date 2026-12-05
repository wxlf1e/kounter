<script lang="ts">
  import { AlertTriangle, FileJson, FolderOpen, Plus, RefreshCw } from '@lucide/svelte';
  import { onMount } from 'svelte';
  import { api, getAppInfo, isTauri, subscribeStudioEvents } from './lib/api';
  import { importNewBundle } from './lib/commands';
  import AntigravityDrawer from './lib/components/AntigravityDrawer.svelte';
  import CommandPalette from './lib/components/CommandPalette.svelte';
  import Header from './lib/components/Header.svelte';
  import KounterIcon from './lib/components/KounterIcon.svelte';
  import KounterLogo from './lib/components/KounterLogo.svelte';
  import SettingsDialog from './lib/components/SettingsDialog.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import StatusBar from './lib/components/StatusBar.svelte';
  import Workspace from './lib/components/Workspace.svelte';
  import Button from './lib/components/ui/Button.svelte';
  import ConfirmDialog from './lib/components/ui/ConfirmDialog.svelte';
  import Lightbox from './lib/components/ui/Lightbox.svelte';
  import ToastStack from './lib/components/ui/ToastStack.svelte';
  import { dragdrop } from './lib/stores/dragdrop.svelte';
  import { notifications } from './lib/stores/notifications.svelte';
  import { tasks } from './lib/stores/tasks.svelte';
  import { ui } from './lib/stores/ui.svelte';
  import type { EnvCheckResponse, TabId } from './lib/types';

  const TAB_KEYS: TabId[] = ['inputs', 'live', 'vdi', 'tlgp', 'bizflow'];

  ui.applyTheme();

  async function refreshAppInfo(): Promise<void> {
    try {
      const info = await getAppInfo();
      ui.appInfo = info;
      if (isTauri) ui.bridge = info.bridgeOnline ? 'online' : 'offline';
      else if (!info.bridgeOnline) ui.bridge = 'offline';
    } catch {
      ui.bridge = 'offline';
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
    void tasks.load();
    const timer = setInterval(refreshAppInfo, 15000);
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
      ui.agentDrawerOpen ||
      ui.lightboxSrc !== null ||
      ui.confirmRequest !== null
    );
  }

  function isEditableTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
  }

  function onKeydown(e: KeyboardEvent): void {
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

<!-- Floating Dark Fintech Claymorphism Translucent Desktop Shell -->
<div class="glass-shell relative flex h-full overflow-hidden text-fg">
  <!-- GPU-friendly theme-reactive ambient corner refraction orbs (hidden in Lite mode) -->
  {#if !ui.glassLite}
    <div aria-hidden="true" class="pointer-events-none fixed inset-0 overflow-hidden">
      <div class="ambient-orb absolute -top-28 left-[8%] h-[420px] w-[540px] rounded-full blur-[120px]"></div>
      <div class="ambient-orb-slow absolute right-[4%] bottom-[-110px] h-[380px] w-[500px] rounded-full blur-[130px]"></div>
    </div>
  {/if}

  <div class="relative z-10 flex h-full min-w-0 flex-1 gap-2.5 overflow-hidden p-2.5">
    <Sidebar />

    <div class="flex min-w-0 flex-1 flex-col gap-2.5 overflow-hidden">
      <Header task={tasks.selected} />

      {#if tasks.selected}
        <Workspace task={tasks.selected} />
      {:else if tasks.loadError}
        <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-4">
          <div role="alert" class="clay-card flex w-full max-w-lg animate-pop-in flex-col items-center gap-4 px-7 py-8 text-center">
            <span class="flex size-12 items-center justify-center rounded-full border border-danger/40 bg-danger-soft text-danger">
              <AlertTriangle size={22} aria-hidden="true" />
            </span>
            <div>
              <h1 class="text-[18px] font-semibold tracking-tight text-fg-strong">
                Không thể tải danh sách Feature
              </h1>
              <p class="mt-1.5 text-[12.5px] leading-relaxed text-muted">
                {tasks.loadError}
              </p>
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
        <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-4">
          <div class="clay-card-hero flex w-full max-w-2xl animate-pop-in flex-col items-center gap-6 px-8 py-10 text-center">
            <KounterLogo size={68} glow />
            <div class="max-w-lg">
              <div class="mb-2.5 inline-flex items-center gap-1.5 rounded-full border border-accent/40 bg-accent-soft px-3.5 py-1 text-[11px] font-semibold text-lavender">
                <KounterIcon name="antigravity" size={13} active />
                Antigravity Companion · Claymorphism Fintech Studio
              </div>
              <h1 class="text-[24px] font-semibold tracking-tight text-fg-strong">
                {tasks.loading ? 'Đang khởi tạo Kounter…' : 'Làm mọi thứ tinh gọn & trực quan với Kounter'}
              </h1>
              <p class="mt-2 text-[13px] leading-relaxed text-muted">
                Antigravity là bộ não điều phối chính — Kounter tăng tốc 3 trụ cột cốt lõi bằng hiệu năng Rust native, nền xuyên thấu &amp; Custom Theme.
              </p>
            </div>

            <div class="grid w-full grid-cols-1 gap-3.5 text-left sm:grid-cols-3">
              <div class="clay-kpi flex flex-col gap-2 p-4">
                <span class="glass-orb-active flex size-9 items-center justify-center rounded-full">
                  <KounterIcon name="figma" size={17} active />
                </span>
                <p class="text-[12.5px] font-semibold text-fg-strong">1. Figma → Code 100%</p>
                <p class="text-[11px] leading-relaxed text-muted">
                  Nhận Frame, IR, Variant &amp; SVG từ plugin rồi đóng gói Context chuẩn cho Antigravity.
                </p>
              </div>
              <div class="clay-kpi flex flex-col gap-2 p-4">
                <span class="flex size-9 items-center justify-center rounded-full border border-accent/35 bg-accent-soft text-orchid">
                  <KounterIcon name="vdi" size={17} active />
                </span>
                <p class="text-[12.5px] font-semibold text-fg-strong">2. Đóng gói VDI</p>
                <p class="text-[11px] leading-relaxed text-muted">
                  Sinh <code class="font-mono text-lavender">vdi-apply.ps1</code> 4-Tier Non-Destructive, cắt tự động ≤ 145KB, bảo toàn code đồng nghiệp.
                </p>
              </div>
              <div class="clay-kpi flex flex-col gap-2 p-4">
                <span class="flex size-9 items-center justify-center rounded-full border border-info/35 bg-info-soft text-info">
                  <KounterIcon name="tlgp" size={17} active />
                </span>
                <p class="text-[12.5px] font-semibold text-fg-strong">3. Viết tài liệu TLGP</p>
                <p class="text-[11px] leading-relaxed text-muted">
                  Đánh số ảnh ≤ 20 đơn vị, xuất Word <code class="font-mono text-lavender">.docx</code> và đẩy thẳng Google Docs an toàn đa người dùng.
                </p>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-center gap-2.5 pt-1">
              <Button variant="primary" icon={Plus} onclick={() => tasks.create()}>Tạo Feature mới</Button>
              <Button variant="secondary" icon={FileJson} onclick={importNewBundle}>Import màn Figma (.json)</Button>
              {#if !ui.appInfo.defaultRepoPath}
                <Button variant="soft" icon={FolderOpen} onclick={() => (ui.settingsOpen = true)}>
                  Chọn Repo mặc định
                </Button>
              {/if}
            </div>
          </div>
        </div>
      {/if}

      <StatusBar />
    </div>
  </div>
</div>

<AntigravityDrawer task={tasks.selected} />
<CommandPalette />
<SettingsDialog />
<ConfirmDialog />
<Lightbox />
<ToastStack />
