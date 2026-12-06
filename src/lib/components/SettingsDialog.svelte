<script lang="ts">
  import {
    AlertTriangle,
    Bot,
    Blocks,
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
    Save,
    Server,
    X,
    XCircle,
  } from '@lucide/svelte';
  import { api, getAppInfo, isTauri } from '../api';
  import { copyText, hasNativeDialogs, openExternal, pickDirectory } from '../native';
  import { agent } from '../stores/agent.svelte';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { CURATED_ACCENT_SWATCHES, THEME_PRESETS, ui } from '../stores/ui.svelte';
  import type {
    ActiveAgent,
    AgentProvider,
    AgyExtensionsResponse,
    AgyRemoteControlStatus,
    AgyTransport,
    AppSettings,
    DetectedAgent,
    EnvCheckResponse,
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

  type SettingsSectionId = 'appearance' | 'workspace' | 'extensions' | 'environment' | 'keyboard';

  const SECTIONS: { id: SettingsSectionId; label: string; icon: typeof Palette }[] = [
    { id: 'appearance', label: 'Appearance', icon: Palette },
    { id: 'workspace', label: 'Workspace & CLI', icon: Bot },
    { id: 'extensions', label: 'Extensions & MCP', icon: Blocks },
    { id: 'environment', label: 'Environment', icon: Gauge },
    { id: 'keyboard', label: 'Keyboard', icon: Keyboard },
  ];

  const shortcuts = [
    { keys: [modKey, '1…6'], label: 'Chuyển nhanh Fix Bug / Nghiệp vụ / VDI / Figma / Live / TLGP' },
    { keys: [modKey, 'J'], label: 'Mở / đóng Antigravity Chat (Split Pane / Drawer)' },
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

  const EFFORT_OPTIONS = [
    { value: 'low', label: 'low' },
    { value: 'medium', label: 'medium' },
    { value: 'high', label: 'high' },
    { value: 'xhigh', label: 'xhigh' },
    { value: 'max', label: 'max' },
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
    return out;
  });

  let activeSection = $state<SettingsSectionId>('appearance');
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
  let detectedAgents = $state<DetectedAgent[]>([]);
  let activeAgent = $state<ActiveAgent | null>(null);
  let saving = $state(false);
  let checkingEnv = $state(false);
  let extensionsData = $state<AgyExtensionsResponse | null>(null);
  let loadingExtensions = $state(false);
  let togglingExt = $state<string | null>(null);
  let remoteStatus = $state<AgyRemoteControlStatus | null>(null);
  let remoteBusy = $state(false);
  let loginBusy = $state(false);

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
      detectedAgents = sRes.detectedAgents ?? [];
      activeAgent = sRes.activeAgent ?? null;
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

  async function toggleMcpServer(name: string, nextEnable: boolean): Promise<void> {
    togglingExt = `mcp:${name}`;
    try {
      await api('/api/agy/mcp/toggle', { method: 'POST', body: { name, enable: nextEnable } });
      toasts.success(`${nextEnable ? 'Đã bật' : 'Đã tắt'} MCP server "${name}"`);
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
      toasts.success(`${nextEnable ? 'Đã bật' : 'Đã tắt'} Plugin "${name}"`);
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
      toasts.success(
        action === 'start' ? 'Đã bật Antigravity Remote Control' : 'Đã tắt Antigravity Remote Control',
        { title: 'Remote Control' },
      );
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Remote Control' });
    } finally {
      remoteBusy = false;
    }
  }

  $effect(() => {
    if (ui.settingsOpen) {
      activeSection = ui.settingsSection;
      void loadSettingsAndEnv();
    }
  });

  async function browseTaskRepo(): Promise<void> {
    if (!activeTask) return;
    const picked = await pickDirectory(activeTask.repoPath || draftRepo || undefined);
    if (picked && picked !== activeTask.repoPath) {
      await tasks.savePatch({ repoPath: picked });
    }
  }

  async function browseDefaultRepo(): Promise<void> {
    const picked = await pickDirectory(draftRepo || undefined);
    if (picked) {
      draftRepo = picked;
      await saveSettings();
    }
  }

  async function selectDetectedAgent(prov: string): Promise<void> {
    draftProvider = normalizeProvider(prov);
    await saveSettings();
  }

  async function saveSettings(): Promise<void> {
    saving = true;
    try {
      const res = await api<{
        ok: boolean;
        effectiveDefaultRepo: string;
        detectedAgents?: DetectedAgent[];
        activeAgent?: ActiveAgent | null;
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
        },
      });
      ui.appInfo = { ...(await getAppInfo()), defaultRepoPath: res.effectiveDefaultRepo };
      if (res.detectedAgents) detectedAgents = res.detectedAgents;
      if (res.activeAgent !== undefined) activeAgent = res.activeAgent;
      ui.envCheck = await api<EnvCheckResponse>('/api/env-check');
      void agent.loadCapabilities(true);
      toasts.success('Đã lưu cài đặt Kounter', { category: 'system' });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    } finally {
      saving = false;
    }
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
</script>

