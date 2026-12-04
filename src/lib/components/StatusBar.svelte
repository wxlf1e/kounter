<script lang="ts">
  import {
    Activity,
    AlertTriangle,
    CheckCircle2,
    FolderGit2,
    Layers,
    LoaderCircle,
    Plug,
  } from '@lucide/svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import { cx, statusLabel } from '../utils';

  const selected = $derived(tasks.selected);
  const running = $derived(selected?.status === 'running');
  const bridgeOnline = $derived(ui.bridge === 'online');
  const bridgePort = $derived(ui.appInfo.bridgePort ?? 4789);
  const activeRepo = $derived((selected?.repoPath || ui.appInfo.defaultRepoPath || '').trim());
  const repoShort = $derived(activeRepo ? activeRepo.split('/').filter(Boolean).pop() || activeRepo : 'Chưa chọn Repo');

  const envMissing = $derived(ui.envCheck?.missingCount ?? 0);
  const envLabel = $derived.by(() => {
    if (!ui.envCheck) return 'Môi trường';
    if (envMissing > 0) return `Thiếu ${envMissing} mục`;
    return `Env ${ui.envCheck.readyCount}/${ui.envCheck.totalCount}`;
  });
</script>

<footer
  class={cx(
    'glass-chrome flex h-8 shrink-0 items-center justify-between gap-2 overflow-hidden rounded-[16px] px-3 text-[11px] whitespace-nowrap select-none transition-colors lg:px-3.5',
    running
      ? 'border-accent/60 bg-accent/85 text-white'
      : 'text-muted',
  )}
>
  <div class="flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden lg:gap-2">
    <button
      type="button"
      onclick={() => (ui.settingsOpen = true)}
      title={bridgeOnline
        ? `Figma Plugin Bridge đang lắng nghe tại http://127.0.0.1:${bridgePort}`
        : ui.appInfo.bridgeError || `Bridge :${bridgePort} offline`}
      class={cx(
        'inline-flex h-5 shrink-0 items-center gap-1.5 rounded-full px-2 whitespace-nowrap transition-colors',
        running ? 'hover:bg-white/15' : 'hover:bg-surface-2 hover:text-fg-strong',
      )}
    >
      <span
        class={cx(
          'size-1.5 shrink-0 rounded-full',
          running ? 'bg-white' : bridgeOnline ? 'bg-success shadow-[0_0_8px_var(--success)]' : 'bg-danger',
        )}
      ></span>
      <Plug size={11} aria-hidden="true" class="shrink-0 opacity-80" />
      <span class="font-mono text-[10.5px]">
        {bridgeOnline ? `Figma :${bridgePort}` : `Offline :${bridgePort}`}
      </span>
    </button>

    <button
      type="button"
      onclick={() => (ui.settingsOpen = true)}
      title={activeRepo || 'Bấm để chọn thư mục Repo mặc định'}
      class={cx(
        'inline-flex h-5 min-w-0 max-w-[220px] shrink items-center gap-1.5 overflow-hidden rounded-full px-2 whitespace-nowrap transition-colors',
        running
          ? 'hover:bg-white/15'
          : activeRepo
            ? 'hover:bg-surface-2 hover:text-fg-strong'
            : 'text-warning hover:bg-warning-soft',
      )}
    >
      <FolderGit2 size={11} aria-hidden="true" class="shrink-0 text-orchid" />
      <span class="truncate font-mono text-[10.5px]">{repoShort}</span>
    </button>

    {#if selected}
      <span class="hidden shrink-0 items-center gap-1 rounded-full bg-surface-2/60 px-2 py-0.5 text-[10.5px] whitespace-nowrap xl:inline-flex">
        <Layers size={10} aria-hidden="true" class="shrink-0 text-orchid" />
        {selected.screens?.length ?? 0} màn hình
      </span>
    {/if}
  </div>

  <div class="flex shrink-0 items-center gap-1 lg:gap-1.5">
    {#if selected}
      <button
        type="button"
        onclick={() => ui.openAgentDrawer()}
        class={cx(
          'inline-flex h-5 shrink-0 items-center gap-1.5 rounded-full px-2 text-[10.5px] whitespace-nowrap transition-colors',
          running ? 'hover:bg-white/15' : 'hover:bg-surface-2 hover:text-fg-strong',
        )}
      >
        {#if running}
          <LoaderCircle size={11} aria-hidden="true" class="shrink-0 animate-spin" />
        {:else}
          <Activity size={11} aria-hidden="true" class="shrink-0 text-orchid" />
        {/if}
        <span>{statusLabel(selected.status)}</span>
      </button>
    {/if}

    <button
      type="button"
      onclick={() => (ui.settingsOpen = true)}
      title="Kiểm tra công cụ & môi trường"
      class={cx(
        'hidden h-5 shrink-0 items-center gap-1 rounded-full px-2 text-[10.5px] whitespace-nowrap transition-colors lg:inline-flex',
        running
          ? 'hover:bg-white/15'
          : envMissing > 0
            ? 'text-warning hover:bg-warning-soft'
            : 'hover:bg-surface-2 hover:text-fg-strong',
      )}
    >
      {#if envMissing > 0}
        <AlertTriangle size={11} aria-hidden="true" class="shrink-0" />
      {:else}
        <CheckCircle2 size={11} aria-hidden="true" class={cx('shrink-0', running ? 'text-white' : 'text-success')} />
      {/if}
      <span>{envLabel}</span>
    </button>

    <button
      type="button"
      onclick={(e) => {
        e.stopPropagation();
        ui.toggleThemePopover();
      }}
      title="Đổi Custom Theme & Độ xuyên thấu nền"
      class={cx(
        'hidden h-5 shrink-0 items-center gap-1.5 rounded-full px-2 font-mono text-[10px] whitespace-nowrap transition-colors xl:inline-flex',
        running ? 'hover:bg-white/15' : 'hover:bg-surface-2 hover:text-fg-strong',
      )}
    >
      <span class="size-2 shrink-0 rounded-full bg-accent shadow-[0_0_8px_var(--glass-glow)]" aria-hidden="true"></span>
      <span>{ui.bgOpacity}%</span>
    </button>

    <span class="hidden shrink-0 px-1 font-mono text-[10px] whitespace-nowrap opacity-75 md:inline">
      Rust · {ui.appInfo.version && /^\d/.test(ui.appInfo.version) ? `v${ui.appInfo.version}` : (ui.appInfo.version || 'v2.0.0')}
    </span>
  </div>
</footer>
