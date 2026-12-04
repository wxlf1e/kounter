<script lang="ts">
  import {
    AlertTriangle,
    Check,
    CheckCircle2,
    ClipboardCopy,
    FolderOpen,
    Gauge,
    Layers,
    Moon,
    Palette,
    RefreshCw,
    Save,
    Sun,
    X,
    XCircle,
  } from '@lucide/svelte';
  import { api, getAppInfo, isTauri } from '../api';
  import { copyText, hasNativeDialogs, pickDirectory } from '../native';
  import { toasts } from '../stores/toasts.svelte';
  import { THEME_PRESETS, ui } from '../stores/ui.svelte';
  import type { ActiveAgent, AgentProvider, AppSettings, DetectedAgent, EnvCheckResponse } from '../types';
  import { cx, errMessage, modKey } from '../utils';
  import KounterIcon from './KounterIcon.svelte';
  import KounterLogo from './KounterLogo.svelte';
  import Badge from './ui/Badge.svelte';
  import Button from './ui/Button.svelte';
  import Dialog from './ui/Dialog.svelte';
  import Field from './ui/Field.svelte';
  import Input from './ui/Input.svelte';
  import Kbd from './ui/Kbd.svelte';
  import Toggle from './ui/Toggle.svelte';

  const shortcuts = [
    { keys: [modKey, '1…3'], label: 'Chuyển nhanh Figma → Code / VDI / TLGP' },
    { keys: [modKey, 'J'], label: 'Mở / đóng Antigravity Console' },
    { keys: [modKey, 'K'], label: 'Tìm kiếm & chạy lệnh nhanh (hoặc nhấn /)' },
    { keys: [modKey, 'B'], label: 'Thu gọn / mở rộng thanh bên' },
    { keys: [modKey, 'N'], label: 'Tạo Feature mới' },
    { keys: [modKey, ','], label: 'Mở Cài đặt & Hiệu năng' },
  ];

  const PROVIDER_OPTIONS: { value: AgentProvider; label: string }[] = [
    { value: 'auto', label: 'Tự động ưu tiên Antigravity (agy → claude → codex → gemini)' },
    { value: 'agy', label: 'Antigravity CLI (agy)' },
    { value: 'claude', label: 'Claude Code CLI (claude)' },
    { value: 'codex', label: 'OpenAI Codex CLI (codex)' },
    { value: 'gemini', label: 'Google Gemini CLI (gemini)' },
    { value: 'custom', label: 'Lệnh Agent CLI tùy chỉnh' },
  ];

  let draftRepo = $state('');
  let draftAgy = $state('');
  let draftPython = $state('');
  let draftProvider = $state<AgentProvider>('auto');
  let draftCustomArgs = $state('');
  let detectedAgents = $state<DetectedAgent[]>([]);
  let activeAgent = $state<ActiveAgent | null>(null);
  let saving = $state(false);
  let checkingEnv = $state(false);

  function normalizeProvider(v: string | undefined): AgentProvider {
    if (v === 'agy' || v === 'claude' || v === 'codex' || v === 'gemini' || v === 'custom') return v;
    return 'auto';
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
      detectedAgents = sRes.detectedAgents ?? [];
      activeAgent = sRes.activeAgent ?? null;
      ui.envCheck = envRes;
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    } finally {
      checkingEnv = false;
    }
  }

  $effect(() => {
    if (ui.settingsOpen) {
      void loadSettingsAndEnv();
    }
  });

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
        method: 'PATCH',
        body: {
          defaultRepoPath: draftRepo.trim(),
          agyBin: draftAgy.trim(),
          pythonBin: draftPython.trim(),
          agentProvider: draftProvider,
          customAgentArgs: draftCustomArgs.trim(),
        },
      });
      if (res.detectedAgents) detectedAgents = res.detectedAgents;
      if (res.activeAgent !== undefined) activeAgent = res.activeAgent;
      ui.appInfo = await getAppInfo();
      if (res.effectiveDefaultRepo) {
        ui.appInfo = { ...ui.appInfo, defaultRepoPath: res.effectiveDefaultRepo };
      }
      toasts.success('Đã lưu cài đặt Kounter', { category: 'system' });
      void loadSettingsAndEnv();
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

