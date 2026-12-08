<script lang="ts">
  import {
    Activity,
    AlertTriangle,
    FolderGit2,
    Layers,
    LoaderCircle,
    Plug,
    Terminal,
  } from '@lucide/svelte';
  import { agent } from '../stores/agent.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { terminalStore } from '../stores/terminal.svelte';
  import { ui } from '../stores/ui.svelte';
  import { cx, statusLabel } from '../utils';

  const selected = $derived(tasks.selected);
  const running = $derived(selected?.status === 'running');
  const bridgeOnline = $derived(ui.bridge === 'online');
  const bridgePort = $derived(ui.appInfo.bridgePort ?? 4789);
  const activeRepo = $derived((selected?.repoPath || ui.appInfo.defaultRepoPath || '').trim());
  const repoShort = $derived(activeRepo ? activeRepo.split('/').filter(Boolean).pop() || activeRepo : 'Chưa chọn Repo');
  const pendingPerm = $derived(selected ? agent.pendingPermissions[selected.id] : undefined);
  const agentChipClass = $derived.by(() => {
    if (pendingPerm) return 'bg-warning-soft text-warning';
    if (running) return 'bg-surface-2 text-fg-strong';
    return 'hover:bg-surface-2 hover:text-fg-strong';
  });
  const idleStatusLabel = $derived(
    ui.aiMode === 'ide-mcp' ? 'IDE (MCP)' : statusLabel(selected?.status),
  );
</script>

<footer
  class="flex h-7 shrink-0 items-center justify-between gap-2 overflow-hidden border-t border-line bg-bg px-3 text-[11px] text-muted whitespace-nowrap select-none"
>
  <div class="flex min-w-0 flex-1 items-center gap-2 overflow-hidden">
    <button
      type="button"
      onclick={() => (ui.settingsOpen = true)}
      title={bridgeOnline
        ? `Figma Plugin Bridge đang lắng nghe tại http://127.0.0.1:${bridgePort}`
        : ui.appInfo.bridgeError || `Bridge :${bridgePort} offline`}
      class="inline-flex h-5 shrink-0 items-center gap-1.5 rounded-[4px] px-1.5 transition-colors hover:bg-surface-2 hover:text-fg-strong"
    >
      <span class={cx('size-1.5 shrink-0 rounded-full', bridgeOnline ? 'bg-success' : 'bg-danger')}></span>
      <Plug size={11} aria-hidden="true" class="shrink-0 opacity-75" />
      <span>{bridgeOnline ? `figma :${bridgePort}` : `offline :${bridgePort}`}</span>
    </button>

    <span class="text-line">·</span>

    <button
      type="button"
      onclick={() => (ui.settingsOpen = true)}
      title={activeRepo || 'Bấm để chọn thư mục Repo mặc định'}
      class={cx(
        'inline-flex h-5 min-w-0 max-w-[220px] shrink items-center gap-1.5 overflow-hidden rounded-[4px] px-1.5 transition-colors',
        activeRepo ? 'hover:bg-surface-2 hover:text-fg-strong' : 'text-warning hover:bg-warning-soft',
      )}
    >
      <FolderGit2 size={11} aria-hidden="true" class="shrink-0 opacity-75" />
      <span class="truncate">{repoShort}</span>
    </button>

    {#if selected}
      <span class="hidden text-line xl:inline">·</span>
      <span class="hidden shrink-0 items-center gap-1 text-[10.5px] xl:inline-flex">
        <Layers size={10} aria-hidden="true" class="shrink-0 opacity-75" />
        {selected.screens?.length ?? 0} màn hình
      </span>
    {/if}
  </div>

  <div class="flex shrink-0 items-center gap-1.5">
    <button
      type="button"
      onclick={() => ui.toggleTerminal()}
      title="Mở / ẩn Terminal nhúng (Ctrl+`)"
      aria-label="Mở hoặc ẩn Terminal nhúng"
      class={cx(
        'inline-flex h-5 shrink-0 items-center gap-1 rounded-[4px] px-1.5 font-mono text-[10.5px] transition-colors',
        ui.terminalOpen
          ? 'bg-surface-2 text-fg-strong'
          : 'hover:bg-surface-2 hover:text-fg-strong',
      )}
    >
      <Terminal size={11} aria-hidden="true" class="shrink-0 opacity-85" />
      <span>Terminal</span>
      {#if terminalStore.tabs.length > 0}
        <span class="text-[9.5px] opacity-75">({terminalStore.tabs.length})</span>
      {/if}
    </button>

    {#if selected}
      <button
        type="button"
        onclick={() => ui.openAgentDrawer()}
        class={cx(
          'inline-flex h-5 shrink-0 items-center gap-1.5 rounded-[4px] px-1.5 text-[10.5px] transition-colors',
          agentChipClass,
        )}
      >
        {#if pendingPerm}
          <AlertTriangle size={11} aria-hidden="true" class="shrink-0" />
          <span>Cần duyệt quyền</span>
        {:else if running}
          <LoaderCircle size={11} aria-hidden="true" class="shrink-0 animate-spin" />
          <span>{statusLabel(selected.status)}</span>
        {:else}
          <Activity size={11} aria-hidden="true" class="shrink-0 opacity-75" />
          <span>{idleStatusLabel}</span>
        {/if}
      </button>
    {/if}

    <span class="hidden shrink-0 px-1 text-[10px] opacity-65 md:inline">
      {ui.appInfo.version && /^\d/.test(ui.appInfo.version) ? `v${ui.appInfo.version}` : (ui.appInfo.version || 'v2.0.4')}
    </span>
  </div>
</footer>
