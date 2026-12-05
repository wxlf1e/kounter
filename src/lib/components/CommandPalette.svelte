<script lang="ts">
  import type { LucideIcon } from '@lucide/svelte';
  import {
    Bell,
    Bot,
    ClipboardCopy,
    Code,
    CornerDownLeft,
    FileJson,
    FileText,
    Workflow,
    Layers,
    MessageSquarePlus,
    Moon,
    PackageOpen,
    Play,
    Plus,
    ScanSearch,
    Search,
    Settings,
    SlidersHorizontal,
    Square,
    Sun,
    Trash2,
  } from '@lucide/svelte';
  import { copyAntigravityContext, importNewBundle, openAnnotator, packVdi, runCode, runPlan } from '../commands';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId } from '../types';
  import { cx, fuzzyScore, isImeComposing, modKey, statusLabel } from '../utils';
  import Dialog from './ui/Dialog.svelte';
  import Kbd from './ui/Kbd.svelte';

  interface Cmd {
    id: string;
    group: 'Feature' | 'Antigravity' | 'Lệnh' | 'Điều hướng' | 'Giao diện';
    label: string;
    hint?: string;
    icon: LucideIcon;
    keywords?: string;
    run: () => void;
  }

  let query = $state('');
  let activeIdx = $state(0);
  let listEl = $state<HTMLDivElement | null>(null);

  const hasTask = $derived(tasks.selected !== null);
  const running = $derived(tasks.isRunning);

  const tabCmds: { id: TabId; label: string; icon: LucideIcon }[] = [
    { id: 'inputs', label: 'Figma → Code (Giao diện 100%)', icon: Layers },
    { id: 'live', label: 'Soi Live CSS (Kết quả từng màn & AI Fix)', icon: ScanSearch },
    { id: 'vdi', label: 'Đóng gói VDI', icon: PackageOpen },
    { id: 'tlgp', label: 'Tài liệu TLGP', icon: FileText },
    { id: 'bizflow', label: 'Sơ đồ nghiệp vụ (TLNV ↔ code)', icon: Workflow },
  ];

  const commands = $derived.by<Cmd[]>(() => {
    const list: Cmd[] = [];
    const q = query.trim();

    if (hasTask) {
      list.push({
        id: 'copy-context',
        group: 'Antigravity',
        label: 'Copy trọn bộ Context Figma cho Antigravity',
        icon: ClipboardCopy,
        keywords: 'copy prompt context antigravity figma',
        run: () => void copyAntigravityContext(),
      });
      list.push({
        id: 'open-drawer',
        group: 'Antigravity',
        label: 'Mở Antigravity Console Drawer',
        hint: `${modKey}J`,
        icon: Bot,
        keywords: 'console agent antigravity log',
        run: () => ui.openAgentDrawer(),
      });
      if (!running) {
        list.push({ id: 'plan', group: 'Antigravity', label: 'Chạy Antigravity: Lập Plan', icon: Play, keywords: 'run plan', run: runPlan });
        list.push({ id: 'code', group: 'Antigravity', label: 'Chạy Antigravity: Dựng Code', icon: Code, keywords: 'run code', run: runCode });
        list.push({
          id: 'reset',
          group: 'Antigravity',
          label: 'Mở phiên Antigravity mới',
          icon: MessageSquarePlus,
          keywords: 'reset conversation',
          run: () => tasks.resetConversation(),
        });
      } else {
        list.push({ id: 'stop', group: 'Antigravity', label: 'Dừng Antigravity đang chạy', icon: Square, keywords: 'stop', run: () => tasks.stop() });
      }
    }

    list.push({
      id: 'new',
      group: 'Lệnh',
      label: q ? `Tạo Feature “${q}”` : 'Tạo Feature mới',
      hint: `${modKey}N`,
      icon: Plus,
      keywords: 'new feature tao moi',
      run: () => tasks.create(q || 'New Feature'),
    });
    list.push({ id: 'import', group: 'Lệnh', label: 'Import màn hình Figma (.json)', icon: FileJson, keywords: 'bundle figma', run: importNewBundle });

    if (hasTask) {
      list.push({ id: 'vdi', group: 'Lệnh', label: 'Đóng gói VDI ngay (.ps1)', icon: PackageOpen, keywords: 'pack vdi ps1', run: packVdi });
      list.push({ id: 'annot', group: 'Lệnh', label: 'Mở khung khoanh vùng & đánh số TLGP', icon: ScanSearch, keywords: 'tlgp annotator', run: openAnnotator });
      list.push({
        id: 'delete-feature',
        group: 'Lệnh',
        label: `Xóa Feature “${tasks.selected?.title || 'hiện tại'}”`,
        icon: Trash2,
        keywords: 'delete remove xoa',
        run: () => void tasks.deleteSelected(),
      });
      if (tasks.tasks.length > 1) {
        list.push({
          id: 'delete-all-features',
          group: 'Lệnh',
          label: `Xóa toàn bộ ${tasks.tasks.length} Feature`,
          icon: Trash2,
          keywords: 'delete all clear xoa het',
          run: () => void tasks.deleteAll(),
        });
      }
      tabCmds.forEach((t, i) =>
        list.push({
          id: `tab-${t.id}`,
          group: 'Điều hướng',
          label: `Chuyển sang ${t.label}`,
          hint: `${modKey}${i + 1}`,
          icon: t.icon,
          keywords: 'tab module',
          run: () => ui.setTab(t.id),
        }),
      );
    }

    for (const t of tasks.tasks) {
      list.push({
        id: `task-${t.id}`,
        group: 'Feature',
        label: t.title || 'Untitled Feature',
        hint: statusLabel(t.status),
        icon: Layers,
        run: () => tasks.select(t.id),
      });
    }

    list.push({
      id: 'notif',
      group: 'Giao diện',
      label: 'Mở Trung tâm Thông báo',
      icon: Bell,
      keywords: 'notification thong bao',
      run: () => (ui.notificationsOpen = true),
    });
    list.push({
      id: 'theme',
      group: 'Giao diện',
      label: ui.theme === 'dark' ? 'Chuyển sang Alabaster Sáng' : 'Chuyển sang Obsidian Cam',
      icon: ui.theme === 'dark' ? Sun : Moon,
      keywords: 'theme dark light glass cam den',
      run: () => ui.toggleTheme(),
    });
    list.push({
      id: 'config',
      group: 'Giao diện',
      label: ui.configCollapsed ? 'Hiện thanh cấu hình Repo / Model' : 'Ẩn thanh cấu hình Repo / Model',
      icon: SlidersHorizontal,
      run: () => ui.toggleConfig(),
    });
    list.push({ id: 'settings', group: 'Giao diện', label: 'Cài đặt & Hiệu năng', hint: `${modKey},`, icon: Settings, run: () => (ui.settingsOpen = true) });
    return list;
  });

  const results = $derived.by(() => {
    const q = query.trim();
    if (!q) return commands;
    return commands
      .map((c) => ({ c, s: Math.max(fuzzyScore(q, c.label), fuzzyScore(q, `${c.label} ${c.keywords ?? ''}`) - 50) }))
      .filter((x) => x.s >= 0 || x.c.id === 'new')
      .sort((a, b) => b.s - a.s)
      .map((x) => x.c);
  });

  $effect(() => {
    void query;
    activeIdx = 0;
  });

  $effect(() => {
    if (ui.paletteOpen) query = '';
  });

  function close(): void {
    ui.paletteOpen = false;
  }

  function exec(cmd: Cmd | undefined): void {
    if (!cmd) return;
    close();
    cmd.run();
  }

  function onKey(e: KeyboardEvent): void {
    const n = results.length;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (n === 0) return;
      activeIdx = (activeIdx + (e.key === 'ArrowDown' ? 1 : -1) + n) % n;
      queueMicrotask(() => listEl?.querySelector(`[data-idx="${activeIdx}"]`)?.scrollIntoView({ block: 'nearest' }));
    } else if (e.key === 'Enter' && !isImeComposing(e)) {
      e.preventDefault();
      exec(results[activeIdx]);
    }
  }
