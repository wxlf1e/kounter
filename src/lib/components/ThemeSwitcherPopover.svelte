<script lang="ts">
  import { Check, Palette, RotateCcw, X } from '@lucide/svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { CURATED_ACCENT_SWATCHES, THEME_PRESETS, ui } from '../stores/ui.svelte';
  import { cx } from '../utils';

  let rootEl = $state<HTMLDivElement | null>(null);
  let modeFilter = $state<'all' | 'dark' | 'light'>('all');
  let hexInput = $state(ui.customAccent.toUpperCase());

  $effect(() => {
    hexInput = ui.customAccent.toUpperCase();
  });

  const darkCount = THEME_PRESETS.filter((p) => p.mode === 'dark').length;
  const lightCount = THEME_PRESETS.filter((p) => p.mode === 'light').length;

  const filteredPresets = $derived(
    modeFilter === 'all' ? THEME_PRESETS : THEME_PRESETS.filter((p) => p.mode === modeFilter),
  );

  function onWindowClick(e: MouseEvent): void {
    if (!ui.themePopoverOpen || !rootEl) return;
    if (!rootEl.contains(e.target as Node)) {
      ui.themePopoverOpen = false;
    }
  }

  function onKeydown(e: KeyboardEvent): void {
    if (ui.themePopoverOpen && e.key === 'Escape') {
      ui.themePopoverOpen = false;
    }
  }

  function handleColorEvent(e: Event): void {
    const val = (e.currentTarget as HTMLInputElement).value;
    ui.setCustomAccent(val);
  }

  function handleHexInput(e: Event): void {
    const raw = (e.currentTarget as HTMLInputElement).value;
    hexInput = raw.toUpperCase();
    ui.setCustomAccent(raw);
  }

  const activePreset = $derived(ui.activePreset());
  const currentAccent = $derived(ui.effectiveAccent());

  function filterButtonClass(active: boolean): string {
    if (active) return 'border-fg/60 bg-surface-2 font-medium text-fg-strong';
    return 'border-line bg-bg text-muted hover:text-fg-strong';
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKeydown} />