<Dialog
  open={ui.settingsOpen}
  onclose={() => (ui.settingsOpen = false)}
  label="Cài đặt Kounter"
  class="flex max-h-[88vh] w-[700px] max-w-[94vw] flex-col overflow-hidden"
>
  <header class="flex shrink-0 items-center justify-between border-b border-line px-5 py-3.5">
    <div class="flex items-center gap-2.5">
      <KounterLogo size={24} glow class="shrink-0" />
      <div>
        <h2 class="text-[14px] font-semibold tracking-tight text-fg-strong">Cài đặt Kounter</h2>
        <p class="text-[11px] text-muted">Antigravity Companion · Claymorphism Custom Theme · Rust Native</p>
      </div>
    </div>
    <button
      type="button"
      aria-label="Đóng"
      class="flex size-7 items-center justify-center rounded-full border border-line bg-surface-2/70 text-subtle transition-colors hover:text-fg-strong"
      onclick={() => (ui.settingsOpen = false)}
    >
      <X size={14} />
    </button>
  </header>

  <div class="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-5">
    <!-- 1. Custom Theme Studio, Translucency & Performance -->
    <section class="clay-card-hero flex shrink-0 flex-col gap-3.5 p-4.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Palette size={15} aria-hidden="true" class="text-orchid" />
          <div>
            <p class="text-[13px] font-semibold text-fg-strong">Custom Theme Studio &amp; Độ xuyên thấu</p>
            <p class="text-[10.5px] text-muted">Dark Fintech Claymorphism · Corner Gradient Glow</p>
          </div>
        </div>
        <Button size="xs" variant="secondary" icon={ui.theme === 'dark' ? Sun : Moon} onclick={() => ui.toggleTheme()}>
          {ui.theme === 'dark' ? 'Light Clay' : 'Dark Fintech'}
        </Button>
      </div>

      <!-- Preset Swatches + Custom Color Picker -->
      <div class="grid grid-cols-2 gap-2 sm:grid-cols-3">
        {#each THEME_PRESETS as p (p.id)}
          {@const active = ui.themePreset === p.id}
          <button
            type="button"
            onclick={() => ui.setThemePreset(p.id)}
            class={cx(
              'flex items-center gap-2.5 rounded-[13px] border px-3 py-2 text-left transition-colors',
              active
                ? 'glass-seg-active'
                : 'border-line bg-surface/65 text-muted hover:border-line-strong hover:text-fg-strong',
            )}
          >
            <span
              class="flex size-6 shrink-0 items-center justify-center rounded-full border border-white/40 shadow-sm"
              style={`background: linear-gradient(135deg, ${p.swatch}, ${p.swatch2});`}
            >
              {#if active}
                <Check size={12} class="text-white" strokeWidth={2.8} />
              {/if}
            </span>
            <span class="min-w-0 flex-1">
              <span class="block truncate text-[11.5px] font-semibold text-fg-strong">{p.name}</span>
              <span class="block truncate text-[9.5px] text-subtle">{p.tagline}</span>
            </span>
          </button>
        {/each}

        <label
          class={cx(
            'flex cursor-pointer items-center gap-2.5 rounded-[13px] border px-3 py-2 text-left transition-colors',
            ui.themePreset === 'custom'
              ? 'glass-seg-active'
              : 'border-line bg-surface/65 text-muted hover:border-line-strong hover:text-fg-strong',
          )}
        >
          <input
            type="color"
            value={ui.customAccent}
            oninput={(e) => ui.setCustomAccent((e.currentTarget as HTMLInputElement).value)}
            aria-label="Chọn màu chủ đạo tùy chỉnh"
            class="size-6 shrink-0 cursor-pointer rounded-full border-0 bg-transparent p-0"
          />
          <span class="min-w-0 flex-1">
            <span class="block truncate text-[11.5px] font-semibold text-fg-strong">Màu tự chọn</span>
            <span class="block truncate font-mono text-[9.5px] text-subtle">{ui.customAccent.toUpperCase()}</span>
          </span>
        </label>
      </div>

      <!-- Background Translucent Opacity Slider -->
      <div class="clay-subcard flex flex-col gap-2 p-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <Layers size={13} aria-hidden="true" class="text-orchid" />
            <span class="text-[12px] font-medium text-fg-strong">Độ xuyên thấu nền cửa sổ (Background Opacity)</span>
          </div>
          <div class="flex items-center gap-1.5">
            {#each [
              { label: '52% Kính sâu', val: 52 },
              { label: '72% Chuẩn', val: 72 },
              { label: '92% Đậm', val: 92 },
            ] as opt (opt.val)}
              <button
                type="button"
                onclick={() => ui.setBgOpacity(opt.val)}
                class={cx(
                  'rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors',
                  Math.abs(ui.bgOpacity - opt.val) <= 3
                    ? 'border-accent/55 bg-accent-soft text-lavender'
                    : 'border-line bg-surface/65 text-subtle hover:text-fg-strong',
                )}
              >
                {opt.label}
              </button>
            {/each}
            <span class="min-w-[38px] text-right font-mono text-[11px] font-semibold text-fg-strong tabular-nums">
              {ui.bgOpacity}%
            </span>
          </div>
        </div>
        <input
          type="range"
          min="35"
          max="98"
          step="1"
          value={ui.bgOpacity}
          oninput={(e) => ui.setBgOpacity(Number((e.currentTarget as HTMLInputElement).value))}
          aria-label="Thanh trượt độ xuyên thấu nền"
          class="h-1.5 w-full cursor-pointer accent-accent"
        />
      </div>

      <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
        <div class="rounded-[13px] border border-line bg-surface/65 p-3">
          <Toggle
            checked={ui.cornerGlow}
            onchange={() => ui.toggleCornerGlow()}
            label="Corner Glow"
            description="Phát sáng góc thẻ Fintech"
          />
        </div>
        <div class="rounded-[13px] border border-line bg-surface/65 p-3">
          <Toggle
            checked={!ui.glassLite}
            onchange={() => ui.toggleGlassLite()}
            label="Blur xuyên thấu"
            description="Tắt để tiết kiệm pin GPU"
          />
        </div>
        <div class="rounded-[13px] border border-line bg-surface/65 p-3">
          <Toggle
            checked={!ui.reduceMotion}
            onchange={() => ui.toggleReduceMotion()}
            label="Clay Motion"
            description="Hiệu ứng đàn hồi 60fps"
          />
        </div>
      </div>
    </section>

    <!-- 2. Workspace & Antigravity Connector -->
    <section class="glass-subcard flex shrink-0 flex-col gap-3.5 p-4">
      <div class="flex items-center justify-between gap-2">
        <div>
          <p class="text-[12.5px] font-semibold text-fg-strong">Workspace &amp; Kết nối Antigravity</p>
          <p class="text-[11px] text-muted">Lưu bền vững theo máy — dùng chung cho Figma → Code, VDI &amp; TLGP</p>
        </div>
        <Button size="xs" variant="primary" icon={Save} loading={saving} onclick={saveSettings}>
          Lưu cài đặt
        </Button>
      </div>

      <Field label="Thư mục Repo mặc định">
        {#snippet actions()}
          {#if hasNativeDialogs}
            <Button size="xs" variant="soft" icon={FolderOpen} onclick={browseDefaultRepo}>Chọn Repo…</Button>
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

      <div class="flex flex-col gap-2.5 rounded-[12px] border border-line bg-surface/60 p-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-1.5">
            <KounterIcon name="antigravity" size={15} active class="text-orchid" />
            <span class="text-[12px] font-semibold text-fg-strong">Đầu não AI / Agent CLI</span>
          </div>
          {#if activeAgent}
            <Badge tone="success">Đang nối: {activeAgent.provider}</Badge>
          {:else}
            <Badge tone="info">Chế độ Copy Context cho Antigravity</Badge>
          {/if}
        </div>

        <Field label="CLI thực thi khi chạy trực tiếp từ Kounter">
          <select
            bind:value={draftProvider}
            class="ctl h-8 px-2.5 text-[11.5px]"
          >
            {#each PROVIDER_OPTIONS as opt (opt.value)}
              <option value={opt.value}>{opt.label}</option>
            {/each}
          </select>
        </Field>

        {#if detectedAgents.length > 0}
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="text-[10.5px] text-subtle">Phát hiện trên máy:</span>
            {#each detectedAgents as ag (ag.provider)}
              {@const isPicked =
                draftProvider === ag.provider ||
                (draftProvider === 'auto' && activeAgent?.provider === ag.provider)}
              <button
                type="button"
                title={ag.bin}
                onclick={() => void selectDetectedAgent(ag.provider)}
                class={cx(
                  'inline-flex h-6 items-center gap-1 rounded-full border px-2.5 font-mono text-[10.5px] transition-colors',
                  isPicked
                    ? 'border-accent/60 bg-accent-soft text-lavender'
                    : 'border-line bg-surface-2 text-muted hover:text-fg-strong',
                )}
              >
                <CheckCircle2 size={10} />
                {ag.provider}
              </button>
            {/each}
          </div>
        {:else}
          <p class="text-[11px] text-subtle">
            Không cần cài CLI vẫn dùng trọn vẹn nút <b class="text-fg">Copy Context cho Antigravity</b> để dán trực tiếp vào Antigravity Chat.
          </p>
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

      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2 text-[11px] text-muted">
        <span class="truncate font-mono" title={ui.appInfo.tasksDir}>
          Tasks: {ui.appInfo.tasksDir || '—'}
        </span>
        <Button size="xs" variant="ghost" icon={FolderOpen} onclick={() => void openFolder('tasksDir')}>
          Mở thư mục Tasks
        </Button>
      </div>

      <div class="flex flex-col gap-1.5 border-t border-line pt-2.5 text-[11px] text-muted">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="min-w-0 flex-1 truncate font-mono" title={ui.appInfo.figmaPluginManifestPath}>
            Figma Plugin: {ui.appInfo.figmaPluginManifestPath || '—'}
          </span>
          <div class="flex shrink-0 items-center gap-1.5">
            {#if ui.appInfo.figmaPluginManifestPath}
              <Button size="xs" variant="ghost" icon={ClipboardCopy} onclick={() => void copyFigmaManifestPath()}>
                Copy path
              </Button>
            {/if}
            <Button size="xs" variant="primary" icon={FolderOpen} onclick={() => void openFolder('figmaPlugin')}>
              Mở manifest.json
            </Button>
          </div>
        </div>
        <p class="text-[10.5px] text-subtle">
          Figma Desktop → <b class="text-fg">Plugins → Development → Import plugin from manifest…</b> → chọn file <code class="font-mono text-fg">manifest.json</code> này để kết nối Kounter.
        </p>
      </div>
    </section>

    <!-- 3. Environment Readiness -->
    <section class="flex shrink-0 flex-col gap-2.5">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Gauge size={14} class="text-orchid" />
          <p class="text-[12.5px] font-semibold text-fg-strong">Trạng thái môi trường</p>
          {#if ui.envCheck}
            <Badge tone={ui.envCheck.missingCount > 0 ? 'warning' : 'success'}>
              {ui.envCheck.readyCount}/{ui.envCheck.totalCount} sẵn sàng
            </Badge>
          {/if}
        </div>
        <Button size="xs" variant="ghost" icon={RefreshCw} loading={checkingEnv} onclick={loadSettingsAndEnv}>
          Kiểm tra lại
        </Button>
      </div>

      {#if ui.envCheck}
        <div class="flex flex-col divide-y divide-line overflow-hidden rounded-subcard border border-line bg-surface/65">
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
                  <span class="truncate font-mono text-[10.5px] text-muted" title={chk.detail}>{chk.detail}</span>
                </div>
                <p class="mt-0.5 text-[11px] text-subtle">{chk.hint}</p>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 4. Shortcuts & Runtime -->
    <section class="glass-subcard shrink-0 p-3.5">
      <div class="mb-2 flex items-center justify-between">
        <p class="text-[12px] font-semibold text-fg-strong">Phím tắt nhanh</p>
        <span class="font-mono text-[10.5px] text-subtle">
          {isTauri ? 'Desktop Native (Rust / Tauri)' : 'Web Bridge'} · v{ui.appInfo.version || '2.0.0'}
        </span>
      </div>
      <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
        {#each shortcuts as s (s.label)}
          <div class="flex items-center justify-between gap-2 rounded-[9px] bg-surface/55 px-2.5 py-1.5 text-[11px] text-muted">
            <span class="truncate">{s.label}</span>
            <span class="flex shrink-0 gap-0.5">{#each s.keys as k (k)}<Kbd>{k}</Kbd>{/each}</span>
          </div>
        {/each}
      </div>
    </section>
  </div>
</Dialog>
