<script lang="ts">
  import {
    Camera,
    Check,
    CheckCircle2,
    ChevronRight,
    ClipboardCopy,
    Code,
    Download,
    FileCode2,
    FolderOpen,
    GitBranch,
    ListChecks,
    Play,
    ScanSearch,
    ShieldCheck,
    SlidersHorizontal,
    Wand,
  } from '@lucide/svelte';
  import { api } from '../api';
  import { copyAntigravityContext, runCode, runPlan } from '../commands';
  import { buildFeatureFrameTree } from '../frameTree';
  import { hasNativeDialogs, pickDirectory } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    ApiContractMode,
    AutoClusterResponse,
    BehaviorNotes,
    ExecutionWave,
    RepoContextScanResponse,
    Screen,
    ScreenProgressStatus,
    SharedTokensResponse,
    Task,
    TlnvSectionItem,
    TlnvSectionsResponse,
  } from '../types';
  import { cx, errMessage } from '../utils';
  import Badge from './ui/Badge.svelte';
  import Button from './ui/Button.svelte';
  import Field from './ui/Field.svelte';
  import Input from './ui/Input.svelte';
  import Textarea from './ui/Textarea.svelte';

  export type GuideStepId = 1 | 2 | 3 | 4 | 5 | 6;

  export interface ReadinessIssue {
    severity: 'blocker' | 'warning';
    step: GuideStepId;
    title: string;
    detail: string;
    actionLabel: string;
  }

  interface Props {
    task: Task;
    activeStep: GuideStepId;
    primaryScreens: Screen[];
    totalAssets: number;
    exportedAssetsCount: number;
    readinessScore: number;
    issues: ReadinessIssue[];
    onstepchange: (step: GuideStepId) => void;
    onopenassets: () => void;
    onopenorganizer: () => void;
    onopenparity: (screenId: string) => void;
    onopenparityall: () => void;
    onpreviewprompt: () => void;
  }

  let {
    task,
    activeStep,
    primaryScreens,
    totalAssets,
    exportedAssetsCount,
    readinessScore,
    issues,
    onstepchange,
    onopenassets,
    onopenorganizer,
    onopenparity,
    onopenparityall,
    onpreviewprompt,
  }: Props = $props();

  const screens = $derived(task.screens ?? []);
  const frameTree = $derived(buildFeatureFrameTree(screens));
  const componentCount = $derived(
    frameTree.screens.reduce((acc, b) => acc + b.components.length, 0),
  );
  const variantCount = $derived(
    frameTree.screens.reduce(
      (acc, b) =>
        acc +
        b.states.length +
        b.responsives.length +
        b.components.reduce((cAcc, cb) => cAcc + cb.variants.length, 0),
      0,
    ) + frameTree.sharedComponents.reduce((acc, sc) => acc + sc.variants.length, 0),
  );
  const running = $derived(task.status === 'running');
  const apiMode = $derived<ApiContractMode>(task.apiMode ?? (task.apiFiles?.length ? 'spec' : 'existing'));
  const selectedShared = $derived<string[]>(task.selectedSharedComponents ?? []);
  const selectedUcs = $derived<string[]>(task.selectedUcSections ?? []);

  let clustering = $state(false);
  let applyingCluster = $state(false);
  let clusterData = $state<AutoClusterResponse | null>(null);
  let tokensLoading = $state(false);
  let tokensData = $state<SharedTokensResponse | null>(null);

  let scanningRepo = $state(false);
  let repoScan = $state<RepoContextScanResponse | null>(null);
  let loadingSections = $state(false);
  let tlnvSections = $state<TlnvSectionItem[]>([]);
  let applyingWave = $state(false);
  let copyingContext = $state(false);

  // Local behavior drafts synced with task
  let modalTriggers = $state('');
  let validationRules = $state('');
  let permissionRules = $state('');
  let lastTaskId = $state('');

  $effect(() => {
    if (task.id !== lastTaskId) {
      lastTaskId = task.id;
      clusterData = null;
      tokensData = null;
      repoScan = null;
      tlnvSections = [];
      modalTriggers = task.behaviorNotes?.modalTriggers ?? '';
      validationRules = task.behaviorNotes?.validationRules ?? '';
      permissionRules = task.behaviorNotes?.permissionRules ?? '';
    }
  });

  const STATE_LABEL_PRESETS = [
    'Mặc định',
    'Trống (Empty)',
    'Đang tải',
    'Lỗi validate',
    'Modal mở',
    'Đang lọc',
    'Đã bật',
    'Đã tắt',
  ];

  const PROGRESS_OPTIONS: { id: ScreenProgressStatus; label: string; cls: string }[] = [
    { id: 'todo', label: 'Chưa code', cls: 'border-line bg-surface-2 text-muted' },
    { id: 'coded', label: 'Đã code', cls: 'border-accent/45 bg-accent-soft text-lavender' },
    { id: 'verified', label: 'Đã soi Live', cls: 'border-warning/45 bg-warning-soft text-warning' },
    { id: 'matched', label: 'Khớp 100%', cls: 'border-success/45 bg-success-soft text-success' },
  ];

  // Computed execution waves from current 3-level tree (1-2 Screen branches + shared components per wave)
  const computedWaves = $derived.by<ExecutionWave[]>(() => {
    if (clusterData?.waves && clusterData.waves.length > 0) return clusterData.waves;
    const sharedIds = frameTree.sharedComponents.flatMap((sc) => [
      sc.component.id,
      ...sc.variants.map((v) => v.id),
    ]);
    const out: ExecutionWave[] = [];
    let curPrimaries: string[] = [];
    let curNames: string[] = [];
    let curScreenIds: string[] = [];
    for (const br of frameTree.screens) {
      const groupIds = br.allIds;
      if (curPrimaries.length > 0 && (curPrimaries.length >= 2 || curScreenIds.length + groupIds.length > 10)) {
        const waveIds = [...new Set([...curScreenIds, ...sharedIds])];
        out.push({
          waveIndex: out.length + 1,
          title: `Đợt ${out.length + 1}: ${curNames.join(' + ')}`,
          primaryIds: curPrimaries,
          screenIds: waveIds,
          screenCount: waveIds.length,
        });
        curPrimaries = [];
        curNames = [];
        curScreenIds = [];
      }
      curPrimaries.push(br.screen.id);
      curNames.push(br.screen.name);
      curScreenIds.push(...groupIds);
    }
    if (curPrimaries.length > 0) {
      const waveIds = [...new Set([...curScreenIds, ...sharedIds])];
      out.push({
        waveIndex: out.length + 1,
        title: `Đợt ${out.length + 1}: ${curNames.join(' + ')}`,
        primaryIds: curPrimaries,
        screenIds: waveIds,
        screenCount: waveIds.length,
      });
    }
    return out;
  });

  const blockers = $derived(issues.filter((i) => i.severity === 'blocker'));
  const warnings = $derived(issues.filter((i) => i.severity === 'warning'));
  const matchedScreensCount = $derived(
    primaryScreens.filter((s) => s.progressStatus === 'matched').length,
  );

  async function runAutoCluster(): Promise<void> {
    clustering = true;
    try {
      clusterData = await api<AutoClusterResponse>(`/api/tasks/${task.id}/auto-cluster`, {
        method: 'POST',
      });
      toasts.success(
        `Phân tích xong: ${clusterData.totalScreens} frame → gợi ý ${clusterData.clusterCount} cụm (${clusterData.suggestedVariantCount} trạng thái phụ).`,
        { category: 'figma' },
      );
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      clustering = false;
    }
  }

  async function applyAutoCluster(): Promise<void> {
    if (!clusterData || applyingCluster) return;
    applyingCluster = true;
    try {
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/apply-cluster`, {
        method: 'POST',
        body: { assignments: clusterData.assignments },
      });
      if (res.task) tasks.upsert(res.task);
      toasts.success(`Đã gom ${clusterData.totalScreens} frame thành ${clusterData.clusterCount} cụm chuẩn!`, {
        category: 'figma',
      });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      applyingCluster = false;
    }
  }

  async function generateSharedTokens(): Promise<void> {
    tokensLoading = true;
    try {
      tokensData = await api<SharedTokensResponse>(`/api/tasks/${task.id}/shared-tokens`, {
        method: 'POST',
      });
      toasts.success(
        `Đã tổng hợp shared-tokens.md (${tokensData.colorCount} màu · ${tokensData.fontCount} kiểu chữ · ${tokensData.repeatedComponentsCount} component lặp).`,
        { category: 'figma' },
      );
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      tokensLoading = false;
    }
  }

  async function scanRepo(): Promise<void> {
    if (!task.repoPath?.trim()) {
      toasts.error('Hãy chọn thư mục Repo đích trước khi quét.');
      return;
    }
    scanningRepo = true;
    try {
      repoScan = await api<RepoContextScanResponse>(`/api/tasks/${task.id}/scan-repo`, {
        method: 'POST',
      });
      if (repoScan.ok) {
        toasts.success(
          `Đã quét Repo (${repoScan.framework ?? 'Web'} · ${repoScan.sharedComponents?.length ?? 0} shared components).`,
          { category: 'system' },
        );
      }
    } catch (err) {
      toasts.error(errMessage(err), { category: 'system' });
    } finally {
      scanningRepo = false;
    }
  }

  async function browseRepo(): Promise<void> {
    const picked = await pickDirectory(task.repoPath || undefined);
    if (picked) {
      await tasks.savePatch({ repoPath: picked });
      void scanRepo();
    }
  }

  function toggleSharedComp(relPath: string): void {
    const exists = selectedShared.includes(relPath);
    const next = exists ? selectedShared.filter((x) => x !== relPath) : [...selectedShared, relPath];
    void tasks.savePatch({ selectedSharedComponents: next });
  }

  async function loadTlnvSections(): Promise<void> {
    loadingSections = true;
    try {
      const res = await api<TlnvSectionsResponse>(`/api/tasks/${task.id}/tlnv-sections`);
      tlnvSections = res.sections ?? [];
      if (tlnvSections.length === 0) {
        toasts.show('Chưa thấy file TLNV hoặc tiêu đề UC nào.');
      }
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      loadingSections = false;
    }
  }

  function toggleUcSection(title: string): void {
    const exists = selectedUcs.includes(title);
    const next = exists ? selectedUcs.filter((x) => x !== title) : [...selectedUcs, title];
    void tasks.savePatch({ selectedUcSections: next });
  }

  function saveBehaviorNotes(): void {
    const notes: BehaviorNotes = {
      modalTriggers: modalTriggers.trim(),
      validationRules: validationRules.trim(),
      permissionRules: permissionRules.trim(),
    };
    void tasks.savePatch({ behaviorNotes: notes });
  }

  async function activateWave(screenIds: string[], waveLabel: string, includeAll = false): Promise<void> {
    applyingWave = true;
    try {
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/apply-wave`, {
        method: 'POST',
        body: { screenIds, waveLabel, includeAll },
      });
      if (res.task) tasks.upsert(res.task);
      toasts.success(
        includeAll ? 'Đã bật toàn bộ màn hình vào Context (Plan tổng thể).' : `Đã bật ${waveLabel} vào Context.`,
        { category: 'antigravity' },
      );
    } catch (err) {
      toasts.error(errMessage(err));
    } finally {
      applyingWave = false;
    }
  }

  async function guardedRun(action: 'copy' | 'plan' | 'code'): Promise<void> {
    if (blockers.length > 0) {
      const proceed = await ui.confirm({
        title: `Độ chuẩn Input mới đạt ${readinessScore}%`,
        message: `Còn ${blockers.length} mục quan trọng chưa chuẩn (${blockers.map((b) => b.title).join('; ')}). Nên bổ sung 30 giây để AI code chuẩn 1 lần, hoặc bạn vẫn muốn chạy ngay?`,
        confirmLabel: 'Vẫn chạy ngay',
      });
      if (!proceed) {
        onstepchange(blockers[0].step);
        return;
      }
    }
    if (action === 'copy') {
      copyingContext = true;
      try {
        await copyAntigravityContext();
      } finally {
        copyingContext = false;
      }
    } else if (action === 'plan') {
      void runPlan();
    } else {
      void runCode();
    }
  }

  function cycleProgress(s: Screen): void {
    const order: ScreenProgressStatus[] = ['todo', 'coded', 'verified', 'matched'];
    const cur = s.progressStatus ?? 'todo';
    const next = order[(order.indexOf(cur) + 1) % order.length];
    void tasks.saveScreenPatch(s.id, { progressStatus: next });
  }

  function progressMeta(status: ScreenProgressStatus | undefined) {
    return PROGRESS_OPTIONS.find((p) => p.id === (status ?? 'todo')) ?? PROGRESS_OPTIONS[0];
  }

  function scoreTone(score: number): 'success' | 'warning' | 'danger' {
    if (score >= 85) return 'success';
    if (score >= 60) return 'warning';
    return 'danger';
  }

  function assetStatusLabel(exportedCount: number, rawCount: number): string {
    if (exportedCount > 0) return `Đã chuẩn hóa ${exportedCount} liên kết asset vào Repo`;
    if (rawCount > 0) return `Có ${rawCount} asset thô từ Figma chưa được khử trùng & ghi vào Repo`;
    return 'Chưa có asset SVG/PNG nào trong các màn Figma';
  }