</script>

<Dialog open={ui.paletteOpen} onclose={close} label="Bảng lệnh Kounter" position="top" class="w-[600px] max-w-[92vw] overflow-hidden">
  <div class="flex items-center gap-2.5 border-b border-line px-4 transition-colors focus-within:border-accent/65 focus-within:bg-accent-soft/20">
    <Search size={15} aria-hidden="true" class="shrink-0 text-orchid" />
    <input
      bind:value={query}
      onkeydown={onKey}
      placeholder="Tìm Feature, chạy lệnh Antigravity, VDI, TLGP…"
      aria-label="Tìm lệnh"
      role="combobox"
      aria-expanded="true"
      aria-controls="palette-list"
      aria-activedescendant={results[activeIdx] ? `cmd-${results[activeIdx].id}` : undefined}
      spellcheck="false"
      autocomplete="off"
      class="h-12 flex-1 rounded-md bg-transparent px-1 text-[13.5px] text-fg-strong placeholder:text-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/45"
    />
    <Kbd>esc</Kbd>
  </div>
  <div bind:this={listEl} id="palette-list" role="listbox" aria-label="Kết quả" class="max-h-[56vh] overflow-y-auto p-2">
    {#if results.length === 0}
      <p class="px-3 py-8 text-center text-[12px] text-subtle">Không tìm thấy lệnh phù hợp.</p>
    {/if}
    {#each results as cmd, i (cmd.id)}
      {@const Icon = cmd.icon}
      {#if !query.trim() && (i === 0 || results[i - 1].group !== cmd.group)}
        <div class="px-2.5 pt-2.5 pb-1 text-[10px] font-semibold tracking-wider text-subtle uppercase">{cmd.group}</div>
      {/if}
      <button
        type="button"
        role="option"
        id={`cmd-${cmd.id}`}
        data-idx={i}
        aria-selected={i === activeIdx}
        tabindex="-1"
        onmousemove={() => (activeIdx = i)}
        onclick={() => exec(cmd)}
        class={cx(
          'flex h-9.5 w-full items-center gap-2.5 rounded-[11px] px-3 text-left text-[12.5px] transition-colors',
          i === activeIdx ? 'lunor-nav-active text-fg-strong' : 'border border-transparent text-fg/85',
        )}
      >
        <Icon size={14} class={i === activeIdx ? 'text-orchid' : 'text-muted'} />
        <span class="min-w-0 flex-1 truncate">{cmd.label}</span>
        {#if cmd.hint}<span class="shrink-0 font-mono text-2xs text-subtle">{cmd.hint}</span>{/if}
        {#if i === activeIdx}<CornerDownLeft size={12} class="shrink-0 text-orchid" />{/if}
      </button>
    {/each}
  </div>
</Dialog>
