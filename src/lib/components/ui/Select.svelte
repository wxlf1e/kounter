<script lang="ts" module>
  import type { LucideIcon } from '@lucide/svelte';

  export interface SelectOption {
    value: string;
    label: string;
    triggerLabel?: string;
    hint?: string;
    disabled?: boolean;
  }
</script>

<script lang="ts">
  import { Check, ChevronDown } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { cx } from '../../utils';

  interface Props {
    options: SelectOption[];
    value?: string;
    placeholder?: string;
    ariaLabel?: string;
    title?: string;
    disabled?: boolean;
    mono?: boolean;
    inputSize?: 'xs' | 'sm' | 'md';
    align?: 'left' | 'right';
    minMenuWidth?: number;
    class?: string;
    icon?: LucideIcon;
    onvaluechange?: (value: string) => void;
  }

  let {
    options,
    value = $bindable(''),
    placeholder = 'Chọn…',
    ariaLabel,
    title,
    disabled = false,
    mono = false,
    inputSize = 'md',
    align = 'left',
    minMenuWidth = 0,
    class: klass = '',
    icon: PrefixIcon,
    onvaluechange,
  }: Props = $props();

  let open = $state(false);
  let activeIndex = $state(-1);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let menuEl = $state<HTMLDivElement | null>(null);
  let menuStyle = $state('');

  const selectedOption = $derived(options.find((o) => o.value === value) ?? null);
  const displayLabel = $derived(selectedOption?.triggerLabel ?? selectedOption?.label ?? placeholder);

  const sizeCls = $derived(
    inputSize === 'xs'
      ? 'h-6.5 px-2 text-[10.5px] gap-1.5'
      : inputSize === 'sm'
        ? 'h-7 px-2.5 text-[11.5px] gap-1.5'
        : 'h-8 px-2.5 text-[11.5px] gap-2',
  );

  function computePosition(): void {
    if (!triggerEl) return;
    const rect = triggerEl.getBoundingClientRect();
    const gap = 4;
    const maxH = 264;
    const pad = 8;
    const vw = window.innerWidth;
    const vh = window.innerHeight;

    const spaceBelow = vh - rect.bottom - pad;
    const spaceAbove = rect.top - pad;
    const flipUp = spaceBelow < 160 && spaceAbove > spaceBelow;
    const availH = Math.max(110, Math.min(maxH, (flipUp ? spaceAbove : spaceBelow) - gap));

    const targetW = Math.min(vw - pad * 2, Math.max(rect.width, minMenuWidth));
    let left = align === 'right' ? rect.right - targetW : rect.left;
    if (left + targetW > vw - pad) left = vw - pad - targetW;
    if (left < pad) left = pad;

    if (flipUp) {
      const bottom = vh - rect.top + gap;
      menuStyle = `left:${Math.round(left)}px;bottom:${Math.round(bottom)}px;min-width:${Math.round(targetW)}px;max-width:${Math.round(vw - pad * 2)}px;max-height:${Math.round(availH)}px;`;
    } else {
      const top = rect.bottom + gap;
      menuStyle = `left:${Math.round(left)}px;top:${Math.round(top)}px;min-width:${Math.round(targetW)}px;max-width:${Math.round(vw - pad * 2)}px;max-height:${Math.round(availH)}px;`;
    }
  }

  async function openMenu(): Promise<void> {
    if (disabled) return;
    computePosition();
    const curIdx = options.findIndex((o) => o.value === value && !o.disabled);
    activeIndex = curIdx >= 0 ? curIdx : options.findIndex((o) => !o.disabled);
    open = true;
    await tick();
    scrollActiveIntoView();
  }

  function closeMenu(returnFocus = false): void {
    if (!open) return;
    open = false;
    activeIndex = -1;
    if (returnFocus) triggerEl?.focus();
  }

  function toggleMenu(e: MouseEvent): void {
    e.stopPropagation();
    if (open) closeMenu();
    else void openMenu();
  }

  function pick(opt: SelectOption): void {
    if (opt.disabled) return;
    value = opt.value;
    closeMenu(true);
    onvaluechange?.(opt.value);
  }

  function scrollActiveIntoView(): void {
    if (!menuEl || activeIndex < 0) return;
    const row = menuEl.querySelector<HTMLElement>(`[data-opt-idx="${activeIndex}"]`);
    row?.scrollIntoView({ block: 'nearest' });
  }

  function moveActive(dir: 1 | -1): void {
    if (options.length === 0) return;
    const len = options.length;
    let idx = activeIndex;
    for (let step = 0; step < len; step++) {
      idx = (idx + dir + len) % len;
      if (!options[idx]?.disabled) {
        activeIndex = idx;
        scrollActiveIntoView();
        return;
      }
    }
  }

  function onTriggerKeyDown(e: KeyboardEvent): void {
    if (disabled) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!open) {
        void openMenu();
      } else {
        moveActive(e.key === 'ArrowDown' ? 1 : -1);
      }
      return;
    }
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (!open) {
        void openMenu();
      } else if (activeIndex >= 0 && options[activeIndex]) {
        pick(options[activeIndex]);
      }
      return;
    }
    if (e.key === 'Escape' && open) {
      e.preventDefault();
      e.stopPropagation();
      closeMenu(true);
      return;
    }
    if (e.key === 'Tab' && open) {
      closeMenu();
    }
  }

  function onWindowPointerDown(e: PointerEvent): void {
    if (!open) return;
    const target = e.target as Node | null;
    if (target && (triggerEl?.contains(target) || menuEl?.contains(target))) return;
    closeMenu();
  }

  function onWindowScroll(e: Event): void {
    if (!open) return;
    const target = e.target as Node | null;
    if (target && menuEl?.contains(target)) return;
    closeMenu();
  }

  function onWindowResize(): void {
    if (open) computePosition();
  }