</script>

<section class="clay-card-hero flex shrink-0 flex-col gap-3 p-4">
  <!-- STEP 1: Nạp & Gom cụm Figma -->
  {#if activeStep === 1}
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 1 · Tổ chức Cây Frame (Màn hình → Component → Trạng thái)</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          Gom hàng loạt frame vào đúng Màn hình, tách Component riêng/dùng chung và Trạng thái để AI dựng chuẩn kiến trúc.
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-1.5">
        <Button size="xs" variant="primary" icon={GitBranch} disabled={screens.length === 0} onclick={onopenorganizer}>
          Tổ chức cây ({screens.length})
        </Button>
        <Button size="xs" variant="soft" icon={Wand} loading={clustering} disabled={screens.length < 2} onclick={runAutoCluster}>
          Gợi ý gom
        </Button>
        <Button size="xs" variant="ghost" icon={SlidersHorizontal} loading={tokensLoading} disabled={screens.length === 0} onclick={generateSharedTokens}>
          Shared Tokens
        </Button>
      </div>
    </div>

    {#if clusterData}
      <div class="clay-subcard flex flex-col gap-2 p-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="text-[11.5px] font-semibold text-fg-strong">
            Đề xuất gom: {clusterData.totalScreens} frame → {clusterData.clusterCount} cụm chính ({clusterData.suggestedVariantCount} trạng thái phụ)
          </span>
          <Button size="xs" variant="primary" icon={Check} loading={applyingCluster} onclick={applyAutoCluster}>
            Áp dụng gom cụm này
          </Button>
        </div>

        {#if clusterData.messyNameScreenIds.length > 0}
          <p class="rounded-[9px] border border-warning/35 bg-warning-soft/75 px-2.5 py-1.5 text-[11px] text-warning">
            Phát hiện {clusterData.messyNameScreenIds.length} frame đặt tên chưa rõ ràng (VD: Frame 123). Nên đổi tên mô tả chức năng ở dưới ảnh preview để AI đặt tên component chuẩn.
          </p>
        {/if}

        <div class="flex max-h-[175px] flex-col gap-1.5 overflow-y-auto pr-0.5">
          {#each clusterData.clusters as c, ci (c.primaryId)}
            <div class="rounded-[10px] border border-line bg-surface/75 px-2.5 py-2 text-[11px]">
              <div class="flex items-center justify-between gap-2">
                <span class="truncate font-semibold text-fg-strong">{ci + 1}. {c.primaryName}</span>
                <Badge tone="orchid">{c.totalScreens} frame</Badge>
              </div>
              {#if c.variants.length > 0}
                <div class="mt-1.5 flex flex-wrap gap-1">
                  {#each c.variants as v (v.id)}
                    <span class="inline-flex items-center gap-1 rounded-full border border-line bg-surface-2 px-2 py-0.5 text-[10px] text-muted">
                      ↳ {v.suggestedStateLabel}
                      <span class="font-mono text-[9.5px] text-subtle">({v.similarityPct}%)</span>
                    </span>
                  {/each}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      </div>
    {:else if screens.length > 0}
      <div class="clay-subcard flex flex-col gap-2 p-3 text-[11.5px]">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="font-medium text-fg-strong">
            {frameTree.screens.length} Màn hình · {componentCount} Component riêng · {frameTree.sharedComponents.length} Dùng chung · {variantCount} Trạng thái
          </span>
          {#if frameTree.references.length > 0}
            <span class="font-mono text-[10px] text-subtle">{frameTree.references.length} tham khảo</span>
          {/if}
        </div>
        <div class="flex flex-wrap gap-1">
          {#each STATE_LABEL_PRESETS as lbl (lbl)}
            <button
              type="button"
              onclick={() => {
                const cur = tasks.selectedScreen;
                if (cur) void tasks.saveScreenPatch(cur.id, { stateLabel: lbl });
              }}
              class="rounded-full border border-line bg-surface px-2 py-0.5 text-[10.5px] text-muted transition-colors hover:border-accent/50 hover:text-fg-strong"
            >
              + {lbl}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if tokensData}
      <div class="clay-subcard flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-[11px]">
        <span class="inline-flex items-center gap-1.5 text-success">
          <CheckCircle2 size={13} aria-hidden="true" />
          Đã tạo <code class="font-mono">shared-tokens.md</code> ({tokensData.colorCount} màu · {tokensData.fontCount} font · {tokensData.repeatedComponentsCount} component lặp)
        </span>
      </div>
    {/if}

  <!-- STEP 2: Chuẩn hóa SVG & Assets -->
  {:else if activeStep === 2}
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 2 · Khử trùng SVG &amp; Xuất Assets (SHA-256)</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          Xuất 1 lần cho toàn bộ 16 màn: tự khử trùng theo SHA-256 (1 icon xuất đúng 1 file) và tự tái sử dụng icon đã có trong Repo.
        </p>
      </div>
      <Button size="xs" variant="primary" icon={Download} disabled={totalAssets === 0} onclick={onopenassets}>
        Mở trình kiểm duyệt SVG ({totalAssets})
      </Button>
    </div>

    <div class="clay-subcard flex flex-wrap items-center justify-between gap-2.5 p-3 text-[11.5px]">
      <div class="flex flex-col gap-0.5">
        <span class="font-semibold text-fg-strong">
          {assetStatusLabel(exportedAssetsCount, totalAssets)}
        </span>
        <span class="text-[10.5px] text-muted">
          Khi xuất qua trình kiểm duyệt, đường dẫn thực tế sẽ tự chèn vào prompt để AI dùng trực tiếp, không bịa SVG.
        </span>
      </div>
      {#if exportedAssetsCount > 0}
        <Badge tone="success">Đã xuất</Badge>
      {:else if totalAssets > 0}
        <Badge tone="warning">Cần xuất</Badge>
      {/if}
    </div>

  <!-- STEP 3: Quét Repo, Thư mục & Route -->
  {:else if activeStep === 3}
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 3 · Ngữ cảnh Repo, Route &amp; Component dùng chung</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          Quét tự động framework, i18n và shared components trong Repo để AI tái sử dụng thay vì viết lại từ đầu.
        </p>
      </div>
      <Button size="xs" variant="soft" icon={ScanSearch} loading={scanningRepo} disabled={!task.repoPath?.trim()} onclick={scanRepo}>
        Quét kiến trúc Repo
      </Button>
    </div>

    <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
      <Field label="Thư mục Repo đích">
        {#snippet actions()}
          {#if hasNativeDialogs}
            <button type="button" onclick={browseRepo} class="inline-flex items-center gap-1 text-[10.5px] font-medium text-orchid hover:underline">
              <FolderOpen size={11} aria-hidden="true" /> Chọn…
            </button>
          {/if}
        {/snippet}
        <Input
          mono
          inputSize="sm"
          value={task.repoPath}
          title={task.repoPath}
          placeholder="/Users/.../viettel-oa-frontend"
          onchange={(e) => tasks.savePatch({ repoPath: e.currentTarget.value.trim() })}
        />
      </Field>

      <Field label="Thư mục Feature mục tiêu (tạo mới hoặc nâng cấp)">
        <Input
          mono
          inputSize="sm"
          value={task.targetFeatureDir ?? ''}
          title={task.targetFeatureDir ?? ''}
          placeholder="VD: src/app/features/oa-management/..."
          onchange={(e) => tasks.savePatch({ targetFeatureDir: e.currentTarget.value.trim() })}
        />
      </Field>
    </div>

    {#if repoScan?.ok}
      <div class="clay-subcard flex flex-col gap-2 p-3 text-[11px]">
        <div class="flex flex-wrap items-center gap-1.5">
          <Badge tone="orchid">{repoScan.framework}</Badge>
          {#if repoScan.i18nLib}
            <Badge tone="neutral">{repoScan.i18nLib}</Badge>
          {/if}
          {#each repoScan.styling ?? [] as st (st)}
            <Badge tone="neutral">{st}</Badge>
          {/each}
        </div>

        {#if (repoScan.featureDirs?.length ?? 0) > 0}
          <div class="flex flex-col gap-1">
            <span class="text-[10.5px] text-subtle">Chọn nhanh thư mục Feature sẵn có (nếu đang nâng cấp):</span>
            <div class="flex max-h-[62px] flex-wrap gap-1 overflow-y-auto">
              {#each repoScan.featureDirs ?? [] as dir (dir)}
                {@const picked = (task.targetFeatureDir ?? '') === dir}
                <button
                  type="button"
                  onclick={() => tasks.savePatch({ targetFeatureDir: picked ? '' : dir })}
                  class={cx(
                    'rounded-full border px-2 py-0.5 font-mono text-[10px] whitespace-nowrap transition-colors',
                    picked
                      ? 'border-accent/60 bg-accent-soft text-lavender'
                      : 'border-line bg-surface text-muted hover:text-fg-strong',
                  )}
                >
                  {dir.split('/').slice(-2).join('/')}
                </button>
              {/each}
            </div>
          </div>
        {/if}

        {#if (repoScan.sharedComponents?.length ?? 0) > 0}
          <div class="flex flex-col gap-1">
            <span class="text-[10.5px] text-subtle">Tick Shared Components bắt buộc tái sử dụng ({selectedShared.length} đã chọn):</span>
            <div class="flex max-h-[82px] flex-wrap gap-1 overflow-y-auto">
              {#each repoScan.sharedComponents ?? [] as sc (sc.relPath)}
                {@const picked = selectedShared.includes(sc.relPath)}
                <button
                  type="button"
                  title={sc.relPath}
                  onclick={() => toggleSharedComp(sc.relPath)}
                  class={cx(
                    'inline-flex items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-[10px] whitespace-nowrap transition-colors',
                    picked
                      ? 'border-success/55 bg-success-soft text-success'
                      : 'border-line bg-surface text-muted hover:text-fg-strong',
                  )}
                >
                  {#if picked}<Check size={9.5} aria-hidden="true" />{/if}
                  {sc.name}
                </button>
              {/each}
            </div>
          </div>
        {/if}
      </div>
    {/if}

    {#if primaryScreens.length > 0}
      <div class="clay-subcard flex flex-col gap-1.5 p-3">
        <span class="text-[11px] font-semibold text-fg-strong">Route cho từng màn hình chính ({primaryScreens.length})</span>
        <div class="flex max-h-[130px] flex-col gap-1.5 overflow-y-auto pr-0.5">
          {#each primaryScreens as ps (ps.id)}
            <div class="grid grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)] items-center gap-2">
              <span class="truncate text-[11px] font-medium text-fg" title={ps.name}>{ps.name}</span>
              <Input
                mono
                inputSize="sm"
                value={ps.routeHint ?? ''}
                placeholder="/oa/..."
                aria-label={`Route cho màn ${ps.name}`}
                onchange={(e) => tasks.saveScreenPatch(ps.id, { routeHint: e.currentTarget.value.trim() })}
              />
            </div>
          {/each}
        </div>
      </div>
    {/if}

  <!-- STEP 4: Nghiệp vụ (TLNV), API & Hành vi ẩn -->
  {:else if activeStep === 4}
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 4 · Nghiệp vụ (TLNV), Chế độ API &amp; Hành vi ẩn</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          Bổ sung đúng 3 thứ Figma tĩnh không thể hiện: phạm vi UC, nguồn API (hoặc Mock chuẩn), và rule tương tác.
        </p>
      </div>
      {#if (task.tlnvFiles?.length ?? 0) > 0}
        <Button size="xs" variant="soft" icon={ListChecks} loading={loadingSections} onclick={loadTlnvSections}>
          Quét mục lục UC
        </Button>
      {/if}
    </div>

    <!-- Explicit API Mode Selector -->
    <div class="flex flex-col gap-1.5">
      <span class="text-[11px] font-medium text-muted">Nguồn dữ liệu / API Backend</span>
      <div class="grid grid-cols-3 gap-1.5 rounded-[12px] border border-line bg-surface-2/60 p-1" role="group" aria-label="Chế độ API">
        {#each [
          { id: 'spec', label: 'File API Spec' },
          { id: 'existing', label: 'Service sẵn có' },
          { id: 'mock', label: 'Tạo Mock chuẩn' },
        ] as opt (opt.id)}
          <button
            type="button"
            aria-pressed={apiMode === opt.id}
            onclick={() => tasks.savePatch({ apiMode: opt.id as ApiContractMode })}
            class={cx(
              'rounded-[8px] border px-2 py-1.5 text-[11px] font-medium whitespace-nowrap transition-colors',
              apiMode === opt.id ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
            )}
          >
            {opt.label}
          </button>
        {/each}
      </div>
    </div>

    {#if tlnvSections.length > 0}
      <div class="clay-subcard flex flex-col gap-1.5 p-3">
        <span class="text-[11px] font-semibold text-fg-strong">
          Tick các mục / UC cần bám sát ({selectedUcs.length}/{tlnvSections.length})
        </span>
        <div class="flex max-h-[115px] flex-wrap gap-1 overflow-y-auto">
          {#each tlnvSections as sec (sec.id)}
            {@const picked = selectedUcs.includes(sec.title)}
            <button
              type="button"
              title={sec.preview || sec.title}
              onclick={() => toggleUcSection(sec.title)}
              class={cx(
                'inline-flex max-w-full items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] transition-colors',
                picked
                  ? 'border-accent/55 bg-accent-soft text-lavender'
                  : 'border-line bg-surface text-muted hover:text-fg-strong',
              )}
            >
              {#if picked}<Check size={10} aria-hidden="true" class="shrink-0" />{/if}
              <span class="truncate">{sec.title}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}

    <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
      <Field label="Mở Modal / chuyển trạng thái">
        <Textarea
          rows={2}
          bind:value={modalTriggers}
          onblur={saveBehaviorNotes}
          placeholder="VD: Bấm Xoá mở confirm modal; bật toggle khi đạt giới hạn hiện cảnh báo…"
        />
      </Field>
      <Field label="Rule Validate & Lỗi (E1/E2)">
        <Textarea
          rows={2}
          bind:value={validationRules}
          onblur={saveBehaviorNotes}
          placeholder="VD: SĐT 10 số, bắt buộc chọn phòng ban, trùng SĐT báo toast…"
        />
      </Field>
      <Field label="Phân quyền / Ẩn-hiện đặc biệt">
        <Textarea
          rows={2}
          bind:value={permissionRules}
          onblur={saveBehaviorNotes}
          placeholder="VD: Chỉ Admin OA thấy nút Thêm; hết hạn gói ẩn cột Danh thiếp…"
        />
      </Field>
    </div>

  <!-- STEP 5: Readiness Gate & Auto Wave Planner -->
  {:else if activeStep === 5}
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 5 · Kiểm định Độ Chuẩn &amp; Chia Đợt Thực Thi</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          Kiểm tra các lỗ hổng dễ gây sai lệch trước khi chạy, và chia 16 màn thành các đợt nhỏ sắc nét.
        </p>
      </div>
      <Badge tone={scoreTone(readinessScore)}>
        Độ chuẩn {readinessScore}%
      </Badge>
    </div>

    {#if blockers.length === 0 && warnings.length === 0}
      <div class="flex items-center gap-2 rounded-[12px] border border-success/40 bg-success-soft/75 px-3.5 py-2.5 text-[12px] font-medium text-success">
        <ShieldCheck size={15} aria-hidden="true" class="shrink-0" />
        <span>Ngữ cảnh đạt chuẩn One-Shot 100%! Sẵn sàng chạy Plan tổng thể và Code theo đợt.</span>
      </div>
    {:else}
      <div class="flex max-h-[155px] flex-col gap-1.5 overflow-y-auto pr-0.5">
        {#each blockers as item (item.title)}
          <div class="flex items-center justify-between gap-2 rounded-[11px] border border-danger/40 bg-danger-soft/65 px-3 py-2 text-[11.5px]">
            <div class="min-w-0 flex-1">
              <span class="block font-semibold text-danger">{item.title}</span>
              <span class="block truncate text-[10.5px] text-muted">{item.detail}</span>
            </div>
            <Button size="xs" variant="secondary" onclick={() => onstepchange(item.step)}>
              {item.actionLabel}
            </Button>
          </div>
        {/each}
        {#each warnings as item (item.title)}
          <div class="flex items-center justify-between gap-2 rounded-[11px] border border-warning/35 bg-warning-soft/55 px-3 py-2 text-[11.5px]">
            <div class="min-w-0 flex-1">
              <span class="block font-semibold text-warning">{item.title}</span>
              <span class="block truncate text-[10.5px] text-muted">{item.detail}</span>
            </div>
            <Button size="xs" variant="ghost" onclick={() => onstepchange(item.step)}>
              {item.actionLabel}
            </Button>
          </div>
        {/each}
      </div>
    {/if}

    {#if computedWaves.length > 0}
      <div class="clay-subcard flex flex-col gap-2 p-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="text-[11.5px] font-semibold text-fg-strong">
            Chia Đợt Code (Wave Planner — mỗi đợt 1–2 cụm chính)
          </span>
          <button
            type="button"
            disabled={applyingWave}
            onclick={() => void activateWave([], '', true)}
            class={cx(
              'rounded-full border px-2.5 py-0.5 text-[10.5px] font-medium transition-colors',
              !task.activeWaveLabel
                ? 'border-accent/55 bg-accent-soft text-lavender'
                : 'border-line bg-surface text-muted hover:text-fg-strong',
            )}
          >
            Đợt 0: Bật tất cả ({screens.length} màn · Chạy Plan)
          </button>
        </div>

        <div class="flex flex-wrap gap-1.5">
          {#each computedWaves as w (w.waveIndex)}
            {@const isCurrent = task.activeWaveLabel === w.title}
            <button
              type="button"
              disabled={applyingWave}
              onclick={() => void activateWave(w.screenIds, w.title, false)}
              class={cx(
                'inline-flex max-w-full items-center gap-1.5 rounded-full border px-3 py-1 text-[11px] font-medium transition-colors',
                isCurrent
                  ? 'glass-seg-active'
                  : 'border-line bg-surface text-muted hover:border-accent/45 hover:text-fg-strong',
              )}
            >
              <span class="truncate">{w.title}</span>
              <span class="shrink-0 font-mono text-[10px] opacity-75">({w.screenCount} màn)</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}

  <!-- STEP 6: Code & Chốt 100% Pixel-Perfect -->
  {:else}
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-[13.5px] font-semibold text-fg-strong">Bước 6 · Chạy {ui.agentLabel} &amp; Chốt 100% từng màn</h3>
        <p class="mt-0.5 text-[11px] text-muted">
          {#if task.activeWaveLabel}
            Đang chọn: <b class="text-lavender">{task.activeWaveLabel}</b>
          {:else}
            Chạy Plan tổng thể trước, sau đó code theo đợt và đối chiếu Soi Live App từng màn hình.
          {/if}
        </p>
      </div>
      <Badge tone={matchedScreensCount === primaryScreens.length && primaryScreens.length > 0 ? 'success' : 'orchid'}>
        Khớp 100%: {matchedScreensCount}/{primaryScreens.length} cụm
      </Badge>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <Button variant="primary" size="sm" icon={ClipboardCopy} loading={copyingContext} onclick={() => void guardedRun('copy')}>
        Copy Context cho {ui.agentLabel}
      </Button>
      <Button variant="soft" size="sm" icon={Camera} disabled={screens.length === 0} onclick={onopenparityall}>
        Soi Live Toàn Bộ
      </Button>
      <Button variant="secondary" size="sm" icon={Play} disabled={running} onclick={() => void guardedRun('plan')}>
        Chạy Plan
      </Button>
      <Button variant="secondary" size="sm" icon={Code} disabled={running} onclick={() => void guardedRun('code')}>
        Chạy Code
      </Button>
      <Button variant="ghost" size="sm" icon={FileCode2} onclick={onpreviewprompt}>
        Xem Prompt
      </Button>
    </div>

    {#if primaryScreens.length > 0}
      <div class="clay-subcard flex flex-col gap-1.5 p-3">
        <span class="text-[11px] font-semibold text-fg-strong">
          Tiến độ chốt giao diện từng cụm (bấm trạng thái để đổi vòng · bấm Soi Live để kiểm tra pixel)
        </span>
        <div class="flex max-h-[150px] flex-col gap-1.5 overflow-y-auto pr-0.5">
          {#each primaryScreens as ps (ps.id)}
            {@const pm = progressMeta(ps.progressStatus)}
            <div class="flex items-center justify-between gap-2 rounded-[10px] border border-line bg-surface/75 px-2.5 py-1.5 text-[11.5px]">
              <div class="min-w-0 flex-1">
                <span class="block truncate font-medium text-fg-strong" title={ps.name}>{ps.name}</span>
                {#if ps.routeHint}
                  <span class="block truncate font-mono text-[10px] text-subtle">{ps.routeHint}</span>
                {/if}
              </div>
              <div class="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  onclick={() => cycleProgress(ps)}
                  title="Bấm để chuyển trạng thái hoàn thiện"
                  class={cx('rounded-full border px-2 py-0.5 text-[10.5px] font-medium whitespace-nowrap transition-colors', pm.cls)}
                >
                  {pm.label}
                </button>
                {#if ps.hasReferencePng}
                  <Button size="xs" variant="ghost" icon={Camera} onclick={() => onopenparity(ps.id)}>
                    Soi Live
                  </Button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  {/if}

  <!-- Stepper Footer Navigation -->
  <div class="flex items-center justify-between gap-2 border-t border-line/70 pt-2.5 text-[11px]">
    <button
      type="button"
      disabled={activeStep === 1}
      onclick={() => onstepchange(Math.max(1, activeStep - 1) as GuideStepId)}
      class="inline-flex items-center gap-1 rounded-full border border-line bg-surface-2/70 px-2.5 py-1 font-medium text-muted transition-colors hover:text-fg-strong disabled:opacity-40"
    >
      ← Bước trước
    </button>
    <span class="font-mono text-[10.5px] text-subtle">Bước {activeStep} / 6 · Độ chuẩn {readinessScore}%</span>
    {#if activeStep < 6}
      <button
        type="button"
        onclick={() => onstepchange(Math.min(6, activeStep + 1) as GuideStepId)}
        class="inline-flex items-center gap-1 rounded-full border border-accent/45 bg-accent-soft px-3 py-1 font-medium text-lavender transition-colors hover:border-accent hover:text-fg-strong"
      >
        Bước tiếp theo <ChevronRight size={12} aria-hidden="true" />
      </button>
    {:else}
      <span class="inline-flex items-center gap-1 text-success">
        <CheckCircle2 size={12} aria-hidden="true" /> Hoàn tất chuẩn hóa
      </span>
    {/if}
  </div>
</section>
