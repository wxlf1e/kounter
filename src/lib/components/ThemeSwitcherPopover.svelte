<script lang="ts">
  import { Check, Moon, Palette, Sun, SunDim, X } from '@lucide/svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { THEME_PRESETS, ui } from '../stores/ui.svelte';
  import { cx } from '../utils';

  let rootEl = $state<HTMLDivElement | null>(null);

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

  const activeSwatch = $derived.by(() => {
    if (ui.themePreset === 'custom') return ui.customAccent;
    return THEME_PRESETS.find((p) => p.id === ui.themePreset)?.swatch ?? '#3b82f6';
  });
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKeydown} />

<div class="relative" bind:this={rootEl}>
  <button
    type="button"
    onclick={() => ui.toggleThemePopover()}
    title="Custom Theme, Màu chủ đạo & Độ xuyên thấu nền"
    aria-label="Tùy biến giao diện & độ xuyên thấu"
    aria-expanded={ui.themePopoverOpen}
    class={cx(
      'relative flex h-8 items-center gap-1.5 rounded-full border px-2.5 text-[11.5px] font-medium transition-colors duration-150',
      ui.themePopoverOpen
        ? 'border-accent/55 bg-accent-soft text-fg-strong shadow-[0_0_18px_-4px_var(--glass-glow)]'
        : 'border-line bg-surface-2/80 text-muted hover:border-line-strong hover:bg-surface-3/70 hover:text-fg-strong',
    )}
  >
    <Palette size={13} aria-hidden="true" class="text-orchid" />
    <span
      class="size-2.5 rounded-full border border-white/50 shadow-[0_0_8px_var(--glass-glow)]"
      style={`background: ${activeSwatch};`}
      aria-hidden="true"
    ></span>
  </button>

  {#if ui.themePopoverOpen}
    <div
      use:focusTrap={ui.themePopoverOpen}
      role="dialog"
      aria-label="Custom Theme Studio"
      tabindex="-1"
      class="glass-popover absolute top-full right-0 z-50 mt-2.5 flex w-[336px] max-w-[92vw] animate-pop-in flex-col gap-3.5 p-4 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60"
    >
      <header class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="glass-orb-active flex size-7 items-center justify-center rounded-full">
            <Palette size={13} aria-hidden="true" />
          </span>
          <div>
            <p class="text-[12.5px] font-semibold tracking-tight text-fg-strong">Custom Theme Studio</p>
            <p class="text-[10.5px] text-subtle">Claymorphism · Corner Glow · Xuyên thấu</p>
          </div>
        </div>
        <button
          type="button"
          aria-label="Đóng bảng Custom Theme"
          onclick={() => (ui.themePopoverOpen = false)}
          class="flex size-6.5 items-center justify-center rounded-full border border-line bg-surface-2 text-subtle hover:text-fg-strong"
        >
          <X size={12} />
        </button>
      </header>

      <!-- Dark / Light Mode Segmented Clay Pill -->
      <div class="grid grid-cols-2 gap-1 rounded-[13px] border border-line bg-surface-2/75 p-1" role="group" aria-label="Chế độ sáng tối">
        <button
          type="button"
          aria-pressed={ui.theme === 'dark'}
          onclick={() => ui.theme !== 'dark' && ui.toggleTheme()}
          class={cx(
            'inline-flex items-center justify-center gap-1.5 rounded-[9px] border py-1.5 text-[11.5px] font-medium transition-colors',
            ui.theme === 'dark' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
          )}
        >
          <Moon size={12} aria-hidden="true" class={ui.theme === 'dark' ? 'text-orchid' : ''} />
          Dark Fintech
        </button>
        <button
          type="button"
          aria-pressed={ui.theme === 'light'}
          onclick={() => ui.theme !== 'light' && ui.toggleTheme()}
          class={cx(
            'inline-flex items-center justify-center gap-1.5 rounded-[9px] border py-1.5 text-[11.5px] font-medium transition-colors',
            ui.theme === 'light' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
          )}
        >
          <Sun size={12} aria-hidden="true" class={ui.theme === 'light' ? 'text-orchid' : ''} />
          Light Clay
        </button>
      </div>

      <!-- Accent Presets + Custom Color Picker -->
      <div class="flex flex-col gap-2">
        <span class="text-[11px] font-semibold text-subtle">Bảng màu chủ đạo</span>
        <div class="grid grid-cols-2 gap-1.5">
          {#each THEME_PRESETS as p (p.id)}
            {@const picked = ui.themePreset === p.id}
            <button
              type="button"
              onclick={() => ui.setThemePreset(p.id)}
              class={cx(
                'flex items-center gap-2 rounded-[12px] border px-2.5 py-2 text-left transition-colors',
                picked
                  ? 'glass-seg-active'
                  : 'border-line bg-surface-2/60 text-muted hover:border-line-strong hover:text-fg-strong',
              )}
            >
              <span
                class="flex size-5.5 shrink-0 items-center justify-center rounded-full border border-white/40 shadow-sm"
                style={`background: linear-gradient(135deg, ${p.swatch}, ${p.swatch2});`}
              >
                {#if picked}
                  <Check size={11} class="text-white" strokeWidth={2.8} />
                {/if}
              </span>
              <span class="min-w-0 flex-1 truncate text-[11.5px] font-medium text-fg-strong">{p.name}</span>
            </button>
          {/each}

          <!-- Custom Hex Swatch Picker -->
          <label
            class={cx(
              'flex cursor-pointer items-center gap-2 rounded-[12px] border px-2.5 py-2 text-left transition-colors',
              ui.themePreset === 'custom'
                ? 'glass-seg-active'
                : 'border-line bg-surface-2/60 text-muted hover:border-line-strong hover:text-fg-strong',
            )}
          >
            <input
              type="color"
              value={ui.customAccent}
              oninput={(e) => ui.setCustomAccent((e.currentTarget as HTMLInputElement).value)}
              aria-label="Chọn màu accent tùy chỉnh"
              class="size-5.5 shrink-0 cursor-pointer rounded-full border-0 bg-transparent p-0"
            />
            <span class="min-w-0 flex-1 truncate font-mono text-[11px] font-medium text-fg-strong">
              {ui.themePreset === 'custom' ? ui.customAccent.toUpperCase() : 'Tự chọn…'}
            </span>
          </label>
        </div>
      </div>

      <!-- Translucent Background Opacity Slider -->
      <div class="clay-subcard flex flex-col gap-2 p-3">
        <div class="flex items-center justify-between text-[11.5px]">
          <span class="font-medium text-fg-strong">Độ xuyên thấu nền</span>
          <span class="rounded-full border border-accent/35 bg-accent-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-lavender tabular-nums">
            {ui.bgOpacity}%
          </span>
        </div>
        <input
          type="range"
          min="35"
          max="98"
          step="1"
          value={ui.bgOpacity}
          oninput={(e) => ui.setBgOpacity(Number((e.currentTarget as HTMLInputElement).value))}
          aria-label="Độ mờ nền xuyên thấu"
          class="h-1.5 w-full cursor-pointer accent-accent"
        />
        <div class="flex items-center justify-between text-[10px] text-subtle">
          <span>35% Xuyên thấu sâu</span>
          <span>98% Đặc sâu</span>
        </div>
      </div>

      <!-- Corner Gradient Glow Toggle -->
      <div class="flex items-center justify-between gap-2 rounded-[12px] border border-line bg-surface-2/65 px-3 py-2">
        <span class="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-fg">
          <SunDim size={13} aria-hidden="true" class="text-orchid" />
          Card Corner Gradient Glow
        </span>
        <button
          type="button"
          role="switch"
          aria-checked={ui.cornerGlow}
          aria-label="Bật hoặc tắt hiệu ứng phát sáng góc thẻ"
          onclick={() => ui.toggleCornerGlow()}
          class={cx(
            'relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors',
            ui.cornerGlow ? 'border-accent/55 bg-accent' : 'border-line-strong bg-surface-3',
          )}
        >
          <span
            class={cx(
              'inline-block size-3.5 rounded-full bg-white shadow-sm transition-transform',
              ui.cornerGlow ? 'translate-x-4.5' : 'translate-x-0.5',
            )}
          ></span>
        </button>
      </div>
    </div>
  {/if}
</div>