<!-- LearnHarness Two-Column Settings Dialog (Left Mono Section Nav + Right Content Column) -->
<Dialog
  open={ui.settingsOpen}
  onclose={() => (ui.settingsOpen = false)}
  label="Cài đặt Kounter"
  class="flex h-[620px] max-h-[86vh] w-[820px] max-w-[94vw] overflow-hidden"
>
  <!-- Left Navigation Rail (LearnHarness settings-dialog pattern) -->
  <nav aria-label="Danh mục cài đặt" class="flex w-[196px] shrink-0 flex-col justify-between border-r border-line bg-bg p-3">
    <div class="flex flex-col gap-0.5">
      <div class="mb-2 px-2 py-1">
        <span class="font-title text-[15px] text-fg-strong">Settings</span>
      </div>
      {#each SECTIONS as sec (sec.id)}
        {@const Icon = sec.icon}
        {@const active = activeSection === sec.id}
        <button
          type="button"
          onclick={() => (activeSection = sec.id)}
          class={cx(
            'flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[12px] transition-colors',
            active
              ? 'bg-surface-2 font-medium text-fg-strong'
              : 'text-muted hover:bg-surface-2/60 hover:text-fg-strong',
          )}
        >
          <Icon size={13} class="shrink-0 opacity-85" />
          <span class="flex-1 truncate">{sec.label}</span>
          {#if sec.id === 'environment' && (ui.envCheck?.missingCount ?? 0) > 0}
            <span class="size-1.5 rounded-full bg-warning"></span>
          {/if}
        </button>
      {/each}
    </div>

    <div class="border-t border-line pt-2.5 px-2 text-[10.5px] text-muted">
      <div>{isTauri ? 'Rust / Tauri' : 'Web Bridge'}</div>
      <div class="opacity-70">Kounter v{ui.appInfo.version || '2.0.4'}</div>
    </div>
  </nav>

  <!-- Right Scrolling Content Column -->
  <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-surface">
    <header class="flex h-12 shrink-0 items-center justify-between border-b border-line px-6">
      <h2 class="font-title text-[16px] text-fg-strong">
        {SECTIONS.find((s) => s.id === activeSection)?.label ?? 'Settings'}
      </h2>
      <button
        type="button"
        aria-label="Đóng"
        class="flex size-7 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
        onclick={() => (ui.settingsOpen = false)}
      >
        <X size={14} />
      </button>
    </header>

    <div class="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-6">
      {#if activeSection === 'appearance'}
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
                <!-- Mini preview bar matching LearnHarness Theme Card -->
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

      {:else if activeSection === 'workspace'}
        {#if activeTask}
          <div class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="text-[11px] tracking-widest text-muted uppercase">
                Feature đang mở · {activeTask.title || 'Untitled'}
              </span>
              <span class="text-[10.5px] text-muted">Tự động lưu</span>
            </div>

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
                onchange={(e) => tasks.savePatch({ repoPath: e.currentTarget.value.trim() })}
              />
            </Field>

            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-[140px_minmax(0,1fr)]">
              <Field label="Effort">
                <Select
                  inputSize="sm"
                  mono
                  class="w-full"
                  ariaLabel="Effort"
                  options={EFFORT_OPTIONS}
                  value={activeTask.effort || 'high'}
                  onvaluechange={(val) => tasks.savePatch({ effort: val })}
                />
              </Field>

              <Field label="Model (tùy chọn)">
                {#if (agyCaps?.baseModels?.length ?? 0) > 0 && (draftProvider === 'auto' || draftProvider === 'agy')}
                  <Select
                    inputSize="sm"
                    class="w-full"
                    ariaLabel="Model Antigravity"
                    options={modelSelectOptions}
                    value={activeTask.model || ''}
                    onvaluechange={(val) => tasks.savePatch({ model: val })}
                  />
                {:else}
                  <Input
                    inputSize="sm"
                    value={activeTask.model}
                    placeholder="Mặc định của Antigravity"
                    onchange={(e) => tasks.savePatch({ model: e.currentTarget.value.trim() })}
                  />
                {/if}
              </Field>
            </div>

            <div class="flex flex-col gap-2.5 border-t border-line/70 pt-2.5">
              <Toggle
                checked={!!activeTask.autoApprove}
                label="Auto-approve"
                description="Tự động đồng ý tool permissions khi chạy Agent CLI trực tiếp"
                onchange={(v) => tasks.savePatch({ autoApprove: v })}
              />
              <Toggle
                checked={gitStore.autoSwitchFeature}
                label="Tự chuyển Feature theo nhánh Git"
                description="Khi switch sang nhánh đã có Feature gắn sẵn, tự động mở Feature đó thay vì chỉ hiện gợi ý 1-click"
                onchange={(v) => gitStore.setAutoSwitchFeature(v)}
              />
            </div>
          </div>
        {/if}

        <div class="flex items-center justify-between gap-2">
          <p class="font-prose text-[13.5px] text-muted">
            Cài đặt mặc định theo máy — dùng chung cho Figma → Code, VDI, TLGP và Hiểu nghiệp vụ.
          </p>
          <Button size="xs" variant="primary" icon={Save} loading={saving} onclick={saveSettings}>
            Lưu cài đặt
          </Button>
        </div>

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
          />
        </Field>

        <div class="flex flex-col gap-3 rounded-md border border-line bg-bg p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-[11px] tracking-widest text-muted uppercase">External Agent CLI</span>
            {#if activeAgent}
              <Badge tone="success">Đang nối: {activeAgent.provider}</Badge>
            {:else}
              <Badge tone="neutral">Copy Context Mode</Badge>
            {/if}
          </div>

          <Field label="CLI thực thi khi chạy trực tiếp từ Kounter">
            <Select
              inputSize="md"
              class="w-full"
              ariaLabel="CLI thực thi khi chạy trực tiếp từ Kounter"
              options={PROVIDER_OPTIONS}
              bind:value={draftProvider}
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

          {#if draftProvider === 'auto' || draftProvider === 'agy'}
            <div class="flex flex-col gap-2.5 border-t border-line/70 pt-3">
              <Field label="Giao thức kết nối Antigravity Harness nguyên bản">
                <Select
                  inputSize="md"
                  class="w-full"
                  ariaLabel="Giao thức Antigravity"
                  options={TRANSPORT_OPTIONS}
                  bind:value={draftTransport}
                />
              </Field>

              <Toggle
                checked={draftSandbox}
                label="Chạy Terminal Sandbox (--sandbox)"
                description="Cô lập lệnh shell của Agent trong sandbox hệ điều hành (khuyên dùng cùng chế độ Auto)"
                onchange={(v) => (draftSandbox = v)}
              />

              <div class="flex flex-col gap-2 rounded-[5px] border border-line bg-surface/50 p-3">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 text-[11.5px]">
                    <span class="font-medium text-fg-strong">Antigravity Harness</span>
                    {#if agyCaps?.installed}
                      <span class="font-mono text-[10.5px] text-success">
                        v{agyCaps.version || '—'}{agyCaps.acpSupported ? ' · ACP v1' : ''}
                      </span>
                    {:else}
                      <span class="font-mono text-[10.5px] text-muted">Chưa phát hiện `agy`</span>
                    {/if}
                  </div>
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

                {#if (agyCaps?.quota?.length ?? 0) > 0}
                  <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                    {#each agyCaps?.quota ?? [] as q (`${q.group}-${q.windowLabel}`)}
                      <div class="flex flex-col gap-1 rounded-[4px] border border-line bg-bg px-2.5 py-1.5">
                        <div class="flex items-center justify-between gap-2 text-[10.5px]">
                          <span class="truncate font-medium text-fg">{q.group} · {q.window === '5h' ? '5 giờ' : 'Tuần'}</span>
                          <span class="shrink-0 font-mono text-fg-strong tabular-nums">{q.remainingPct}%</span>
                        </div>
                        <div class="h-1 w-full overflow-hidden rounded-full bg-surface-2">
                          <div
                            class={cx('h-full rounded-full', quotaBarColor(q.remainingPct))}
                            style={`width: ${Math.max(0, Math.min(100, q.remainingPct))}%;`}
                          ></div>
                        </div>
                        {#if q.resetAt}
                          <span class="font-mono text-[9.5px] text-muted">Reset: {q.resetAt}</span>
                        {/if}
                      </div>
                    {/each}
                  </div>
                {/if}

                <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line/70 pt-2.5">
                  <div class="flex items-center gap-2 text-[11px]">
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
                    <Button
                      size="xs"
                      variant="outline"
                      icon={LogIn}
                      loading={loginBusy}
                      onclick={launchAgyLogin}
                      title="Mở Terminal chạy `agy acp --login` để đăng nhập tài khoản Google nguyên bản"
                    >
                      Đăng nhập agy
                    </Button>
                  </div>
                </div>

                <p class="text-[10.5px] leading-relaxed text-muted">
                  Kounter chạy trực tiếp binary <code class="font-mono">agy</code> nguyên bản qua giao thức chính thức (<code class="font-mono">agy acp --stdio</code>, <code class="font-mono">agy models</code>, <code class="font-mono">agy usage</code>) — không can thiệp hay proxy OAuth token.
                </p>
              </div>
            </div>
          {/if}

          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <Field label="Đường dẫn Agent CLI (tùy chọn)">
              <Input
                mono
                inputSize="sm"
                bind:value={draftAgy}
                placeholder={draftProvider === 'custom' ? '/usr/local/bin/my-agent' : 'Tự động dò trong PATH'}
              />
            </Field>
            <Field label="Đường dẫn Python TLGP (tùy chọn)">
              <Input mono inputSize="sm" bind:value={draftPython} placeholder="Tự động dò python3 + docx/PIL" />
            </Field>
          </div>

          {#if draftProvider === 'custom'}
            <Field label={'Mẫu tham số CLI tùy chỉnh ({prompt}, {repo}, {taskDir}, {mode})'}>
              <Input mono inputSize="sm" bind:value={draftCustomArgs} placeholder={'VD: --cwd "{repo}" -p "{prompt}"'} />
            </Field>
          {/if}
        </div>

        <div class="flex flex-col gap-2.5 border-t border-line pt-4 text-[11.5px] text-muted">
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
        </div>

      {:else if activeSection === 'extensions'}
        <div class="flex items-center justify-between gap-2">
          <div>
            <p class="font-prose text-[13.5px] text-muted">
              Quản lý trực tiếp MCP Servers, Plugins và Custom Agents từ binary <code class="font-mono">agy</code> nguyên bản.
            </p>
          </div>
          <Button size="xs" variant="outline" icon={RefreshCw} loading={loadingExtensions} onclick={loadExtensionsAndRemote}>
            Làm mới
          </Button>
        </div>

        <!-- Custom Agent (--agent) -->
        <div class="flex flex-col gap-2.5 rounded-md border border-line bg-bg p-4">
          <div class="flex items-center justify-between gap-2">
            <span class="font-mono text-[11px] font-medium text-muted">Custom Agent (--agent)</span>
            <Button size="xs" variant="primary" icon={Save} loading={saving} onclick={saveSettings}>
              Áp dụng
            </Button>
          </div>
          <Select
            inputSize="sm"
            class="w-full"
            ariaLabel="Chọn Custom Agent cho phiên ACP"
            options={customAgentOptions}
            bind:value={draftAgyAgent}
          />
          <p class="text-[11px] text-muted">
            Khi chọn agent riêng (VD: <code class="font-mono">firestore-rules-author</code>), Kounter sẽ truyền <code class="font-mono">--agent &lt;tên&gt;</code> vào <code class="font-mono">agy acp --stdio</code>.
          </p>
        </div>

        <!-- MCP Servers -->
        <div class="flex flex-col gap-2">
          <div class="flex items-center justify-between">
            <span class="inline-flex items-center gap-1.5 font-mono text-[11px] font-medium text-muted">
              <Server size={12} /> MCP Servers ({extensionsData?.mcpServers?.length ?? 0})
            </span>
          </div>
          {#if (extensionsData?.mcpServers?.length ?? 0) === 0}
            <div class="rounded-md border border-line bg-bg px-3.5 py-3 text-[12px] text-muted">
              Chưa có MCP server độc lập nào trong <code class="font-mono">agy mcp list</code>.
            </div>
          {:else}
            <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
              {#each extensionsData?.mcpServers ?? [] as srv (srv.name)}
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
                  <Button
                    size="xs"
                    variant={srv.enabled ? 'outline' : 'primary'}
                    loading={togglingExt === `mcp:${srv.name}`}
                    onclick={() => void toggleMcpServer(srv.name, !srv.enabled)}
                  >
                    {srv.enabled ? 'Tắt' : 'Bật'}
                  </Button>
                </div>
              {/each}
            </div>
          {/if}
        </div>

        <!-- Plugins -->
        <div class="flex flex-col gap-2">
          <span class="inline-flex items-center gap-1.5 font-mono text-[11px] font-medium text-muted">
            <Blocks size={12} /> Plugins ({extensionsData?.plugins?.length ?? 0})
          </span>
          {#if (extensionsData?.plugins?.length ?? 0) === 0}
            <div class="rounded-md border border-line bg-bg px-3.5 py-3 text-[12px] text-muted">
              Chưa cài plugin nào trong <code class="font-mono">agy plugins list</code>.
            </div>
          {:else}
            <div class="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line bg-bg">
              {#each extensionsData?.plugins ?? [] as pl (pl.name)}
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
                  <Button
                    size="xs"
                    variant={pl.enabled ? 'outline' : 'primary'}
                    loading={togglingExt === `plugin:${pl.name}`}
                    onclick={() => void toggleAgyPlugin(pl.name, !pl.enabled)}
                  >
                    {pl.enabled ? 'Tắt' : 'Bật'}
                  </Button>
                </div>
              {/each}
            </div>
          {/if}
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
                  <p class="font-prose mt-0.5 text-[12.5px] text-muted">{chk.hint}</p>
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
