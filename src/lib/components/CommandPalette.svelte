<script lang="ts">
  import type { LucideIcon } from '@lucide/svelte';
  import {
    Bell,
    Bot,
    Bug,
    ClipboardCopy,
    Code,
    Code2,
    CornerDownLeft,
    FileText,
    GitBranch,
    Workflow,
    Layers,
    MessageSquarePlus,
    Moon,
    PackageOpen,
    PanelRight,
    Play,
    Plus,
    ScanSearch,
    Search,
    Settings,
    SlidersHorizontal,
    Square,
    Sun,
    Terminal,
    Trash2,
  } from '@lucide/svelte';
  import { copyAntigravityContext, openAnnotator, packVdi, runCode, runPlan } from '../commands';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { TabId } from '../types';
  import { cx, fuzzyScore, isImeComposing, modKey, statusLabel } from '../utils';
  import Dialog from './ui/Dialog.svelte';
  import Kbd from './ui/Kbd.svelte';

  interface Cmd {
    id: string;
    group: 'Feature' | 'AI' | 'Lệnh' | 'Điều hướng' | 'Giao diện';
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
    { id: 'bugfix', label: 'Fix Bug (Gom cụm gốc · Copy Reply Excel · Bản đồ)', icon: Bug },
    { id: 'bizflow', label: 'Hiểu nghiệp vụ (Drift Git · Đẩy sang TLGP · Sơ đồ)', icon: Workflow },
    { id: 'vdi', label: 'Đóng gói VDI (Dry-run nhánh đích · Băng chuyền ≤ 145 KB)', icon: PackageOpen },
    { id: 'inputs', label: 'Figma → Code (Khi làm feature mới)', icon: Layers },
    { id: 'live', label: 'Soi Live CSS (Tolerance ±1px · Gom lỗi trùng · Delta)', icon: ScanSearch },
    { id: 'tlgp', label: 'Tài liệu TLGP (Engine Rust Native · _verify_grid · Docs)', icon: FileText },
    { id: 'code', label: 'Xem nhanh Code & Diff (Code Workbench)', icon: Code2 },
  ];

  const commands = $derived.by<Cmd[]>(() => {
    const list: Cmd[] = [];
    const q = query.trim();

    if (hasTask) {
      list.push({
        id: 'copy-context',
        group: 'AI',
        label: `Copy trọn bộ Context Figma cho ${ui.agentLabel}`,
        icon: ClipboardCopy,
        keywords: 'copy prompt context antigravity figma',
        run: () => void copyAntigravityContext(),
      });
      list.push({
        id: 'toggle-ai-mode',
        group: 'AI',
        label:
          ui.aiMode === 'ide-mcp'
            ? 'Chuyển chế độ AI sang: Chạy trong Kounter'
            : 'Chuyển chế độ AI sang: IDE (MCP) — Khuyên dùng',
        icon: Bot,
        keywords: 'ide mcp mode builtin chat antigravity',
        run: () => ui.toggleAiMode(),
      });
      list.push({
        id: 'open-drawer',
        group: 'AI',
        label: `Mở ngăn Tiến độ ${ui.agentLabel} (Run Drawer)`,
        hint: `${modKey}J`,
        icon: Bot,
        keywords: 'console agent antigravity log progress drawer',
        run: () => ui.openAgentDrawer(),
      });
      if (!running) {
        list.push({ id: 'plan', group: 'AI', label: `Chạy ${ui.agentLabel}: Lập Plan`, icon: Play, keywords: 'run plan', run: runPlan });
        list.push({ id: 'code', group: 'AI', label: `Chạy ${ui.agentLabel}: Dựng Code`, icon: Code, keywords: 'run code', run: runCode });
        list.push({
          id: 'reset',
          group: 'AI',
          label: `Mở phiên ${ui.agentLabel} mới`,
          icon: MessageSquarePlus,
          keywords: 'reset conversation',
          run: () => tasks.resetConversation(),
        });
      } else {
        list.push({ id: 'stop', group: 'AI', label: `Dừng ${ui.agentLabel} đang chạy`, icon: Square, keywords: 'stop', run: () => tasks.stop() });
      }
    }

    list.push({
      id: 'new',
      group: 'Lệnh',
      label: q ? `Tạo Feature “${q}”` : 'Tạo Feature mới',
      hint: `${modKey}N`,
      icon: Plus,
      keywords: 'new feature tao moi',
      run: () => tasks.create(q || undefined),
    });

    if (gitStore.isGitRepo) {
      list.push({
        id: 'git-switch-branch',
        group: 'Lệnh',
        label: `Chuyển nhánh Git (đang ở ${gitStore.currentBranch})`,
        icon: GitBranch,
        keywords: 'git branch switch checkout nhanh',
        run: () => gitStore.openPopover('branches'),
      });
      list.push({
        id: 'git-changes',
        group: 'Lệnh',
        label: `Kiểm tra thay đổi Git (${gitStore.dirtyCount} file${gitStore.whitespaceOnlyCount > 0 ? ` · ${gitStore.whitespaceOnlyCount} space` : ''})`,
        icon: GitBranch,
        keywords: 'git status dirty diff whitespace space',
        run: () => gitStore.openPopover('changes'),
      });
      if (gitStore.whitespaceOnlyCount > 0) {
        list.push({
          id: 'git-discard-ws',
          group: 'Lệnh',
          label: `Hoàn tác ${gitStore.whitespaceOnlyCount} file chỉ đổi khoảng trắng (space)`,
          icon: GitBranch,
          keywords: 'discard revert whitespace space git',
          run: () => void gitStore.discardWhitespaceOnly(),
        });
      }
    }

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
          hint: t.id === 'code' ? undefined : `${modKey}${i + 1}`,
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
      id: 'toggle-terminal',
      group: 'Giao diện',
      label: ui.terminalOpen ? 'Ẩn Terminal nhúng' : 'Mở Terminal nhúng (zsh / bash)',
      hint: 'Ctrl+`',
      icon: Terminal,
      keywords: 'terminal shell bash zsh pty console',
      run: () => ui.toggleTerminal(),
    });
    list.push({
      id: 'toggle-chat-dock',
      group: 'Giao diện',
      label: ui.agentDocked ? 'Chuyển Chat sang dạng ngăn phủ (Drawer)' : 'Ghim Chat chia đôi màn hình (Docked Split)',
      icon: PanelRight,
      keywords: 'split dock chat pane drawer',
      run: () => {
        ui.toggleAgentDocked();
        ui.agentDrawerOpen = true;
      },
    });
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
      label: ui.theme === 'dark' ? 'Chuyển nhanh sang Ivory (Sáng)' : 'Chuyển nhanh sang Default (Tối)',
      icon: ui.theme === 'dark' ? Sun : Moon,
      keywords: 'theme dark light sang toi',
      run: () => ui.toggleTheme(),
    });
    list.push({
      id: 'config',
      group: 'Giao diện',
      label: 'Cấu hình Repo đích / Effort / Model / Auto-approve',
      icon: SlidersHorizontal,
      keywords: 'repo effort model auto approve config cau hinh',
      run: () => ui.openSettings('permissions'),
    });
    list.push({ id: 'settings', group: 'Giao diện', label: 'Cài đặt', hint: `${modKey},`, icon: Settings, run: () => ui.openSettings('agent') });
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

