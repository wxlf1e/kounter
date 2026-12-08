<script lang="ts">
  import {
    AlertTriangle,
    ArrowUpRight,
    Blocks,
    Bot,
    Check,
    CheckCircle2,
    ClipboardCopy,
    FolderOpen,
    Gauge,
    Keyboard,
    LogIn,
    Palette,
    Radio,
    RefreshCw,
    RotateCcw,
    Search,
    Server,
    ShieldCheck,
    Terminal,
    X,
    XCircle,
  } from '@lucide/svelte';
  import { onDestroy } from 'svelte';
  import { api, getAppInfo, isTauri } from '../api';
  import { copyText, hasNativeDialogs, openExternal, pickDirectory } from '../native';
  import { foldVi, searchSettingsCatalog } from '../settingsSearch';
  import { agent } from '../stores/agent.svelte';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { CURATED_ACCENT_SWATCHES, THEME_PRESETS, ui, type SettingsSectionId } from '../stores/ui.svelte';
  import type {
    ActiveAgent,
    AgentProvider,
    AgyExtensionsResponse,
    AgyRemoteControlStatus,
    AgyTransport,
    AppSettings,
    DetectedAgent,
    EnvCheckResponse,
    Task,
  } from '../types';
  import { cx, errMessage, modKey } from '../utils';
  import Badge from './ui/Badge.svelte';
  import Button from './ui/Button.svelte';
  import Dialog from './ui/Dialog.svelte';
  import Field from './ui/Field.svelte';
  import Input from './ui/Input.svelte';
  import Kbd from './ui/Kbd.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';
  import Toggle from './ui/Toggle.svelte';

  interface SectionMeta {
    id: SettingsSectionId;
    label: string;
    subtitle: string;
    icon: typeof Palette;
    group: 'antigravity' | 'workspace';
  }

  const SECTIONS: SectionMeta[] = [
    {
      id: 'agent',
      label: 'Agent & Model',
      subtitle: 'Tài khoản Google, Quota, Model & mức suy luận mặc định',
      icon: Bot,
      group: 'antigravity',
    },
    {
      id: 'permissions',
      label: 'Quyền & An toàn',
      subtitle: 'Chính sách duyệt công cụ tự động và Terminal Sandbox',
      icon: ShieldCheck,
      group: 'antigravity',
    },
    {
      id: 'extensions',
      label: 'Plugins & MCP',
      subtitle: 'Bật/tắt trực tiếp MCP Servers, Plugins và Skills của `agy`',
      icon: Blocks,
      group: 'antigravity',
    },
    {
      id: 'workspace',
      label: 'Workspace & Repo',
      subtitle: 'Thư mục mã nguồn mặc định, Git branch & cấu hình CLI',
      icon: FolderOpen,
      group: 'workspace',
    },
    {
      id: 'appearance',
      label: 'Giao diện',
      subtitle: 'Theme sáng/tối, màu nhấn và mật độ hiển thị',
      icon: Palette,
      group: 'workspace',
    },
    {
      id: 'environment',
      label: 'Chẩn đoán',
      subtitle: 'Kiểm tra binary CLI, Chrome CDP, Python & Git',
      icon: Gauge,
      group: 'workspace',
    },
    {
      id: 'keyboard',
      label: 'Phím tắt',
      subtitle: 'Phím tắt điều hướng nhanh toàn cục',
      icon: Keyboard,
      group: 'workspace',
    },
  ];

  const ANTIGRAVITY_SECTIONS = SECTIONS.filter((s) => s.group === 'antigravity');
  const WORKSPACE_SECTIONS = SECTIONS.filter((s) => s.group === 'workspace');

  const shortcuts = [
    { keys: [modKey, '1…6'], label: 'Chuyển nhanh Fix Bug / Nghiệp vụ / VDI / Figma / Live / TLGP' },
    { keys: [modKey, 'J'], label: `Mở / đóng ${ui.agentLabel} Chat (Split Pane / Drawer)` },
    { keys: ['Ctrl', '`'], label: 'Mở / ẩn Terminal nhúng phía dưới' },
    { keys: [modKey, 'K'], label: 'Tìm kiếm & chạy lệnh nhanh (hoặc nhấn /)' },
    { keys: [modKey, 'B'], label: 'Ẩn / hiện thanh bên' },
    { keys: [modKey, 'N'], label: 'Tạo Feature mới' },
    { keys: [modKey, ','], label: 'Mở Cài đặt' },
  ];

  const PROVIDER_OPTIONS: { value: AgentProvider; label: string }[] = [
    { value: 'auto', label: 'Tự động ưu tiên Antigravity (agy → claude → codex → gemini)' },
    { value: 'agy', label: 'Antigravity CLI (agy)' },
    { value: 'claude', label: 'Claude Code CLI (claude)' },
    { value: 'codex', label: 'OpenAI Codex CLI (codex)' },
    { value: 'gemini', label: 'Google Gemini CLI (gemini)' },
    { value: 'custom', label: 'Lệnh Agent CLI tùy chỉnh' },
  ];

  const TRANSPORT_OPTIONS: SelectOption[] = [
    {
      value: 'acp',
      label: 'ACP Server chính thức (`agy acp --stdio`) — Khuyên dùng',
      hint: 'Phiên ấm · Duyệt quyền · Ảnh',
    },
    {
      value: 'headless',
      label: 'Headless CLI (`agy -p --output-format stream-json`)',
      hint: 'Từng lượt độc lập',
    },
  ];

  const EFFORT_OPTIONS: SelectOption[] = [
    { value: 'low', label: 'Low', hint: 'Nhanh' },
    { value: 'medium', label: 'Medium', hint: 'Cân bằng' },
    { value: 'high', label: 'High', hint: 'Khuyên dùng' },
    { value: 'xhigh', label: 'Extra', hint: 'Suy luận sâu' },
    { value: 'max', label: 'Max', hint: 'Tối đa' },
  ];

  const GLOBAL_EFFORT_OPTIONS: SelectOption[] = [
    { value: '', label: 'Theo mặc định của Antigravity' },
    ...EFFORT_OPTIONS,
  ];

  const activeTask = $derived(tasks.selected);
  const agyCaps = $derived(agent.capabilities);

  const modelSelectOptions = $derived.by<SelectOption[]>(() => {
    const out: SelectOption[] = [{ value: '', label: 'Mặc định của Antigravity' }];
    const bases = agyCaps?.baseModels ?? [];
    for (const bm of bases) {
      out.push({ value: bm.id, label: bm.name, hint: bm.id });
    }
    const cur = (activeTask?.model ?? '').trim();
    if (cur && !out.some((o) => o.value === cur)) {
      out.push({ value: cur, label: cur, hint: 'tùy chỉnh' });
    }
    const defM = draftDefaultModel.trim();
    if (defM && !out.some((o) => o.value === defM)) {
      out.push({ value: defM, label: defM, hint: 'tùy chỉnh' });
    }
    return out;
  });

  let activeSection = $state<SettingsSectionId>('agent');
  let searchQuery = $state('');
  let extFilter = $state('');
  let themeFilter = $state<'all' | 'dark' | 'light'>('all');
  let customHexInput = $state(ui.customAccent.toUpperCase());
  $effect(() => {
    customHexInput = ui.customAccent.toUpperCase();
  });

  function onSettingsAccentColor(e: Event): void {
    ui.setCustomAccent((e.currentTarget as HTMLInputElement).value);
  }
  function onSettingsAccentHex(e: Event): void {
    const raw = (e.currentTarget as HTMLInputElement).value;
    customHexInput = raw.toUpperCase();
    ui.setCustomAccent(raw);
  }

  const darkThemeCount = THEME_PRESETS.filter((p) => p.mode === 'dark').length;
  const lightThemeCount = THEME_PRESETS.filter((p) => p.mode === 'light').length;
  const visibleThemes = $derived(
    themeFilter === 'all' ? THEME_PRESETS : THEME_PRESETS.filter((p) => p.mode === themeFilter),
  );
  function themeFilterBtnClass(active: boolean): string {
    if (active) return 'border-fg/60 bg-surface-2 font-medium text-fg-strong';
    return 'border-line bg-bg text-muted hover:text-fg-strong';
  }

  let draftRepo = $state('');
  let draftAgy = $state('');
  let draftPython = $state('');
  let draftProvider = $state<AgentProvider>('auto');
  let draftCustomArgs = $state('');
  let draftTransport = $state<AgyTransport>('acp');
  let draftSandbox = $state(false);
  let draftAgyAgent = $state('');
  let draftDefaultAutoApprove = $state(true);
  let draftDefaultModel = $state('');
  let draftDefaultEffort = $state('');

  let detectedAgents = $state<DetectedAgent[]>([]);
  let activeAgent = $state<ActiveAgent | null>(null);
  let saving = $state(false);
  let bulkApplying = $state(false);
  let savedFlash = $state(false);
  let savedFlashTimer: ReturnType<typeof setTimeout> | null = null;

  let checkingEnv = $state(false);
  let extensionsData = $state<AgyExtensionsResponse | null>(null);
  let loadingExtensions = $state(false);
  let togglingExt = $state<string | null>(null);
  let remoteStatus = $state<AgyRemoteControlStatus | null>(null);
  let remoteBusy = $state(false);
  let loginBusy = $state(false);

  onDestroy(() => {
    if (savedFlashTimer) clearTimeout(savedFlashTimer);
  });

  const searchResults = $derived(searchSettingsCatalog(searchQuery));
  const isSearching = $derived(searchQuery.trim().length > 0);
  const currentSectionMeta = $derived(SECTIONS.find((s) => s.id === activeSection) ?? SECTIONS[0]);

  const filteredMcpServers = $derived.by(() => {
    const list = extensionsData?.mcpServers ?? [];
    const q = foldVi(extFilter);
    if (!q) return list;
    return list.filter((s) => foldVi(`${s.name} ${s.type} ${s.target ?? ''}`).includes(q));
  });

  const filteredPlugins = $derived.by(() => {
    const list = extensionsData?.plugins ?? [];
    const q = foldVi(extFilter);
    if (!q) return list;
    return list.filter((p) => foldVi(p.name).includes(q));
  });

  const customAgentOptions = $derived.by<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: '', label: 'Mặc định (Antigravity Agent chuẩn)' }];
    for (const name of extensionsData?.agents ?? []) {
      opts.push({ value: name, label: name, hint: '--agent' });
    }
    const cur = draftAgyAgent.trim();
    if (cur && !opts.some((o) => o.value === cur)) {
      opts.push({ value: cur, label: cur, hint: 'tùy chỉnh' });
    }
    return opts;
  });

  function normalizeProvider(v: string | undefined): AgentProvider {
    if (v === 'agy' || v === 'claude' || v === 'codex' || v === 'gemini' || v === 'custom') return v;
    return 'auto';
  }

  function quotaBarColor(pct: number): string {
    if (pct <= 15) return 'bg-danger';
    if (pct <= 40) return 'bg-warning';
    return 'bg-success';
  }

  function triggerSavedBadge(): void {
    savedFlash = true;
    if (savedFlashTimer) clearTimeout(savedFlashTimer);
    savedFlashTimer = setTimeout(() => {
      savedFlash = false;
      savedFlashTimer = null;
    }, 1800);
  }

  async function loadSettingsAndEnv(): Promise<void> {
    checkingEnv = true;
    try {
      const [sRes, envRes] = await Promise.all([
        api<{
          ok: boolean;
          settings: AppSettings;
          effectiveDefaultRepo: string;
          detectedAgents?: DetectedAgent[];
          activeAgent?: ActiveAgent | null;
        }>('/api/settings'),
        api<EnvCheckResponse>('/api/env-check'),
      ]);
      draftRepo = sRes.settings?.defaultRepoPath || sRes.effectiveDefaultRepo || '';
      draftAgy = sRes.settings?.agyBin || '';
      draftPython = sRes.settings?.pythonBin || '';
      draftProvider = normalizeProvider(sRes.settings?.agentProvider);
      draftCustomArgs = sRes.settings?.customAgentArgs || '';
      draftTransport = sRes.settings?.agyTransport === 'headless' ? 'headless' : 'acp';
      draftSandbox = Boolean(sRes.settings?.agySandbox);
      draftAgyAgent = sRes.settings?.agyAgent || '';
      draftDefaultAutoApprove = sRes.settings?.defaultAutoApprove !== false;
      draftDefaultModel = sRes.settings?.defaultModel || '';
      draftDefaultEffort = sRes.settings?.defaultEffort || '';
      detectedAgents = sRes.detectedAgents ?? [];
      activeAgent = sRes.activeAgent ?? null;
      ui.activeAgentProvider = activeAgent?.provider ?? '';
      ui.envCheck = envRes;
      void agent.loadCapabilities(false);
      void loadExtensionsAndRemote();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    } finally {
      checkingEnv = false;
    }
  }

  async function loadExtensionsAndRemote(): Promise<void> {
    loadingExtensions = true;
    try {
      const [extRes, rcRes] = await Promise.all([
        api<AgyExtensionsResponse>('/api/agy/extensions').catch(() => null),
        api<AgyRemoteControlStatus>('/api/agy/remote-control').catch(() => null),
      ]);
      if (extRes) extensionsData = extRes;
      if (rcRes) remoteStatus = rcRes;
    } finally {
      loadingExtensions = false;
    }
  }

  async function persistSettings(
    patch?: Partial<AppSettings>,
    opts?: { applyAutoApproveToAllTasks?: boolean; toastMessage?: string },
  ): Promise<void> {
    if (patch) {
      if (patch.defaultRepoPath !== undefined) draftRepo = patch.defaultRepoPath;
      if (patch.pythonBin !== undefined) draftPython = patch.pythonBin;
      if (patch.agyBin !== undefined) draftAgy = patch.agyBin;
      if (patch.agentProvider !== undefined) draftProvider = normalizeProvider(patch.agentProvider);
      if (patch.customAgentArgs !== undefined) draftCustomArgs = patch.customAgentArgs;
      if (patch.agyTransport !== undefined) draftTransport = patch.agyTransport;
      if (patch.agySandbox !== undefined) draftSandbox = patch.agySandbox;
      if (patch.agyAgent !== undefined) draftAgyAgent = patch.agyAgent;
      if (patch.defaultAutoApprove !== undefined) draftDefaultAutoApprove = patch.defaultAutoApprove;
      if (patch.defaultModel !== undefined) draftDefaultModel = patch.defaultModel;
      if (patch.defaultEffort !== undefined) draftDefaultEffort = patch.defaultEffort;
    }

    const isBulk = Boolean(opts?.applyAutoApproveToAllTasks);
    if (isBulk) bulkApplying = true;
    else saving = true;

    try {
      const res = await api<{
        ok: boolean;
        effectiveDefaultRepo: string;
        detectedAgents?: DetectedAgent[];
        activeAgent?: ActiveAgent | null;
        updatedTasksCount?: number;
      }>('/api/settings', {
        method: 'POST',
        body: {
          defaultRepoPath: draftRepo.trim(),
          agyBin: draftAgy.trim(),
          pythonBin: draftPython.trim(),
          agentProvider: draftProvider,
          customAgentArgs: draftCustomArgs.trim(),
          agyTransport: draftTransport,
          agySandbox: draftSandbox,
          agyAgent: draftAgyAgent.trim(),
          defaultAutoApprove: draftDefaultAutoApprove,
          defaultModel: draftDefaultModel.trim(),
          defaultEffort: draftDefaultEffort.trim(),
          applyAutoApproveToAllTasks: isBulk,
        },
      });
      ui.appInfo = { ...(await getAppInfo()), defaultRepoPath: res.effectiveDefaultRepo };
      if (res.detectedAgents) detectedAgents = res.detectedAgents;
      if (res.activeAgent !== undefined) {
        activeAgent = res.activeAgent;
        ui.activeAgentProvider = res.activeAgent?.provider ?? '';
      }
      if (isBulk) {
        const listRes = await api<{ ok: boolean; tasks: Task[] }>('/api/tasks').catch(() => null);
        if (listRes?.tasks) {
          for (const t of listRes.tasks) tasks.upsert(t);
        }
        const n = res.updatedTasksCount ?? 0;
        toasts.success(
          n > 0
            ? `Đã đồng bộ "${draftDefaultAutoApprove ? 'Auto' : 'Hỏi duyệt'}" cho ${n} Feature!`
            : 'Tất cả Feature hiện có đã đồng bộ chính sách này.',
          { category: 'antigravity', title: 'Đồng bộ quyền' },
        );
      } else if (opts?.toastMessage) {
        toasts.success(opts.toastMessage, { category: 'system' });
      }
      triggerSavedBadge();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    } finally {
      saving = false;
      bulkApplying = false;
    }
  }

  async function toggleMcpServer(name: string, nextEnable: boolean): Promise<void> {
    togglingExt = `mcp:${name}`;
    try {
      await api('/api/agy/mcp/toggle', { method: 'POST', body: { name, enable: nextEnable } });
      triggerSavedBadge();
      await loadExtensionsAndRemote();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'MCP Server' });
    } finally {
      togglingExt = null;
    }
  }

  async function toggleAgyPlugin(name: string, nextEnable: boolean): Promise<void> {
    togglingExt = `plugin:${name}`;
    try {
      await api('/api/agy/plugins/toggle', { method: 'POST', body: { name, enable: nextEnable } });
      triggerSavedBadge();
      await loadExtensionsAndRemote();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Plugin' });
    } finally {
      togglingExt = null;
    }
  }

  async function launchAgyLogin(): Promise<void> {
    if (loginBusy) return;
    loginBusy = true;
    try {
      const res = await api<{ ok: boolean; message?: string }>('/api/agy/login', { method: 'POST' });
      toasts.success(res.message || 'Đã mở Terminal chạy `agy acp --login`.', { title: 'Đăng nhập Antigravity' });
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Đăng nhập thất bại' });
    } finally {
      loginBusy = false;
    }
  }

  async function toggleRemoteControl(): Promise<void> {
    if (remoteBusy) return;
    remoteBusy = true;
    const action = remoteStatus?.running ? 'stop' : 'start';
    try {
      const res = await api<AgyRemoteControlStatus>('/api/agy/remote-control', {
        method: 'POST',
        body: { action },
      });
      remoteStatus = res;
      triggerSavedBadge();
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Remote Control' });
    } finally {
      remoteBusy = false;
    }
  }

  $effect(() => {
    if (ui.settingsOpen) {
      activeSection = ui.settingsSection;
      searchQuery = '';
      void loadSettingsAndEnv();
    }
  });

  function selectSection(id: SettingsSectionId): void {
    searchQuery = '';
    activeSection = id;
  }

  async function browseTaskRepo(): Promise<void> {
    if (!activeTask) return;
    const picked = await pickDirectory(activeTask.repoPath || draftRepo || undefined);
    if (picked && picked !== activeTask.repoPath) {
      await tasks.savePatch({ repoPath: picked });
      triggerSavedBadge();
    }
  }

  async function browseDefaultRepo(): Promise<void> {
    const picked = await pickDirectory(draftRepo || undefined);
    if (picked) {
      await persistSettings({ defaultRepoPath: picked });
    }
  }

  async function selectDetectedAgent(prov: string): Promise<void> {
    await persistSettings({ agentProvider: normalizeProvider(prov) });
  }

  async function openFolder(target: 'tasksDir' | 'defaultRepo' | 'figmaPlugin'): Promise<void> {
    try {
      await api('/api/open-system-path', { method: 'POST', body: { target } });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    }
  }

  async function copyFigmaManifestPath(): Promise<void> {
    const p = ui.appInfo.figmaPluginManifestPath;
    if (!p) return;
    try {
      await copyText(p);
      toasts.success('Đã copy đường dẫn manifest.json của Figma Plugin', { category: 'system' });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    }
  }

  function featureOverrideModelLabel(): string {
    if (!activeTask) return '';
    if (activeTask.model?.trim()) return activeTask.model.trim();
    if (draftDefaultModel.trim()) return `Theo mặc định (${draftDefaultModel.trim()})`;
    return 'Theo mặc định Antigravity';
  }