<div class="relative" bind:this={rootEl}>
  <button
    type="button"
    onclick={() => ui.toggleThemePopover()}
    title={ui.customAccentEnabled
      ? `Theme: ${activePreset.name} · Custom Accent ${ui.customAccent.toUpperCase()}`
      : `Theme: ${activePreset.name}`}
    aria-label="Chọn bộ giao diện"
    aria-expanded={ui.themePopoverOpen}
    class={cx(
      'relative flex h-7 items-center gap-1.5 rounded-md border px-2 text-[11px] transition-colors',
      ui.themePopoverOpen
        ? 'border-line-strong bg-surface-2 text-fg-strong'
        : 'border-transparent text-muted hover:bg-surface-2 hover:text-fg-strong',
    )}
  >
    <Palette size={13} aria-hidden="true" />
    <span
      class="size-2.5 rounded-full border border-line"
      style={`background: ${currentAccent};`}
      aria-hidden="true"
    ></span>
  </button>

  {#if ui.themePopoverOpen}
    <div
      use:focusTrap={ui.themePopoverOpen}
      role="dialog"
      aria-label="Appearance Themes"
      tabindex="-1"
      class="glass-popover absolute top-full right-0 z-50 mt-2 flex w-[380px] max-w-[92vw] animate-pop-in flex-col gap-3 p-3.5"
    >
      <header class="flex items-center justify-between gap-2 border-b border-line pb-2.5">
        <div>
          <p class="font-title text-[14px] text-fg-strong">Themes</p>
          <p class="text-[10.5px] text-muted">{THEME_PRESETS.length} bộ màu tuyển chọn</p>
        </div>
        <button
          type="button"
          aria-label="Đóng bảng Theme"
          onclick={() => (ui.themePopoverOpen = false)}
          class="flex size-6 items-center justify-center rounded-[4px] text-muted hover:bg-surface-2 hover:text-fg-strong"
        >
          <X size={13} />
        </button>
      </header>

      <!-- Dark / Light Mode Filter -->
      <div class="flex items-center gap-1.5 text-[10.5px]">
        <button
          type="button"
          onclick={() => (modeFilter = 'all')}
          class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', filterButtonClass(modeFilter === 'all'))}
        >
          Tất cả ({THEME_PRESETS.length})
        </button>
        <button
          type="button"
          onclick={() => (modeFilter = 'dark')}
          class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', filterButtonClass(modeFilter === 'dark'))}
        >
          Dark ({darkCount})
        </button>
        <button
          type="button"
          onclick={() => (modeFilter = 'light')}
          class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', filterButtonClass(modeFilter === 'light'))}
        >
          Light ({lightCount})
        </button>
      </div>

      <!-- Visual Swatch Grid -->
      <div class="grid max-h-[280px] grid-cols-2 gap-1.5 overflow-y-auto pr-0.5">
        {#each filteredPresets as p (p.id)}
          {@const picked = ui.themePreset === p.id}
          <button
            type="button"
            title={p.tagline}
            onclick={() => ui.setThemePreset(p.id)}
            class={cx(
              'flex items-center gap-2 rounded-md border px-2 py-1.5 text-left transition-colors',
              picked
                ? 'border-fg/70 bg-surface-2 text-fg-strong'
                : 'border-line bg-bg text-muted hover:border-line-strong hover:text-fg-strong',
            )}
          >
            <span
              class="flex size-5 shrink-0 items-center justify-center overflow-hidden rounded-[4px] border"
              style={`background:${p.colors.background}; border-color:${p.colors.border};`}
            >
              {#if picked}
                <Check size={11} style={`color:${p.colors.text};`} strokeWidth={2.6} />
              {:else}
                <span class="size-2 rounded-full" style={`background:${p.colors.accent};`}></span>
              {/if}
            </span>
            <span class="min-w-0 flex-1">
              <span class="block truncate text-[11px] font-medium text-fg-strong">{p.name}</span>
              <span class="block text-[9.5px] text-muted uppercase">{p.mode}</span>
            </span>
          </button>
        {/each}
      </div>

      <!-- Custom Accent Overlay Bar -->
      <div class="flex flex-col gap-2 border-t border-line pt-2.5">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-medium text-fg-strong">
            Custom Accent
            {#if ui.customAccentEnabled}
              <span class="ml-1 font-mono text-[10px] text-accent">Đang bật</span>
            {/if}
          </span>
          {#if ui.customAccentEnabled}
            <button
              type="button"
              onclick={() => ui.clearCustomAccent()}
              class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5 text-[10px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
            >
              <RotateCcw size={10} /> Đặt lại
            </button>
          {/if}
        </div>

        <div class="flex items-center gap-1.5">
          {#each CURATED_ACCENT_SWATCHES as sw (sw.hex)}
            {@const isChosen = ui.customAccentEnabled && ui.customAccent.toLowerCase() === sw.hex}
            <button
              type="button"
              title={`${sw.name} (${sw.hex.toUpperCase()})`}
              aria-label={`Chọn màu nhấn ${sw.name}`}
              onclick={() => ui.setCustomAccent(sw.hex)}
              class={cx(
                'flex size-5 shrink-0 items-center justify-center rounded-full border transition-transform hover:scale-110',
                isChosen ? 'border-fg-strong ring-1 ring-fg-strong/60' : 'border-line-strong/70',
              )}
              style={`background:${sw.hex};`}
            >
              {#if isChosen}
                <span class="size-1.5 rounded-full bg-bg"></span>
              {/if}
            </button>
          {/each}

          <div class="ml-auto flex items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0.5">
            <input
              type="color"
              value={ui.customAccent}
              oninput={handleColorEvent}
              onchange={handleColorEvent}
              aria-label="Mở bảng chọn màu nhấn"
              class="size-4 shrink-0 cursor-pointer border-0 bg-transparent p-0"
            />
            <input
              type="text"
              maxlength={7}
              value={hexInput}
              oninput={handleHexInput}
              aria-label="Nhập mã màu hex"
              class="w-[58px] bg-transparent font-mono text-[10.5px] text-fg-strong uppercase focus:outline-none"
            />
          </div>
        </div>
      </div>

      <!-- Quick Typography & Density Toggles -->
      <div class="flex items-center justify-between gap-2 border-t border-line pt-2.5 text-[11px]">
        <button
          type="button"
          onclick={() => ui.toggleSerifTitles()}
          class={cx(
            'flex-1 rounded-[4px] border px-2 py-1 transition-colors',
            ui.serifTitles
              ? 'border-fg/60 bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-muted hover:text-fg-strong',
          )}
        >
          Serif titles: {ui.serifTitles ? 'ON' : 'OFF'}
        </button>
        <button
          type="button"
          onclick={() => ui.toggleCompactList()}
          class={cx(
            'flex-1 rounded-[4px] border px-2 py-1 transition-colors',
            ui.compactList
              ? 'border-fg/60 bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-muted hover:text-fg-strong',
          )}
        >
          Compact: {ui.compactList ? 'ON' : 'OFF'}
        </button>
      </div>
    </div>
  {/if}
</div>