<Dialog open={ui.paletteOpen} onclose={close} label="Bảng lệnh Kounter" position="top" class="w-[580px] max-w-[92vw] overflow-hidden">
  <div class="flex items-center gap-2.5 border-b border-line bg-bg px-3.5">
    <Search size={14} aria-hidden="true" class="shrink-0 text-muted" />
    <input
      bind:value={query}
      onkeydown={onKey}
      placeholder={`Tìm Feature, chạy lệnh ${ui.agentLabel}, VDI, TLGP…`}
      aria-label="Tìm lệnh"
      role="combobox"
      aria-expanded="true"
      aria-controls="palette-list"
      aria-activedescendant={results[activeIdx] ? `cmd-${results[activeIdx].id}` : undefined}
      spellcheck="false"
      autocomplete="off"
      class="h-11 flex-1 bg-transparent px-1 text-[12.5px] text-fg-strong placeholder:text-muted/70"
    />
    <Kbd>esc</Kbd>
  </div>
  <div bind:this={listEl} id="palette-list" role="listbox" aria-label="Kết quả" class="max-h-[56vh] overflow-y-auto bg-surface p-1.5">
    {#if results.length === 0}
      <p class="px-3 py-8 text-center text-[11.5px] text-muted">Không tìm thấy lệnh phù hợp.</p>
    {/if}
    {#each results as cmd, i (cmd.id)}
      {@const Icon = cmd.icon}
      {#if !query.trim() && (i === 0 || results[i - 1].group !== cmd.group)}
        <div class="px-2 pt-2 pb-1 text-[10px] tracking-widest text-muted/75 uppercase">{cmd.group}</div>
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
          'flex h-8.5 w-full items-center gap-2.5 rounded-md px-2.5 text-left text-[12px] transition-colors',
          i === activeIdx ? 'bg-surface-2 text-fg-strong' : 'text-fg/85 hover:bg-surface-2/60',
        )}
      >
        <Icon size={13} class={i === activeIdx ? 'text-fg-strong' : 'text-muted'} />
        <span class="min-w-0 flex-1 truncate">{cmd.label}</span>
        {#if cmd.hint}<span class="shrink-0 text-[10.5px] text-muted">{cmd.hint}</span>{/if}
        {#if i === activeIdx}<CornerDownLeft size={11} class="shrink-0 text-muted" />{/if}
      </button>
    {/each}
  </div>
</Dialog>