</script>

<!-- Antigravity 2.0-style Two-Column Settings Dialog -->
<Dialog
  open={ui.settingsOpen}
  onclose={() => (ui.settingsOpen = false)}
  label="Cài đặt Kounter"
  class="flex h-[650px] max-h-[88vh] w-[880px] max-w-[94vw] overflow-hidden"
>
  <!-- Left Grouped Navigation Rail + Live Search -->
  <nav aria-label="Danh mục cài đặt" class="flex w-[224px] shrink-0 flex-col justify-between border-r border-line bg-bg p-3">
    <div class="flex flex-col gap-3">
      <div class="px-1 pt-0.5">
        <div class="mb-2 flex items-center justify-between px-1">
          <span class="font-title text-[15px] text-fg-strong">Settings</span>
          <Kbd>{modKey},</Kbd>
        </div>

        <!-- Instant Settings Search -->
        <div class="relative flex items-center">
          <Search size={12.5} class="pointer-events-none absolute left-2.5 text-muted" aria-hidden="true" />
          <input
            type="text"
            bind:value={searchQuery}
            placeholder="Tìm cài đặt…"
            aria-label="Tìm cài đặt"
            onkeydown={(e) => {
              if (e.key === 'Escape' && searchQuery) {
                e.stopPropagation();
                searchQuery = '';
              }
            }}
            class="h-7.5 w-full rounded-md border border-line bg-surface pr-7 pl-7.5 text-[11.5px] text-fg-strong placeholder:text-muted focus:border-line-strong focus:outline-none"
          />
          {#if searchQuery}
            <button
              type="button"
              onclick={() => (searchQuery = '')}
              aria-label="Xoá từ khoá tìm kiếm"
              class="absolute right-1.5 flex size-5 items-center justify-center rounded text-muted hover:text-fg-strong"
            >
              <X size={11} />
            </button>
          {/if}
        </div>
      </div>

      <!-- Group 1: Antigravity -->
      <div class="flex flex-col gap-0.5">
        <div class="px-2 pb-1 text-[10px] font-medium tracking-wider text-muted uppercase">
          Antigravity
        </div>
        {#each ANTIGRAVITY_SECTIONS as sec (sec.id)}
          {@const Icon = sec.icon}
          {@const active = !isSearching && activeSection === sec.id}
          <button
            type="button"
            onclick={() => selectSection(sec.id)}
            class={cx(
              'flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[12px] transition-colors',
              active
                ? 'bg-surface-2 font-medium text-fg-strong'
                : 'text-muted hover:bg-surface-2/60 hover:text-fg-strong',
            )}
          >
            <Icon size={13.5} class="shrink-0 opacity-85" />
            <span class="flex-1 truncate">{sec.label}</span>
          </button>
        {/each}
      </div>

      <!-- Group 2: Workspace & App -->
      <div class="flex flex-col gap-0.5">
        <div class="px-2 pb-1 text-[10px] font-medium tracking-wider text-muted uppercase">
          Không gian làm việc
        </div>
        {#each WORKSPACE_SECTIONS as sec (sec.id)}
          {@const Icon = sec.icon}
          {@const active = !isSearching && activeSection === sec.id}
          <button
            type="button"
            onclick={() => selectSection(sec.id)}
            class={cx(
              'flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[12px] transition-colors',
              active
                ? 'bg-surface-2 font-medium text-fg-strong'
                : 'text-muted hover:bg-surface-2/60 hover:text-fg-strong',
            )}
          >
            <Icon size={13.5} class="shrink-0 opacity-85" />
            <span class="flex-1 truncate">{sec.label}</span>
            {#if sec.id === 'environment' && (ui.envCheck?.missingCount ?? 0) > 0}
              <span class="size-1.5 rounded-full bg-warning"></span>
            {/if}
          </button>
        {/each}
      </div>
    </div>

    <div class="border-t border-line px-2 pt-2.5 text-[10.5px] text-muted">
      <div>{isTauri ? 'Rust / Tauri' : 'Web Bridge'}</div>
      <div class="opacity-70">Kounter v{ui.appInfo.version || '2.2.0'}</div>
    </div>
  </nav>

  <!-- Right Scrolling Content Column -->
  <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-surface">
    <header class="flex h-13 shrink-0 items-center justify-between gap-3 border-b border-line px-6">
      <div class="min-w-0">
        <h2 class="font-title truncate text-[16px] text-fg-strong">
          {isSearching ? `Kết quả tìm kiếm (${searchResults.length})` : currentSectionMeta.label}
        </h2>
        <p class="truncate text-[11px] text-muted">
          {isSearching ? `Đang lọc theo "${searchQuery.trim()}"` : currentSectionMeta.subtitle}
        </p>
      </div>

      <div class="flex shrink-0 items-center gap-2.5">
        {#if saving || bulkApplying}
          <span class="font-mono text-[11px] text-muted">Đang lưu…</span>
        {:else if savedFlash}
          <span class="inline-flex items-center gap-1 rounded-[4px] border border-success/40 bg-success-soft/60 px-2 py-0.5 font-mono text-[10.5px] text-success">
            <Check size={11} />
            Đã lưu
          </span>
        {:else}
          <span class="hidden font-mono text-[10.5px] text-muted sm:inline">Tự động lưu</span>
        {/if}

        <button
          type="button"
          aria-label="Đóng"
          class="flex size-7 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
          onclick={() => (ui.settingsOpen = false)}
        >
          <X size={14} />
        </button>
      </div>
    </header>

    <div class="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-6">
      {#if isSearching}
        {#if searchResults.length === 0}
          <div class="rounded-md border border-line bg-bg px-4 py-8 text-center text-[12.5px] text-muted">
            Không tìm thấy cài đặt nào khớp "<strong class="text-fg-strong">{searchQuery.trim()}</strong>". Thử từ khóa khác (VD: <code class="font-mono">model</code>, <code class="font-mono">quyen</code>, <code class="font-mono">mcp</code>, <code class="font-mono">repo</code>).
          </div>
        {:else}
          <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
            {#each searchResults as item (item.id)}
              <button
                type="button"
                onclick={() => selectSection(item.section)}
                class="flex items-start justify-between gap-3 px-4 py-3 text-left transition-colors hover:bg-surface-2/60"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-[12.5px] font-medium text-fg-strong">{item.title}</span>
                    <Badge tone="neutral">{item.sectionLabel}</Badge>
                  </div>
                  <p class="mt-0.5 text-[11.5px] text-muted">{item.description}</p>
                </div>
                <ArrowUpRight size={14} class="mt-1 shrink-0 text-muted" />
              </button>
            {/each}
          </div>
        {/if}

      {:else if activeSection === 'agent'}
        <!-- 1. Account, Quota & Remote Control -->
        <section class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <span class="text-[11px] font-medium tracking-wider text-muted uppercase">Tài khoản &amp; Antigravity Harness</span>
              {#if agyCaps?.installed}
                <Badge tone="success">
                  v{agyCaps.version || '—'}{agyCaps.acpSupported ? ' · ACP v1' : ''}
                </Badge>
              {:else}
                <Badge tone="warning">Chưa thấy `agy`</Badge>
              {/if}
            </div>
            <div class="flex items-center gap-1.5">
              <Button
                size="xs"
                variant="outline"
                icon={LogIn}
                loading={loginBusy}
                onclick={launchAgyLogin}
                title="Mở Terminal chạy `agy acp --login` để đăng nhập tài khoản Google"
              >
                Đăng nhập agy
              </Button>
              <Button
                size="xs"
                variant="ghost"
                icon={RefreshCw}
                loading={agent.loadingCapabilities}
                onclick={() => void agent.loadCapabilities(true)}
              >
                Làm mới
              </Button>
            </div>
          </div>

          {#if (agyCaps?.quota?.length ?? 0) > 0}
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {#each agyCaps?.quota ?? [] as q (`${q.group}-${q.windowLabel}`)}
                <div class="flex flex-col gap-1 rounded-[5px] border border-line bg-surface/50 px-3 py-2">
                  <div class="flex items-center justify-between gap-2 text-[11px]">
                    <span class="truncate font-medium text-fg-strong">{q.group} · {q.window === '5h' ? '5 giờ' : 'Tuần'}</span>
                    <span class="shrink-0 font-mono text-fg-strong tabular-nums">{q.remainingPct}%</span>
                  </div>
                  <div class="h-1.5 w-full overflow-hidden rounded-full bg-bg">
                    <div
                      class={cx('h-full rounded-full', quotaBarColor(q.remainingPct))}
                      style={`width: ${Math.max(0, Math.min(100, q.remainingPct))}%;`}
                    ></div>
                  </div>
                  {#if q.resetAt}
                    <span class="font-mono text-[10px] text-muted">Reset: {q.resetAt}</span>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}

          <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line/70 pt-2.5 text-[11.5px]">
            <div class="flex items-center gap-2">
              <Radio size={13} class={remoteStatus?.running ? 'text-success' : 'text-muted'} />
              <span class="font-medium text-fg-strong">Remote Control</span>
              <span class="font-mono text-[10.5px] text-muted">
                {remoteStatus?.running
                  ? `Đang bật${remoteStatus.instanceName ? ` · ${remoteStatus.instanceName}` : ''}`
                  : 'Đang tắt'}
              </span>
            </div>
            <div class="flex items-center gap-1.5">
              {#if remoteStatus?.url}
                <Button size="xs" variant="ghost" onclick={() => void openExternal(remoteStatus?.url || '')}>
                  Mở URL
                </Button>
              {/if}
              <Button
                size="xs"
                variant={remoteStatus?.running ? 'danger' : 'outline'}
                loading={remoteBusy}
                onclick={toggleRemoteControl}
              >
                {remoteStatus?.running ? 'Tắt Remote' : 'Bật Remote'}
              </Button>
            </div>
          </div>
        </section>

        <!-- 2. Global Default Model / Effort / Transport / Agent -->
        <section class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
          <div class="flex items-center justify-between gap-2">
            <span class="text-[11px] font-medium tracking-wider text-muted uppercase">Cấu hình mặc định toàn cục</span>
            <span class="text-[10.5px] text-muted">Áp dụng cho Feature mới &amp; làm fallback</span>
          </div>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-[minmax(0,1fr)_190px]">
            <Field label="Model mặc định">
              {#if (agyCaps?.baseModels?.length ?? 0) > 0 && (draftProvider === 'auto' || draftProvider === 'agy')}
                <Select
                  inputSize="sm"
                  class="w-full"
                  ariaLabel="Model mặc định toàn cục"
                  options={modelSelectOptions}
                  value={draftDefaultModel}
                  onvaluechange={(val) => void persistSettings({ defaultModel: val })}
                />
              {:else}
                <Input
                  inputSize="sm"
                  bind:value={draftDefaultModel}
                  placeholder="Mặc định của Antigravity"
                  onblur={() => void persistSettings()}
                />
              {/if}
            </Field>

            <Field label="Mức suy luận mặc định">
              <Select
                inputSize="sm"
                class="w-full"
                ariaLabel="Mức suy luận mặc định"
                options={GLOBAL_EFFORT_OPTIONS}
                value={draftDefaultEffort}
                onvaluechange={(val) => void persistSettings({ defaultEffort: val })}
              />
            </Field>
          </div>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <Field label="Giao thức kết nối (`agy`)">
              <Select
                inputSize="sm"
                class="w-full"
                ariaLabel="Giao thức Antigravity"
                options={TRANSPORT_OPTIONS}
                value={draftTransport}
                onvaluechange={(val) => void persistSettings({ agyTransport: val === 'headless' ? 'headless' : 'acp' })}
              />
            </Field>

            <Field label="Custom Agent (--agent)">
              <Select
                inputSize="sm"
                class="w-full"
                ariaLabel="Custom Agent cho phiên ACP"
                options={customAgentOptions}
                value={draftAgyAgent}
                onvaluechange={(val) => void persistSettings({ agyAgent: val })}
              />
            </Field>
          </div>
        </section>

        <!-- 3. Per-Feature Override -->
        {#if activeTask}
          <section class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="text-[11px] font-medium tracking-wider text-muted uppercase">
                  Riêng Feature đang mở · {activeTask.title || 'Untitled'}
                </span>
                {#if activeTask.model?.trim()}
                  <Badge tone="neutral">Đang ghi đè</Badge>
                {/if}
              </div>
              {#if activeTask.model?.trim()}
                <button
                  type="button"
                  onclick={() => {
                    void tasks.savePatch({ model: '' });
                    triggerSavedBadge();
                  }}
                  class="text-[11px] text-muted underline-offset-2 hover:text-fg-strong hover:underline"
                >
                  Đặt về mặc định
                </button>
              {/if}
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-[minmax(0,1fr)_190px]">
              <Field label={`Model cho Feature (${featureOverrideModelLabel()})`}>
                {#if (agyCaps?.baseModels?.length ?? 0) > 0 && (draftProvider === 'auto' || draftProvider === 'agy')}
                  <Select
                    inputSize="sm"
                    class="w-full"
                    ariaLabel="Model riêng cho Feature"
                    options={modelSelectOptions}
                    value={activeTask.model || ''}
                    onvaluechange={(val) => {
                      void tasks.savePatch({ model: val });
                      triggerSavedBadge();
                    }}
                  />
                {:else}
                  <Input
                    inputSize="sm"
                    value={activeTask.model}
                    placeholder="Theo mặc định"
                    onchange={(e) => {
                      void tasks.savePatch({ model: e.currentTarget.value.trim() });
                      triggerSavedBadge();
                    }}
                  />
                {/if}
              </Field>

              <Field label="Mức suy luận Feature">
                <Select
                  inputSize="sm"
                  class="w-full"
                  ariaLabel="Effort Feature"
                  options={EFFORT_OPTIONS}
                  value={activeTask.effort || 'high'}
                  onvaluechange={(val) => {
                    void tasks.savePatch({ effort: val });
                    triggerSavedBadge();
                  }}
                />
              </Field>
            </div>
          </section>
        {/if}

      {:else if activeSection === 'permissions'}
        <!-- 1. Antigravity Tool Execution Policy Cards -->
        <section class="flex flex-col gap-3">
          <div>
            <p class="text-[11px] font-medium tracking-wider text-muted uppercase">
              Tool Execution Policy (Mặc định toàn cục)
            </p>
            <p class="mt-0.5 text-[12px] text-muted">
              Quyết định cách Antigravity tự chạy hay hỏi duyệt khi sửa file, chạy terminal và gọi công cụ MCP.
            </p>
          </div>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <button
              type="button"
              onclick={() => void persistSettings({ defaultAutoApprove: true })}
              class={cx(
                'flex flex-col gap-2 rounded-lg border p-3.5 text-left transition-colors',
                draftDefaultAutoApprove
                  ? 'border-success/70 bg-success-soft/25'
                  : 'border-line bg-bg hover:border-line-strong',
              )}
            >
              <div class="flex items-center justify-between gap-2">
                <span class="inline-flex items-center gap-1.5 text-[12.5px] font-semibold text-fg-strong">
                  <ShieldCheck size={14} class={draftDefaultAutoApprove ? 'text-success' : 'text-muted'} />
                  Tự động duyệt (Always Proceed)
                </span>
                {#if draftDefaultAutoApprove}
                  <Badge tone="success">Đang chọn</Badge>
                {/if}
              </div>
              <p class="text-[11.5px] leading-relaxed text-muted">
                Tự động duyệt sửa file, chạy lệnh terminal và gọi MCP server (kể cả <code class="font-mono">agy-fast</code>) không cần bấm Accept thủ công.
              </p>
            </button>

            <button
              type="button"
              onclick={() => void persistSettings({ defaultAutoApprove: false })}
              class={cx(
                'flex flex-col gap-2 rounded-lg border p-3.5 text-left transition-colors',
                !draftDefaultAutoApprove
                  ? 'border-warning/70 bg-warning-soft/25'
                  : 'border-line bg-bg hover:border-line-strong',
              )}
            >
              <div class="flex items-center justify-between gap-2">
                <span class="inline-flex items-center gap-1.5 text-[12.5px] font-semibold text-fg-strong">
                  <AlertTriangle size={14} class={!draftDefaultAutoApprove ? 'text-warning' : 'text-muted'} />
                  Hỏi duyệt trước (Request Review)
                </span>
                {#if !draftDefaultAutoApprove}
                  <Badge tone="warning">Đang chọn</Badge>
                {/if}
              </div>
              <p class="text-[11.5px] leading-relaxed text-muted">
                Dừng lại và hiện thẻ xác nhận trong Antigravity Chat để bạn duyệt từng thao tác sửa code, lệnh shell hoặc MCP.
              </p>
            </button>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-bg px-3.5 py-2.5">
            <span class="text-[11.5px] text-muted">
              Mọi Feature tạo mới sẽ tự nhận chính sách <strong class="text-fg-strong">{draftDefaultAutoApprove ? 'Always Proceed (Auto)' : 'Request Review'}</strong>. Muốn cập nhật cả các Feature cũ?
            </span>
            <Button
              size="xs"
              variant="secondary"
              loading={bulkApplying}
              onclick={() => void persistSettings(undefined, { applyAutoApproveToAllTasks: true })}
            >
              Áp dụng cho tất cả Feature hiện có
            </Button>
          </div>
        </section>

        <!-- 2. Per-Feature Override -->
        {#if activeTask}
          <section class="flex flex-col gap-2.5 rounded-md border border-line bg-bg p-4">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-medium tracking-wider text-muted uppercase">
                Ghi đè riêng · {activeTask.title || 'Feature đang mở'}
              </span>
              <Badge tone={activeTask.autoApprove ? 'success' : 'warning'}>
                {activeTask.autoApprove ? 'Auto' : 'Đang hỏi duyệt'}
              </Badge>
            </div>
            <Toggle
              checked={!!activeTask.autoApprove}
              label="Tự động duyệt quyền cho Feature này"
              description="Đồng bộ trực tiếp với nút khiên trên thanh tiêu đề Antigravity Chat và phiên ACP đang chạy"
              onchange={(v) => {
                void tasks.savePatch({ autoApprove: v });
                triggerSavedBadge();
              }}
            />
          </section>
        {/if}

        <!-- 3. Terminal Sandbox -->
        <section class="flex flex-col gap-2 rounded-md border border-line bg-bg p-4">
          <div class="flex items-center gap-2 text-[11px] font-medium tracking-wider text-muted uppercase">
            <Terminal size={12.5} />
            <span>Bảo mật &amp; Cô lập (Sandbox)</span>
          </div>
          <Toggle
            checked={draftSandbox}
            label="Chạy Terminal Sandbox (--sandbox)"
            description="Cô lập các lệnh shell của Agent trong sandbox hệ điều hành (rất nên bật khi dùng Always Proceed / Auto)"
            onchange={(v) => void persistSettings({ agySandbox: v })}
          />
        </section>

      {:else if activeSection === 'extensions'}
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="relative min-w-[200px] flex-1">
            <Search size={12.5} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted" aria-hidden="true" />
            <input
              type="text"
              bind:value={extFilter}
              placeholder="Lọc MCP Server hoặc Plugin…"
              aria-label="Lọc MCP Server hoặc Plugin"
              class="h-8 w-full rounded-md border border-line bg-bg pr-3 pl-7.5 text-[12px] text-fg-strong placeholder:text-muted focus:border-line-strong focus:outline-none"
            />
          </div>
          <Button size="xs" variant="outline" icon={RefreshCw} loading={loadingExtensions} onclick={loadExtensionsAndRemote}>
            Làm mới
          </Button>
        </div>

        <!-- MCP Servers -->
        <div class="flex flex-col gap-2">
          <span class="inline-flex items-center gap-1.5 font-mono text-[11px] font-medium text-muted">
            <Server size={12} /> MCP Servers ({filteredMcpServers.length})
          </span>
          {#if filteredMcpServers.length === 0}
            <div class="rounded-md border border-line bg-bg px-3.5 py-3 text-[12px] text-muted">
              {(extensionsData?.mcpServers?.length ?? 0) === 0
                ? 'Chưa có MCP server độc lập nào trong `agy mcp list`.'
                : 'Không có MCP server nào khớp từ khóa lọc.'}
            </div>
          {:else}
            <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
              {#each filteredMcpServers as srv (srv.name)}
                <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
                  <div class="min-w-0 flex-1">
                    <div class="flex items-center gap-2">
                      <span class="font-mono text-[12px] font-semibold text-fg-strong">{srv.name}</span>
                      <Badge tone={srv.enabled ? 'success' : 'neutral'}>{srv.type}</Badge>
                    </div>
                    {#if srv.target}
                      <p class="mt-0.5 truncate font-mono text-[10.5px] text-muted" title={srv.target}>{srv.target}</p>
                    {/if}
                  </div>
                  <div class="shrink-0">
                    <Toggle
                      checked={srv.enabled}
                      disabled={togglingExt === `mcp:${srv.name}`}
                      label={srv.enabled ? 'Đang bật' : 'Đang tắt'}
                      onchange={(nextVal) => void toggleMcpServer(srv.name, nextVal)}
                    />
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        <!-- Plugins -->
        <div class="flex flex-col gap-2">
          <span class="inline-flex items-center gap-1.5 font-mono text-[11px] font-medium text-muted">
            <Blocks size={12} /> Plugins ({filteredPlugins.length})
          </span>
          {#if filteredPlugins.length === 0}
            <div class="rounded-md border border-line bg-bg px-3.5 py-3 text-[12px] text-muted">
              {(extensionsData?.plugins?.length ?? 0) === 0
                ? 'Chưa cài plugin nào trong `agy plugins list`.'
                : 'Không có Plugin nào khớp từ khóa lọc.'}
            </div>
          {:else}
            <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
              {#each filteredPlugins as pl (pl.name)}
                <div class="flex items-start justify-between gap-3 px-3.5 py-2.5">
                  <div class="min-w-0 flex-1">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="font-mono text-[12px] font-semibold text-fg-strong">{pl.name}</span>
                      {#if pl.version}
                        <span class="font-mono text-[10px] text-muted">v{pl.version}</span>
                      {/if}
                      <Badge tone={pl.enabled ? 'success' : 'neutral'}>{pl.enabled ? 'Đang bật' : 'Đang tắt'}</Badge>
                    </div>
                    <div class="mt-1 flex flex-wrap gap-2 font-mono text-[10px] text-muted">
                      {#if (pl.skills?.length ?? 0) > 0}<span>{pl.skills?.length} skills</span>{/if}
                      {#if (pl.mcpServers?.length ?? 0) > 0}<span>{pl.mcpServers?.length} MCP</span>{/if}
                      {#if (pl.agents?.length ?? 0) > 0}<span>{pl.agents?.length} agents</span>{/if}
                      {#if (pl.rules?.length ?? 0) > 0}<span>{pl.rules?.length} rules</span>{/if}
                      {#if (pl.hooks?.length ?? 0) > 0}<span>{pl.hooks?.length} hooks</span>{/if}
                    </div>
                  </div>
                  <div class="shrink-0">
                    <Toggle
                      checked={pl.enabled}
                      disabled={togglingExt === `plugin:${pl.name}`}
                      label={pl.enabled ? 'Đang bật' : 'Đang tắt'}
                      onchange={(nextVal) => void toggleAgyPlugin(pl.name, nextVal)}
                    />
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>

      {:else if activeSection === 'workspace'}
        {#if activeTask}
          <section class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
            <span class="text-[11px] font-medium tracking-wider text-muted uppercase">
              Repo của Feature đang mở · {activeTask.title || 'Untitled'}
            </span>
            <Field label="Repo đích">
              {#snippet actions()}
                {#if hasNativeDialogs}
                  <Button size="xs" variant="outline" icon={FolderOpen} onclick={browseTaskRepo}>Chọn…</Button>
                {/if}
              {/snippet}
              <Input
                mono
                inputSize="sm"
                value={activeTask.repoPath}
                placeholder="/đường/dẫn/tới/repo"
                onchange={(e) => {
                  void tasks.savePatch({ repoPath: e.currentTarget.value.trim() });
                  triggerSavedBadge();
                }}
              />
            </Field>
          </section>
        {/if}

        <section class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
          <span class="text-[11px] font-medium tracking-wider text-muted uppercase">Workspace mặc định &amp; Git</span>
          <Field label="Thư mục Repo mặc định">
            {#snippet actions()}
              {#if hasNativeDialogs}
                <Button size="xs" variant="outline" icon={FolderOpen} onclick={browseDefaultRepo}>Chọn Repo…</Button>
              {/if}
              {#if draftRepo.trim()}
                <Button size="xs" variant="ghost" onclick={() => void openFolder('defaultRepo')}>Mở Finder</Button>
              {/if}
            {/snippet}
            <Input
              mono
              inputSize="sm"
              bind:value={draftRepo}
              placeholder="VD: /Users/<ten>/projects/viettel-oa-frontend"
              onblur={() => void persistSettings()}
              onkeydown={(e) => {
                if (e.key === 'Enter') void persistSettings();
              }}
            />
          </Field>

          <div class="border-t border-line/70 pt-2.5">
            <Toggle
              checked={gitStore.autoSwitchFeature}
              label="Tự chuyển Feature theo nhánh Git"
              description="Khi đổi sang nhánh Git đã có Feature gắn sẵn, tự động mở Feature đó thay vì chỉ hiện gợi ý"
              onchange={(v) => {
                gitStore.setAutoSwitchFeature(v);
                triggerSavedBadge();
              }}
            />
          </div>
        </section>

        <section class="flex flex-col gap-2.5 rounded-md border border-line bg-bg p-4 text-[11.5px] text-muted">
          <span class="text-[11px] font-medium tracking-wider uppercase">Thư mục dữ liệu &amp; Figma Plugin</span>
          <div class="flex items-center justify-between gap-2">
            <span class="truncate" title={ui.appInfo.tasksDir}>Tasks: {ui.appInfo.tasksDir || '—'}</span>
            <Button size="xs" variant="outline" icon={FolderOpen} onclick={() => void openFolder('tasksDir')}>
              Mở Tasks
            </Button>
          </div>
          <div class="flex items-center justify-between gap-2">
            <span class="min-w-0 flex-1 truncate" title={ui.appInfo.figmaPluginManifestPath}>
              Figma Plugin: {ui.appInfo.figmaPluginManifestPath || '—'}
            </span>
            <div class="flex shrink-0 items-center gap-1.5">
              {#if ui.appInfo.figmaPluginManifestPath}
                <Button size="xs" variant="ghost" icon={ClipboardCopy} onclick={() => void copyFigmaManifestPath()}>
                  Copy path
                </Button>
              {/if}
              <Button size="xs" variant="outline" icon={FolderOpen} onclick={() => void openFolder('figmaPlugin')}>
                manifest.json
              </Button>
            </div>
          </div>
        </section>

        <!-- Advanced CLI Overrides (cleanly tucked inside collapsible details) -->
        <details class="rounded-md border border-line bg-bg p-4">
          <summary class="flex cursor-pointer list-none items-center justify-between text-[12px] font-medium text-fg-strong select-none">
            <span>Cấu hình Agent CLI nâng cao</span>
            <Badge tone={activeAgent ? 'success' : 'neutral'}>
              {activeAgent ? `Đang nối: ${activeAgent.provider}` : 'Copy Context'}
            </Badge>
          </summary>

          <div class="mt-3 flex flex-col gap-3 border-t border-line/70 pt-3">
            <Field label="Provider CLI thực thi">
              <Select
                inputSize="sm"
                class="w-full"
                ariaLabel="CLI thực thi khi chạy trực tiếp từ Kounter"
                options={PROVIDER_OPTIONS}
                value={draftProvider}
                onvaluechange={(val) => void persistSettings({ agentProvider: normalizeProvider(val) })}
              />
            </Field>

            {#if detectedAgents.length > 0}
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[11px] text-muted">Phát hiện trên máy:</span>
                {#each detectedAgents as ag (ag.provider)}
                  {@const isPicked =
                    draftProvider === ag.provider ||
                    (draftProvider === 'auto' && activeAgent?.provider === ag.provider)}
                  <button
                    type="button"
                    title={ag.bin}
                    onclick={() => void selectDetectedAgent(ag.provider)}
                    class={cx(
                      'inline-flex h-6 items-center gap-1 rounded-[4px] border px-2 text-[11px] transition-colors',
                      isPicked
                        ? 'border-fg/70 bg-surface-2 text-fg-strong'
                        : 'border-line bg-surface text-muted hover:text-fg-strong',
                    )}
                  >
                    <CheckCircle2 size={10} />
                    {ag.provider}
                  </button>
                {/each}
              </div>
            {/if}

            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <Field label="Đường dẫn Agent CLI (tùy chọn)">
                <Input
                  mono
                  inputSize="sm"
                  bind:value={draftAgy}
                  placeholder={draftProvider === 'custom' ? '/usr/local/bin/my-agent' : 'Tự động dò trong PATH'}
                  onblur={() => void persistSettings()}
                />
              </Field>
              <Field label="Đường dẫn Python TLGP (tùy chọn)">
                <Input
                  mono
                  inputSize="sm"
                  bind:value={draftPython}
                  placeholder="Tự động dò python3 + docx/PIL"
                  onblur={() => void persistSettings()}
                />
              </Field>
            </div>

            {#if draftProvider === 'custom'}
              <Field label={'Mẫu tham số CLI tùy chỉnh ({prompt}, {repo}, {taskDir}, {mode})'}>
                <Input
                  mono
                  inputSize="sm"
                  bind:value={draftCustomArgs}
                  placeholder={'VD: --cwd "{repo}" -p "{prompt}"'}
                  onblur={() => void persistSettings()}
                />
              </Field>
            {/if}
          </div>
        </details>

      {:else if activeSection === 'appearance'}
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap items-end justify-between gap-2">
            <div>
              <p class="text-[11px] tracking-widest text-muted uppercase">Theme</p>
              <p class="font-prose mt-0.5 text-[13.5px] text-muted">
                {THEME_PRESETS.length} bộ giao diện tuyển chọn — áp dụng trực tiếp trên toàn bộ Kounter.
              </p>
            </div>
            <div class="flex items-center gap-1.5 text-[10.5px]">
              <button
                type="button"
                onclick={() => (themeFilter = 'all')}
                class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', themeFilterBtnClass(themeFilter === 'all'))}
              >
                Tất cả ({THEME_PRESETS.length})
              </button>
              <button
                type="button"
                onclick={() => (themeFilter = 'dark')}
                class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', themeFilterBtnClass(themeFilter === 'dark'))}
              >
                Dark ({darkThemeCount})
              </button>
              <button
                type="button"
                onclick={() => (themeFilter = 'light')}
                class={cx('rounded-[4px] border px-2 py-0.5 transition-colors', themeFilterBtnClass(themeFilter === 'light'))}
              >
                Light ({lightThemeCount})
              </button>
            </div>
          </div>

          <div class="grid grid-cols-2 gap-2 sm:grid-cols-3">
            {#each visibleThemes as p (p.id)}
              {@const active = ui.themePreset === p.id}
              <button
                type="button"
                title={p.tagline}
                onclick={() => ui.setThemePreset(p.id)}
                class={cx(
                  'flex flex-col gap-2 rounded-md border p-2.5 text-left transition-colors',
                  active
                    ? 'border-fg/80 bg-surface-2'
                    : 'border-line bg-bg hover:border-line-strong',
                )}
              >
                <div
                  class="flex h-7 w-full items-center justify-between rounded-[4px] border px-2"
                  style={`background:${p.colors.background}; border-color:${p.colors.border};`}
                >
                  <div class="flex items-center gap-1">
                    <span class="size-2 rounded-full" style={`background:${p.colors.text};`}></span>
                    <span class="size-2 rounded-full" style={`background:${p.colors.accent};`}></span>
                    <span class="size-2 rounded-full" style={`background:${p.colors.bold};`}></span>
                  </div>
                  {#if active}
                    <Check size={11} style={`color:${p.colors.text};`} strokeWidth={2.8} />
                  {/if}
                </div>
                <div class="flex items-center justify-between gap-1">
                  <span class="truncate text-[11.5px] font-medium text-fg-strong">{p.name}</span>
                  <span class="shrink-0 text-[9.5px] text-muted uppercase">{p.mode}</span>
                </div>
              </button>
            {/each}
          </div>

          <div class="mt-1 flex flex-col gap-2.5 rounded-md border border-line bg-bg p-3">
            <div class="flex items-center justify-between gap-2">
              <div>
                <span class="text-[12px] font-medium text-fg-strong">Custom Accent</span>
                <span class="ml-2 text-[11px] text-muted">
                  Phủ màu nhấn lên nút chính, toggle và mục đang chọn (giữ nguyên nền theme hiện tại)
                </span>
              </div>
              {#if ui.customAccentEnabled}
                <button
                  type="button"
                  onclick={() => ui.clearCustomAccent()}
                  class="inline-flex shrink-0 items-center gap-1 rounded-[4px] border border-line bg-surface px-2 py-0.5 text-[10.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                >
                  <RotateCcw size={10} /> Đặt lại
                </button>
              {/if}
            </div>

            <div class="flex flex-wrap items-center gap-2">
              {#each CURATED_ACCENT_SWATCHES as sw (sw.hex)}
                {@const isChosen = ui.customAccentEnabled && ui.customAccent.toLowerCase() === sw.hex}
                <button
                  type="button"
                  title={`${sw.name} (${sw.hex.toUpperCase()})`}
                  aria-label={`Chọn màu nhấn ${sw.name}`}
                  onclick={() => ui.setCustomAccent(sw.hex)}
                  class={cx(
                    'flex size-6 shrink-0 items-center justify-center rounded-full border transition-transform hover:scale-110',
                    isChosen ? 'border-fg-strong ring-2 ring-fg-strong/40' : 'border-line-strong/70',
                  )}
                  style={`background:${sw.hex};`}
                >
                  {#if isChosen}
                    <span class="size-2 rounded-full bg-bg"></span>
                  {/if}
                </button>
              {/each}

              <div class="ml-auto flex items-center gap-1.5 rounded-[5px] border border-line bg-surface px-2 py-1">
                <input
                  type="color"
                  value={ui.customAccent}
                  oninput={onSettingsAccentColor}
                  onchange={onSettingsAccentColor}
                  aria-label="Chọn màu accent tùy chỉnh"
                  class="size-5 shrink-0 cursor-pointer border-0 bg-transparent p-0"
                />
                <input
                  type="text"
                  maxlength={7}
                  value={customHexInput}
                  oninput={onSettingsAccentHex}
                  aria-label="Nhập mã màu hex"
                  class="w-[64px] bg-transparent font-mono text-[11px] text-fg-strong uppercase focus:outline-none"
                />
              </div>
            </div>
          </div>
        </div>

        <div class="flex flex-col gap-3 border-t border-line pt-5">
          <p class="text-[11px] tracking-widest text-muted uppercase">Typography &amp; Density</p>
          <div class="flex flex-col divide-y divide-line rounded-md border border-line bg-bg">
            <div class="p-3">
              <Toggle
                checked={ui.serifTitles}
                onchange={() => ui.toggleSerifTitles()}
                label="Feature names in serif"
                description="Hiển thị tên Feature và tiêu đề bằng phông chữ Serif cổ điển"
              />
            </div>
            <div class="p-3">
              <Toggle
                checked={ui.compactList}
                onchange={() => ui.toggleCompactList()}
                label="Compact sidebar list"
                description="Hiển thị danh sách Feature gọn hơn để thấy nhiều mục cùng lúc"
              />
            </div>
            <div class="p-3">
              <Toggle
                checked={ui.reduceMotion}
                onchange={() => ui.toggleReduceMotion()}
                label="Reduce motion"
                description="Tắt các hiệu ứng chuyển động chuyển tab và mở hộp thoại"
              />
            </div>
          </div>
        </div>

      {:else if activeSection === 'environment'}
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2">
            <span class="text-[11px] tracking-widest text-muted uppercase">System Diagnostics</span>
            {#if ui.envCheck}
              <Badge tone={ui.envCheck.missingCount > 0 ? 'warning' : 'success'}>
                {ui.envCheck.readyCount}/{ui.envCheck.totalCount} sẵn sàng
              </Badge>
            {/if}
          </div>
          <Button size="xs" variant="outline" icon={RefreshCw} loading={checkingEnv} onclick={loadSettingsAndEnv}>
            Kiểm tra lại
          </Button>
        </div>

        {#if ui.envCheck}
          <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
            {#each ui.envCheck.checks as chk (chk.id)}
              <div class="flex items-start gap-2.5 px-3.5 py-2.5 text-[11.5px]">
                <span class="mt-0.5 shrink-0">
                  {#if chk.status === 'ok'}
                    <CheckCircle2 size={14} class="text-success" />
                  {:else if chk.status === 'warn'}
                    <AlertTriangle size={14} class="text-warning" />
                  {:else}
                    <XCircle size={14} class="text-danger" />
                  {/if}
                </span>
                <div class="min-w-0 flex-1">
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-medium text-fg-strong">{chk.label}</span>
                    <span class="truncate text-[10.5px] text-muted" title={chk.detail}>{chk.detail}</span>
                  </div>
                  <div class="mt-0.5 flex items-start justify-between gap-2">
                    <p class="font-prose min-w-0 flex-1 text-[12.5px] text-muted">{chk.hint}</p>
                    {#if chk.fixCommand && chk.status !== 'ok'}
                      <button
                        type="button"
                        onclick={() => {
                          void copyText(chk.fixCommand || '');
                          toasts.success(`Đã copy lệnh: ${chk.fixCommand}`);
                        }}
                        title={chk.fixCommand}
                        class="inline-flex shrink-0 items-center gap-1 rounded-[4px] border border-line bg-surface px-2 py-0.5 text-[10.5px] font-medium text-fg-strong hover:border-line-strong hover:bg-surface-2"
                      >
                        <ClipboardCopy size={10.5} aria-hidden="true" />
                        Copy lệnh sửa
                      </button>
                    {/if}
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/if}

      {:else}
        <p class="font-prose text-[13.5px] text-muted">
          Các phím tắt toàn cục hoạt động ở mọi màn hình trong Kounter.
        </p>
        <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
          {#each shortcuts as s (s.label)}
            <div class="flex items-center justify-between gap-3 px-3.5 py-2.5 text-[12px]">
              <span class="text-fg">{s.label}</span>
              <span class="flex shrink-0 gap-1">{#each s.keys as k (k)}<Kbd>{k}</Kbd>{/each}</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</Dialog>