</script>

<svelte:window
  onpointerdown={onWindowPointerDown}
  onscrollcapture={onWindowScroll}
  onresize={onWindowResize}
/>

<div class={cx('relative inline-flex min-w-0', klass)}>
  <button
    bind:this={triggerEl}
    type="button"
    {disabled}
    aria-label={ariaLabel}
    aria-haspopup="listbox"
    aria-expanded={open}
    title={title ?? selectedOption?.label ?? placeholder}
    onclick={toggleMenu}
    onkeydown={onTriggerKeyDown}
    class={cx(
      'flex w-full min-w-0 items-center justify-between rounded-[6px] border text-left transition-colors outline-none disabled:opacity-45',
      sizeCls,
      mono && 'font-mono',
      open
        ? 'border-fg/70 bg-surface-2 text-fg-strong'
        : 'border-line bg-bg text-fg hover:border-line-strong hover:bg-surface-2/70 hover:text-fg-strong',
    )}
  >
    <span class="flex min-w-0 flex-1 items-center gap-1.5">
      {#if PrefixIcon}
        <PrefixIcon size={12} aria-hidden="true" class="shrink-0 text-muted" />
      {/if}
      <span class={cx('min-w-0 flex-1 truncate', !selectedOption && 'text-muted')}>
        {displayLabel}
      </span>
    </span>
    <ChevronDown
      size={12}
      aria-hidden="true"
      class={cx(
        'shrink-0 text-muted transition-transform duration-150',
        open && 'rotate-180 text-fg-strong',
      )}
    />
  </button>

  {#if open}
    <div
      bind:this={menuEl}
      role="listbox"
      aria-label={ariaLabel}
      style={menuStyle}
      class="glass-popover fixed z-[140] overflow-y-auto p-1 animate-pop-in"
    >
      {#if options.length === 0}
        <div class="px-2.5 py-2 text-[11px] text-muted">Không có tùy chọn nào</div>
      {:else}
        {#each options as opt, i (opt.value)}
          {@const isSelected = opt.value === value}
          {@const isActive = i === activeIndex}
          <button
            type="button"
            role="option"
            aria-selected={isSelected}
            disabled={opt.disabled}
            data-opt-idx={i}
            onmouseenter={() => (activeIndex = i)}
            onclick={(e) => {
              e.stopPropagation();
              pick(opt);
            }}
            class={cx(
              'flex w-full items-center justify-between gap-2 rounded-[4px] px-2.5 py-1.5 text-left text-[11.5px] transition-colors disabled:opacity-40',
              mono && 'font-mono',
              isSelected
                ? 'bg-surface-2 font-medium text-fg-strong'
                : isActive
                  ? 'bg-surface-2/70 text-fg-strong'
                  : 'text-fg hover:bg-surface-2/70 hover:text-fg-strong',
            )}
          >
            <span class="min-w-0 flex-1">
              <span class="block truncate">{opt.label}</span>
              {#if opt.hint}
                <span class="block truncate font-sans text-[10px] font-normal text-muted">{opt.hint}</span>
              {/if}
            </span>
            {#if isSelected}
              <Check size={12} aria-hidden="true" class="shrink-0 text-fg-strong" />
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  {/if}
</div>
