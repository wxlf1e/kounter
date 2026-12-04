<script lang="ts">
  import {
    AlertTriangle,
    Camera,
    Check,
    ClipboardCopy,
    Code,
    CodeXml,
    Columns2,
    Compass,
    Download,
    Eye,
    FileCode,
    FileJson,
    FileText,
    FolderOpen,
    GitBranch,
    ImageOff,
    Layers,
    Link2,
    Maximize2,
    MessageSquare,
    MonitorSmartphone,
    Play,
    ShieldCheck,
    Square,
    Trash2,
    Upload,
    X,
    Zap,
  } from '@lucide/svelte';
  import { api, fetchTaskText, taskFileUrl } from '../api';
  import { copyAntigravityContext, importScreenIntoTask, runCode, runPlan } from '../commands';
  import AssetInspectorModal from '../components/AssetInspectorModal.svelte';
  import FrameOrganizerModal from '../components/FrameOrganizerModal.svelte';
  import KounterIcon from '../components/KounterIcon.svelte';
  import PrecisionGuidePanel, {
    type GuideStepId,
    type ReadinessIssue,
  } from '../components/PrecisionGuidePanel.svelte';
  import {
    buildFeatureFrameTree,
    effectiveFrameRole,
    effectiveParentId,
    formatStructuredFrameTitle,
    roleBadgeCls,
    roleLabelVi,
  } from '../frameTree';
  import Button from '../components/ui/Button.svelte';
  import CodeViewer from '../components/ui/CodeViewer.svelte';
  import Dialog from '../components/ui/Dialog.svelte';
  import Input from '../components/ui/Input.svelte';
  import Tabs from '../components/ui/Tabs.svelte';
  import Textarea from '../components/ui/Textarea.svelte';
  import { chooseBrowserFiles, copyText, hasNativeDialogs, pickDirectory, pickFiles } from '../native';
  import { dragdrop } from '../stores/dragdrop.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { DocCategory, FrameRole, Screen, ScreenProgressStatus, Task } from '../types';
  import { cx, errMessage, formatKb, isImeComposing, screenSize } from '../utils';

  let { task }: { task: Task } = $props();

  type DocTab = 'tlnv' | 'api' | 'prompt';
  type CodeTab = 'summary' | 'html' | 'css' | 'ir' | 'variants';
  type GuideMode = 'guided' | 'fast';
  type StepHealth = 'ok' | 'warn' | 'blocker' | 'idle';

  const codeFiles: Record<CodeTab, string> = {
    summary: 'design-summary.md',
    html: 'raw.html',
    css: 'raw.css',
    ir: 'design-ir.json',
    variants: 'component-variants.json',
  };

  let guideMode = $state<GuideMode>('guided');
  let activeGuideStep = $state<GuideStepId>(1);
  let docTab = $state<DocTab>('tlnv');
  let codeOpen = $state(false);
  let compareStates = $state(false);
  let codeTab = $state<CodeTab>('summary');
  let code = $state('');
  let showPathInput = $state(false);
  let pathValue = $state('');
  let htmlDragOver = $state(false);
  let uploading = $state(false);
  let copyingCtx = $state(false);
  let previewOpen = $state(false);
  let previewLoading = $state(false);
  let previewPrompt = $state('');
  let organizerOpen = $state(false);
  let exportOpen = $state(false);

  const screens = $derived(task.screens ?? []);
  const screen = $derived<Screen | null>(tasks.selectedScreen);
  const frameTree = $derived(buildFeatureFrameTree(screens));

  const primaryScreens = $derived(frameTree.screens.map((b) => b.screen));

  const activeBranch = $derived(
    screen
      ? frameTree.screens.find((b) => b.allIds.includes(screen.id)) ?? frameTree.screens[0] ?? null
      : frameTree.screens[0] ?? null,
  );

  const activeSharedBranch = $derived(
    screen
      ? frameTree.sharedComponents.find(
          (sc) => sc.component.id === screen.id || sc.variants.some((v) => v.id === screen.id),
        ) ?? null
      : null,
  );

  const activePrimary = $derived<Screen | null>(
    activeSharedBranch ? activeSharedBranch.component : (activeBranch?.screen ?? primaryScreens[0] ?? null),
  );

  const curScreenRole = $derived<FrameRole>(screen ? effectiveFrameRole(screen) : 'screen');
  const curScreenIsComp = $derived(curScreenRole === 'component' || curScreenRole === 'shared-component');
  const definedScreenNames = $derived.by<string[]>(() => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const s of screens) {
      const sn = (s.screenName ?? '').trim();
      if (!sn) continue;
      const key = sn.toLowerCase();
      if (!seen.has(key)) {
        seen.add(key);
        out.push(sn);
      }
    }
    return out;
  });

  function saveTypedScreenName(targetScreen: Screen, nextScreenNameRaw: string): void {
    const sn = nextScreenNameRaw.trim();
    const isComp = curScreenIsComp;
    let nextParentId = '';
    let nextRole: FrameRole = isComp ? 'component' : 'screen';
    if (sn) {
      const matchRoot = screens.find(
        (other) =>
          other.id !== targetScreen.id &&
          (other.screenName ?? '').trim().toLowerCase() === sn.toLowerCase() &&
          effectiveFrameRole(other) === 'screen',
      );
      if (matchRoot) {
        nextParentId = matchRoot.id;
        nextRole = isComp ? 'component' : 'state';
      }
    }
    const nextName = formatStructuredFrameTitle({
      ...targetScreen,
      screenName: sn,
      frameRole: nextRole,
    });
    void tasks.saveScreenPatch(targetScreen.id, {
      screenName: sn,
      name: nextName,
      frameRole: nextRole,
      parentScreenId: nextParentId,
      stateOfScreenId: nextParentId,
      included: true,
    });
  }

  function saveQuickMeta(
    targetScreen: Screen,
    patch: { stateLabel?: string; componentName?: string; displayCondition?: string },
  ): void {
    const merged: Screen = { ...targetScreen, ...patch };
    const nextName = formatStructuredFrameTitle(merged);
    void tasks.saveScreenPatch(targetScreen.id, { ...patch, name: nextName });
  }

  function toggleSelectedScreenComponent(targetScreen: Screen): void {
    const nextComp = !curScreenIsComp;
    const pid = effectiveParentId(targetScreen);
    let nextRole: FrameRole = 'screen';
    if (nextComp) {
      nextRole = pid ? 'component' : 'shared-component';
    } else if (pid) {
      nextRole = 'state';
    }
    const nextName = formatStructuredFrameTitle({ ...targetScreen, frameRole: nextRole });
    void tasks.saveScreenPatch(targetScreen.id, { frameRole: nextRole, name: nextName, included: true });
  }

  const groupStates = $derived.by<Screen[]>(() => {
    if (activeSharedBranch) {
      return [activeSharedBranch.component, ...activeSharedBranch.variants];
    }
    if (activeBranch) {
      return [
        activeBranch.screen,
        ...activeBranch.states,
        ...activeBranch.responsives,
        ...activeBranch.components.flatMap((cb) => [cb.component, ...cb.variants]),
      ];
    }
    return [];
  });

  function subPillDot(s: Screen, idx: number): string {
    if (idx === 0) return 'bg-success';
    const r = effectiveFrameRole(s);
    if (r === 'component' || r === 'shared-component') return 'bg-indigo';
    if (r === 'responsive') return 'bg-warning';
    return 'bg-orchid';
  }

  function subPillLabel(s: Screen, idx: number): string {
    if (idx === 0) return `Gốc: ${s.stateLabel?.trim() || 'Mặc định'}`;
    const r = effectiveFrameRole(s);
    if (r === 'component') return `Comp: ${s.componentName?.trim() || s.name}`;
    if (r === 'responsive') return `Resp: ${s.stateLabel?.trim() || s.name}`;
    return s.stateLabel?.trim() || s.name;
  }

  const linkableParents = $derived<Screen[]>(
    screen
      ? screens.filter((p) => {
          if (p.id === screen.id) return false;
          const r = effectiveFrameRole(p);
          return r === 'screen' || r === 'component' || r === 'shared-component';
        })
      : [],
  );

  const capturedLiveCount = $derived(screens.filter((s) => Boolean(s.hasLivePreview)).length);

  function openParityStudio(sid?: string | null): void {
    ui.liveInitialScreenId = sid ?? null;
    ui.setTab('live');
  }

  const includedCount = $derived(screens.filter((s) => s.included !== false).length);
  const totalAssets = $derived(screens.reduce((acc, s) => acc + (s.assets?.length ?? 0), 0));
  const totalExportedAssets = $derived(screens.reduce((acc, s) => acc + (s.exportedAssets?.length ?? 0), 0));
  const screenExported = $derived(screen?.exportedAssets ?? []);
  const running = $derived(task.status === 'running');
  const bridgeOnline = $derived(ui.bridge === 'online');

  const tlnvFiles = $derived(task.tlnvFiles ?? []);
  const apiFiles = $derived(task.apiFiles ?? []);
  const totalDocs = $derived(tlnvFiles.length + apiFiles.length);
  const activeDocCategory = $derived<DocCategory>(docTab === 'api' ? 'api' : 'tlnv');
  const activeDocFiles = $derived(docTab === 'api' ? apiFiles : tlnvFiles);
  const dropHighlighted = $derived(htmlDragOver || (docTab !== 'prompt' && dragdrop.hover === activeDocCategory));

  const hasFigmaScreens = $derived(includedCount > 0);
  const hasFigmaData = $derived(totalAssets > 0 || screens.some((s) => (s.rawHtmlLength ?? 0) > 0));
  const hasRepoPath = $derived(Boolean(task.repoPath?.trim()));
  const matchedPrimaryCount = $derived(
    primaryScreens.filter((s) => s.progressStatus === 'matched').length,
  );

  function isMessyFrameName(name: string): boolean {
    const trimmed = name.trim();
    if (!trimmed) return true;
    const lower = trimmed.toLowerCase();
    if (lower === 'screen' || lower === 'untitled' || lower === 'copy') return true;
    return /^(frame|group|rectangle|vector|component|instance|slice|section|screen|artboard|desktop|mobile|iphone|macbook)\s*[-_#]?\s*\d*$/i.test(
      trimmed,
    );
  }

  const messyNamesCount = $derived(screens.filter((s) => isMessyFrameName(s.name)).length);
  const needsClustering = $derived(screens.length >= 6 && primaryScreens.length === screens.length);
  const missingRoutesCount = $derived(primaryScreens.filter((s) => !s.routeHint?.trim()).length);
  const childVariantsCount = $derived(screens.length - primaryScreens.length);
  const missingStateNotesCount = $derived(
    screens.filter((s) => Boolean(s.stateOfScreenId) && !s.stateLabel?.trim() && !s.notes?.trim()).length,
  );
  const hasBehaviorOrDocs = $derived(
    totalDocs > 0 ||
      task.apiMode === 'mock' ||
      task.apiMode === 'existing' ||
      Boolean(task.tlnvNote?.trim() || task.apiNote?.trim() || task.extraPrompt?.trim()),
  );

  // Strict Guided Precision Readiness Gate (Blockers + Warnings -> 0..100%)
  const readinessIssues = $derived.by<ReadinessIssue[]>(() => {
    const list: ReadinessIssue[] = [];
    if (!hasFigmaScreens) {
      list.push({
        severity: 'blocker',
        step: 1,
        title: 'Chưa có màn hình Figma nào được bật',
        detail: 'Gửi Frame từ Figma Plugin hoặc import file .json để bắt đầu.',
        actionLabel: 'Bước 1',
      });
    }
    if (needsClustering) {
      list.push({
        severity: 'blocker',
        step: 1,
        title: `${screens.length} frame đang để rời chưa gom cụm trạng thái`,
        detail: 'Dùng "Tự gom cụm" để nhóm các màn trùng layout (Empty/Modal/Lỗi), tránh AI code trùng lặp.',
        actionLabel: 'Gom cụm',
      });
    }
    if (totalAssets > 0 && totalExportedAssets === 0) {
      list.push({
        severity: 'blocker',
        step: 2,
        title: `Có ${totalAssets} SVG/Assets chưa xuất chuẩn SHA-256 vào Repo`,
        detail: 'Xuất 1 lần qua Trình kiểm duyệt SVG để khử trùng xuyên màn và gắn đường dẫn thật vào Prompt.',
        actionLabel: 'Xuất SVG',
      });
    }
    if (!hasRepoPath) {
      list.push({
        severity: 'blocker',
        step: 3,
        title: 'Chưa chọn thư mục Repo đích',
        detail: 'Chọn Repo để AI quét framework, shared components và xuất assets trực tiếp.',
        actionLabel: 'Chọn Repo',
      });
    }
    if (messyNamesCount > 0) {
      list.push({
        severity: 'warning',
        step: 1,
        title: `${messyNamesCount} frame đặt tên mơ hồ (VD: Frame 123)`,
        detail: 'Đổi tên mô tả chức năng để AI đặt tên component, route và selector rõ ràng.',
        actionLabel: 'Sửa tên',
      });
    }
    if (primaryScreens.length > 0 && missingRoutesCount > 0) {
      list.push({
        severity: 'warning',
        step: 3,
        title: `${missingRoutesCount}/${primaryScreens.length} cụm chính chưa điền Route đích`,
        detail: 'Điền đường dẫn URL để AI đấu nối routing chính xác và hỗ trợ Soi Live App.',
        actionLabel: 'Điền Route',
      });
    }
    if (screens.length > 0 && !hasBehaviorOrDocs) {
      list.push({
        severity: 'warning',
        step: 4,
        title: 'Chưa có TLNV / API Spec hoặc chế độ Mock rõ ràng',
        detail: 'Chọn rõ chế độ API (Spec / Service sẵn có / Tạo Mock) hoặc đính kèm TLNV.',
        actionLabel: 'Bước 4',
      });
    }
    if (childVariantsCount > 0 && missingStateNotesCount > 0) {
      list.push({
        severity: 'warning',
        step: 1,
        title: `${missingStateNotesCount} trạng thái phụ chưa có nhãn hoặc điều kiện chuyển`,
        detail: 'Gắn nhanh nhãn trạng thái (Empty, Modal mở, Lỗi…) để AI nối logic bật/tắt chuẩn.',
        actionLabel: 'Gắn nhãn',
      });
    }
    return list;
  });

  const readinessBlockerCount = $derived(readinessIssues.filter((i) => i.severity === 'blocker').length);

  const readinessPct = $derived.by(() => {
    if (!hasFigmaScreens) {
      let base = 0;
      if (hasRepoPath) base += 15;
      if (totalDocs > 0) base += 10;
      return base;
    }
    let score = 20; // Has Figma screens
    if (!needsClustering) score += 15;
    if (messyNamesCount === 0) score += 5;
    if (totalAssets === 0 || totalExportedAssets > 0) score += 15;
    if (hasRepoPath) score += 15;
    if (primaryScreens.length > 0 && missingRoutesCount === 0) score += 10;
    if (hasBehaviorOrDocs) score += 10;
    if (missingStateNotesCount === 0) score += 10;
    return Math.min(100, score);
  });

  const readinessChecks = $derived([
    { label: 'Màn Figma', ok: hasFigmaScreens && !needsClustering },
    { label: 'SVG chuẩn', ok: hasFigmaData && (totalAssets === 0 || totalExportedAssets > 0) },
    { label: 'Repo đích', ok: hasRepoPath },
    { label: 'Route / Spec', ok: hasBehaviorOrDocs && missingRoutesCount === 0 },
  ]);

  function stepHealth(step: GuideStepId): StepHealth {
    if (step === 5) {
      if (readinessBlockerCount > 0) return 'blocker';
      if (readinessIssues.length > 0) return 'warn';
      return hasFigmaScreens ? 'ok' : 'idle';
    }
    if (step === 6) {
      if (primaryScreens.length === 0) return 'idle';
      if (matchedPrimaryCount === primaryScreens.length) return 'ok';
      return readinessBlockerCount > 0 ? 'warn' : 'idle';
    }
    const stepIssues = readinessIssues.filter((i) => i.step === step);
    if (stepIssues.some((i) => i.severity === 'blocker')) return 'blocker';
    if (stepIssues.length > 0) return 'warn';
    if (step === 1) return hasFigmaScreens ? 'ok' : 'idle';
    if (step === 2) return totalAssets > 0 && totalExportedAssets > 0 ? 'ok' : 'idle';
    if (step === 3) return hasRepoPath ? 'ok' : 'idle';
    return hasBehaviorOrDocs ? 'ok' : 'idle';
  }

  function stepHealthDot(health: StepHealth): string {
    if (health === 'ok') return 'bg-success';
    if (health === 'blocker') return 'bg-danger';
    if (health === 'warn') return 'bg-warning';
    return 'bg-subtle/45';
  }

  function progressDotClass(status: ScreenProgressStatus | undefined): string {
    if (status === 'matched') return 'bg-success';
    if (status === 'verified') return 'bg-warning';
    if (status === 'coded') return 'bg-orchid';
    return '';
  }

  function bridgeDotClass(isRunning: boolean, isOnline: boolean): string {
    if (isRunning) return 'bg-orchid shadow-[0_0_10px_var(--accent)] animate-pulse';
    if (isOnline) return 'bg-success shadow-[0_0_8px_var(--success)]';
    return 'bg-warning';
  }

  function selectGuideStep(step: GuideStepId): void {
    guideMode = 'guided';
    activeGuideStep = step;
  }

  const refUrl = $derived(
    screen?.hasReferencePng
      ? taskFileUrl(task.id, `screens/${screen.id}/reference.png`, screen.updatedAt || task.updatedAt)
      : '',
  );

  const compareBaseScreen = $derived<Screen | null>(
    activePrimary && screen && screen.id !== activePrimary.id
      ? activePrimary
      : (groupStates.length > 1 ? groupStates[1] : null),
  );

  const compareRefUrl = $derived(
    compareBaseScreen?.hasReferencePng
      ? taskFileUrl(
          task.id,
          `screens/${compareBaseScreen.id}/reference.png`,
          compareBaseScreen.updatedAt || task.updatedAt,
        )
      : '',
  );

  $effect(() => {
    if (!codeOpen || !screen) return;
    const scr = screen;
    const rel = codeFiles[codeTab];
    const taskId = task.id;
    void scr.updatedAt;
    let cancelled = false;
    code = '';
    fetchTaskText(taskId, `screens/${scr.id}/${rel}`)
      .then((txt) => {
        if (!cancelled) {
          const LIMIT = 40000;
          if (txt.length > LIMIT) {
            code = `${txt.slice(0, LIMIT)}\n\n/* ... Đã rút gọn hiển thị (${formatKb(txt.length)} tổng, chỉ hiện 40KB đầu) ... */`;
          } else {
            code = txt;
          }
        }
      })
      .catch(() => {
        if (!cancelled) code = `// Chưa có file ${rel} cho màn hình này.`;
      });
    return () => {
      cancelled = true;
    };
  });

  async function pickRepoQuick(): Promise<void> {
    if (!hasNativeDialogs) {
      ui.settingsOpen = true;
      return;
    }
    const picked = await pickDirectory(task.repoPath);
    if (picked && picked !== task.repoPath) await tasks.savePatch({ repoPath: picked });
  }

  async function handleCopyContext(): Promise<void> {
    if (copyingCtx) return;
    copyingCtx = true;
    try {
      await copyAntigravityContext('accept-edits');
    } finally {
      copyingCtx = false;
    }
  }

  async function openContextPreview(): Promise<void> {
    previewOpen = true;
    previewLoading = true;
    previewPrompt = '';
    try {
      const res = await api<{ ok: boolean; prompt: string }>(`/api/tasks/${task.id}/agent-preview-prompt`, {
        method: 'POST',
        body: { mode: 'accept-edits', followupPrompt: '', resetConversation: true },
      });
      previewPrompt = res.prompt;
    } catch (err) {
      previewPrompt = `// Không thể dựng Context: ${errMessage(err)}`;
    } finally {
      previewLoading = false;
    }
  }

  async function copyPreviewPrompt(): Promise<void> {
    if (!previewPrompt) return;
    await copyText(previewPrompt);
    toasts.success('Đã copy trọn bộ Context cho Antigravity!', {
      category: 'antigravity',
      title: 'Antigravity Context',
    });
  }

  async function chooseDocs(): Promise<void> {
    const category = activeDocCategory;
    const isTlnv = category === 'tlnv';
    uploading = true;
    try {
      if (hasNativeDialogs) {
        const paths = await pickFiles({
          multiple: true,
          filters: isTlnv
            ? [{ name: 'Tài liệu đặc tả (.md, .docx, .txt)', extensions: ['md', 'markdown', 'docx', 'txt'] }]
            : [{ name: 'API Spec (.json, .yaml, .yml, .md, .txt)', extensions: ['json', 'yaml', 'yml', 'md', 'txt'] }],
        });
        if (paths.length > 0) await tasks.addLocalDocPaths(category, paths);
      } else {
        const chosen = await chooseBrowserFiles(
          isTlnv ? '.md,.markdown,.docx,.txt,text/markdown' : '.json,.yaml,.yml,.md,.txt',
          true,
        );
        await tasks.uploadDocFiles(category, chosen);
      }
    } finally {
      uploading = false;
    }
  }

  async function attachPath(): Promise<void> {
    const ok = await tasks.addLocalDocPaths(activeDocCategory, [pathValue]);
    if (ok) {
      pathValue = '';
      showPathInput = false;
    }
  }

  function onDrop(e: DragEvent): void {
    e.preventDefault();
    htmlDragOver = false;
    const dropped = Array.from(e.dataTransfer?.files ?? []);
    if (dropped.length > 0) void tasks.uploadDocFiles(activeDocCategory, dropped);
  }
</script>

<div class="flex min-h-0 flex-col gap-3 min-[1180px]:h-full">
  <!-- TOP PINNED 6-STEP GUIDED PRECISION STEPPER BAR -->
  <nav
    aria-label="Quy trình chuẩn hóa Input Figma → Code"
    class="clay-card flex shrink-0 flex-wrap items-center justify-between gap-2 px-3 py-2"
  >
    <div class="flex min-w-0 flex-1 flex-wrap items-center gap-1">
      {#each [
        { id: 1 as GuideStepId, label: '1. Figma', badge: `${includedCount}/${screens.length}` },
        { id: 2 as GuideStepId, label: '2. SVG', badge: totalExportedAssets > 0 ? `${totalExportedAssets}` : `${totalAssets}` },
        { id: 3 as GuideStepId, label: '3. Repo', badge: hasRepoPath ? 'OK' : '!' },
        { id: 4 as GuideStepId, label: '4. Nghiệp vụ', badge: totalDocs > 0 ? `${totalDocs}` : '' },
        { id: 5 as GuideStepId, label: '5. Độ chuẩn', badge: `${readinessPct}%` },
        { id: 6 as GuideStepId, label: '6. Code', badge: primaryScreens.length > 0 ? `${matchedPrimaryCount}/${primaryScreens.length}` : '' },
      ] as step (step.id)}
        {@const active = guideMode === 'guided' && activeGuideStep === step.id}
        {@const health = stepHealth(step.id)}
        <button
          type="button"
          onclick={() => selectGuideStep(step.id)}
          aria-current={active ? 'step' : undefined}
          class={cx(
            'inline-flex h-7.5 items-center gap-1 rounded-full border px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
            active
              ? 'glass-seg-active'
              : 'border-line/80 bg-surface-2/60 text-muted hover:border-accent/45 hover:text-fg-strong',
          )}
        >
          <span class={cx('size-1.5 shrink-0 rounded-full', stepHealthDot(health))} aria-hidden="true"></span>
          <span>{step.label}</span>
          {#if step.badge}
            <span class="rounded-full bg-surface/80 px-1.5 font-mono text-[9.5px] text-subtle tabular-nums">
              {step.badge}
            </span>
          {/if}
        </button>
      {/each}
    </div>

    <div class="flex shrink-0 items-center gap-1.5">
      <button
        type="button"
        disabled={screens.length === 0}
        onclick={() => openParityStudio(null)}
        title="Mở Trung tâm Soi Live Toàn Bộ (Chụp tất cả Route / Chụp tab đang mở / Heatmap % khớp)"
        class="inline-flex h-7.5 items-center gap-1 rounded-full border border-accent/45 bg-accent-soft px-2.5 text-[11px] font-semibold text-lavender whitespace-nowrap transition-colors hover:border-accent hover:text-fg-strong disabled:opacity-45"
      >
        <Camera size={11.5} aria-hidden="true" />
        <span>Soi Live</span>
        {#if capturedLiveCount > 0}
          <span class="rounded-full bg-surface/85 px-1.5 font-mono text-[9.5px] text-success tabular-nums">
            {capturedLiveCount}/{screens.length}
          </span>
        {/if}
      </button>

      <div
        class="clay-well inline-flex rounded-full p-0.5 text-[11px]"
        role="group"
        aria-label="Chế độ chuẩn bị ngữ cảnh"
      >
        <button
          type="button"
          aria-pressed={guideMode === 'guided'}
          onclick={() => (guideMode = 'guided')}
          class={cx(
            'inline-flex h-7 items-center gap-1 rounded-full border px-2.5 font-medium whitespace-nowrap transition-colors',
            guideMode === 'guided' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
          )}
        >
          <Compass size={11.5} aria-hidden="true" /> Hướng dẫn
        </button>
        <button
          type="button"
          aria-pressed={guideMode === 'fast'}
          onclick={() => (guideMode = 'fast')}
          class={cx(
            'inline-flex h-7 items-center gap-1 rounded-full border px-2.5 font-medium whitespace-nowrap transition-colors',
            guideMode === 'fast' ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
          )}
        >
          <Zap size={11.5} aria-hidden="true" /> Nhanh
        </button>
      </div>

      <button
        type="button"
        onclick={() => ui.openAgentDrawer()}
        title="Mở Antigravity Chat"
        class="inline-flex h-8 items-center gap-1.5 rounded-full border border-line bg-surface-2/80 px-2.5 text-[11px] font-medium text-fg transition-colors hover:border-accent/55 hover:text-fg-strong"
      >
        <span class={cx('size-1.5 rounded-full', bridgeDotClass(running, bridgeOnline))} aria-hidden="true"></span>
        <KounterIcon name="antigravity" size={13} active />
        <span class="hidden sm:inline">Chat</span>
      </button>
    </div>
  </nav>

  <!-- MAIN BENTO SPLIT: Left Figma Blueprint Clay Vault + Right Guided Precision / Fast Companion & Docs -->
  <div class="grid min-h-0 flex-1 grid-cols-1 gap-3 min-[1080px]:grid-cols-[minmax(0,1.28fr)_minmax(390px,1fr)]">
    <!-- LEFT BENTO CARD: Figma Screens & Preview -->
    <section class="clay-card flex min-h-0 flex-col overflow-hidden">
      <header class="flex flex-wrap items-center justify-between gap-2.5 border-b border-line px-5 py-3.5">
        <div class="min-w-0">
          <span class="text-2xs font-medium text-muted">Thiết kế chuẩn 100% từ Figma</span>
          <div class="mt-0.5 flex items-baseline gap-2">
            <h2 class="truncate text-[16.5px] font-semibold tracking-tight text-fg-strong">
              {screen ? screen.name : 'Chưa có màn hình Figma'}
            </h2>
            {#if screen}
              <span class="font-mono text-2xs text-subtle">{screenSize(screen)}</span>
            {/if}
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-1.5">
          {#each frameTree.screens as br, idx (br.screen.id)}
            {@const s = br.screen}
            {@const active = !activeSharedBranch && s.id === activePrimary?.id}
            {@const subCnt = br.allIds.length - 1}
            {@const pDot = progressDotClass(s.progressStatus)}
            <button
              type="button"
              onclick={() => tasks.selectScreen(s.id)}
              title={s.name}
              class={cx(
                'inline-flex h-7.5 max-w-[185px] items-center gap-1.5 rounded-full border px-3 text-[12px] font-medium transition-colors',
                active
                  ? 'border-accent/50 bg-accent-soft text-fg-strong shadow-[0_0_14px_-4px_var(--glass-glow)]'
                  : 'border-transparent text-muted hover:border-line hover:bg-surface-2 hover:text-fg',
                s.included === false && 'opacity-50',
              )}
            >
              {#if pDot}
                <span class={cx('size-1.5 shrink-0 rounded-full', pDot)} aria-hidden="true"></span>
              {/if}
              <span class="truncate">{frameTree.screens.length > 4 ? `Màn ${idx + 1}` : s.name}</span>
              {#if subCnt > 0}
                <span class="shrink-0 whitespace-nowrap rounded-full bg-surface-3 px-1.5 font-mono text-[10px] leading-4 text-lavender">
                  {br.allIds.length} fr
                </span>
              {/if}
            </button>
          {/each}

          {#if frameTree.sharedComponents.length > 0}
            <button
              type="button"
              onclick={() => tasks.selectScreen(frameTree.sharedComponents[0].component.id)}
              class={cx(
                'inline-flex h-7.5 items-center gap-1.5 rounded-full border px-2.5 text-[11.5px] font-medium transition-colors',
                activeSharedBranch
                  ? 'border-success/55 bg-success-soft text-success'
                  : 'border-success/30 bg-success-soft/35 text-success/90 hover:border-success/55',
              )}
            >
              <span>Dùng chung</span>
              <span class="rounded-full bg-surface/80 px-1.5 font-mono text-[10px] leading-4">
                {frameTree.sharedComponents.length}
              </span>
            </button>
          {/if}

          {#if screens.length > 0}
            <button
              type="button"
              onclick={() => (organizerOpen = true)}
              title="Mở bảng Tổ chức 23 Frame → Màn hình / Component / Trạng thái"
              class="inline-flex h-7.5 items-center gap-1 rounded-full border border-accent/40 bg-accent-soft/75 px-2.5 text-[11.5px] font-medium text-lavender transition-colors hover:border-accent hover:text-fg-strong"
            >
              <GitBranch size={12} aria-hidden="true" /> Tổ chức cây ({screens.length})
            </button>
          {/if}

          <button
            type="button"
            onclick={importScreenIntoTask}
            title="Import thêm màn hình (.json)"
            class="inline-flex h-7.5 items-center gap-1 rounded-full border border-line bg-surface-2/80 px-3 text-[11.5px] font-medium text-muted transition-colors hover:border-accent/45 hover:text-fg-strong"
          >
            <FileJson size={12} class="text-orchid" /> + Thêm
          </button>
        </div>
      </header>

      {#if screen && groupStates.length > 1}
        <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-surface-2/40 px-5 py-2">
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="mr-0.5 inline-flex items-center gap-1 text-[11px] font-medium text-muted">
              <Layers size={12} class="text-orchid" /> Nhánh ({groupStates.length}):
            </span>
            {#each groupStates as st, stIdx (st.id)}
              {@const isCurState = st.id === screen.id}
              <button
                type="button"
                onclick={() => tasks.selectScreen(st.id)}
                title={`${roleLabelVi(effectiveFrameRole(st))}: ${st.name}`}
                class={cx(
                  'inline-flex h-6.5 max-w-[190px] items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
                  isCurState
                    ? 'border-accent/55 bg-accent-soft text-lavender'
                    : 'border-line bg-surface/60 text-muted hover:border-line-strong hover:text-fg',
                )}
              >
                <span class={cx('size-1.5 shrink-0 rounded-full', subPillDot(st, stIdx))}></span>
                <span class="truncate">{subPillLabel(st, stIdx)}</span>
              </button>
            {/each}
          </div>

          <button
            type="button"
            onclick={() => (compareStates = !compareStates)}
            class={cx(
              'inline-flex h-6.5 items-center gap-1 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
              compareStates
                ? 'border-accent/55 bg-accent-soft text-lavender'
                : 'border-line bg-surface/60 text-muted hover:text-fg',
            )}
          >
            <Columns2 size={12} /> So sánh 2 trạng thái
          </button>
        </div>
      {/if}

      {#if !screen}
        <div class="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
          <span class="flex size-14 items-center justify-center rounded-full border border-accent/30 bg-accent-soft text-orchid">
            <MonitorSmartphone size={24} strokeWidth={1.6} />
          </span>
          <div class="max-w-md text-[13px] leading-relaxed text-muted">
            Chọn Frame trên <b class="text-fg-strong">Figma Desktop</b> rồi bấm <b class="text-fg-strong">Gửi sang Kounter</b> từ Plugin, hoặc import file <code class="font-mono text-lavender">.json</code>.
          </div>
          <Button size="sm" variant="soft" icon={FileJson} onclick={importScreenIntoTask}>
            Import màn hình Figma (.json)
          </Button>
        </div>
      {:else}
        <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4">
          <div class="clay-well group relative flex min-h-[230px] flex-1 items-center justify-center overflow-hidden">
            {#if compareStates && compareRefUrl && refUrl && compareBaseScreen}
              <div class="grid size-full grid-cols-2 gap-2.5 p-2.5">
                <button
                  type="button"
                  onclick={() => ui.openLightbox(refUrl)}
                  class="flex min-h-0 flex-col items-center justify-center gap-1.5 rounded-[12px] border border-accent/40 bg-black/35 p-2"
                  title="Đang chọn — bấm để phóng to"
                >
                  <span class="text-[10.5px] font-medium text-lavender">
                    Đang xem: {screen.stateLabel?.trim() || screen.name}
                  </span>
                  <img src={refUrl} alt={screen.name} class="max-h-full min-h-0 max-w-full rounded object-contain" />
                </button>
                <button
                  type="button"
                  onclick={() => ui.openLightbox(compareRefUrl)}
                  class="flex min-h-0 flex-col items-center justify-center gap-1.5 rounded-[12px] border border-line bg-black/35 p-2"
                  title="Đối chiếu — bấm để phóng to"
                >
                  <span class="text-[10.5px] font-medium text-muted">
                    Đối chiếu: {compareBaseScreen.stateLabel?.trim() || compareBaseScreen.name}
                  </span>
                  <img src={compareRefUrl} alt={compareBaseScreen.name} class="max-h-full min-h-0 max-w-full rounded object-contain" />
                </button>
              </div>
            {:else if refUrl}
              <button
                type="button"
                onclick={() => ui.openLightbox(refUrl)}
                class="flex size-full items-center justify-center p-2.5"
                title="Bấm để phóng to"
              >
                <img src={refUrl} alt={screen.name} class="max-h-full max-w-full rounded-lg object-contain transition-transform duration-200 group-hover:scale-[1.01]" />
              </button>
            {:else}
              <div class="flex flex-col items-center gap-2 text-2xs text-subtle">
                <ImageOff size={20} /> Chưa có ảnh reference.png
              </div>
            {/if}

            <div class="absolute top-2.5 left-2.5 flex items-center gap-1.5">
              <button
                type="button"
                onclick={() => tasks.saveScreenPatch(screen.id, { included: screen.included === false })}
                class={cx(
                  'inline-flex h-7 items-center gap-1.5 rounded-full border px-3 text-[11px] font-medium shadow-sm backdrop-blur-md transition-colors',
                  screen.included !== false
                    ? 'border-accent/55 bg-surface/92 text-fg-strong hover:border-accent dark:bg-[#111115]/88 dark:text-white'
                    : 'border-line-strong bg-surface/88 text-muted hover:text-fg-strong dark:bg-[#111115]/80',
                )}
              >
                <Check size={12} aria-hidden="true" class={screen.included !== false ? 'text-orchid' : 'opacity-40'} />
                {screen.included !== false ? 'Đưa vào Context' : 'Đang bỏ qua'}
              </button>
            </div>

            <div class="absolute top-2.5 right-2.5 flex items-center gap-1.5">
              {#if refUrl}
                <button
                  type="button"
                  onclick={() => openParityStudio(screen.id)}
                  title="Mở Trung tâm Soi Live Toàn Bộ tại frame này"
                  class="inline-flex h-7 items-center gap-1.5 rounded-full border border-accent/55 bg-surface/92 px-2.5 text-[11px] font-medium text-fg-strong shadow-sm backdrop-blur-md transition-colors hover:border-accent hover:bg-accent hover:text-white dark:bg-[#111115]/88 dark:text-lavender"
                >
                  {#if screen.hasLivePreview}
                    <span class="size-1.5 rounded-full bg-success" aria-hidden="true"></span>
                  {/if}
                  <Camera size={11} aria-hidden="true" class="text-orchid group-hover:text-current" />
                  {#if screen.liveDiffPct !== undefined}
                    Soi Live ({screen.liveDiffPct.toFixed(0)}%)
                  {:else}
                    Soi Live
                  {/if}
                </button>
                <button
                  type="button"
                  onclick={() => ui.openLightbox(refUrl)}
                  class="inline-flex h-7 items-center gap-1 rounded-full border border-line-strong bg-surface/92 px-2.5 text-[11px] font-medium text-fg-strong opacity-0 shadow-sm backdrop-blur-md transition-[opacity,border-color,color] group-hover:opacity-100 group-focus-within:opacity-100 hover:border-accent/60 focus-visible:opacity-100 dark:bg-[#0e162a]/90 dark:text-white"
                >
                  <Maximize2 size={11} aria-hidden="true" /> Phóng to
                </button>
              {/if}
              <button
                type="button"
                onclick={() => tasks.deleteScreen(screen)}
                title="Xóa màn hình"
                aria-label="Xóa màn hình"
                class="flex size-7 items-center justify-center rounded-full border border-line-strong bg-surface/92 text-muted opacity-0 shadow-sm backdrop-blur-md transition-[opacity,border-color,color] group-hover:opacity-100 group-focus-within:opacity-100 hover:border-danger/60 hover:text-danger focus-visible:opacity-100 dark:bg-[#0e162a]/90"
              >
                <Trash2 size={12} aria-hidden="true" />
              </button>
            </div>
          </div>

          {#key screen.id}
            <div class="flex shrink-0 flex-col gap-2">
              <div class="grid grid-cols-1 gap-2 min-[720px]:grid-cols-3">
                <Input
                  inputSize="sm"
                  value={screen.name}
                  title={screen.name}
                  placeholder="Tên màn hình / Component"
                  aria-label="Tên màn hình"
                  onchange={(e) => tasks.saveScreenPatch(screen.id, { name: e.currentTarget.value.trim() || 'Screen' })}
                />
                <Input
                  inputSize="sm"
                  mono
                  value={screen.routeHint ?? ''}
                  title={screen.routeHint || 'Route đích (VD: /oa/employees)'}
                  placeholder="Route (VD: /oa/employees)"
                  aria-label="Route đích"
                  onchange={(e) => tasks.saveScreenPatch(screen.id, { routeHint: e.currentTarget.value.trim() })}
                />
                <Input
                  inputSize="sm"
                  value={screen.notes ?? ''}
                  title={screen.notes || ''}
                  placeholder="Mô tả / ghi chú cho frame này…"
                  aria-label="Mô tả frame"
                  onchange={(e) => tasks.saveScreenPatch(screen.id, { notes: e.currentTarget.value })}
                />
              </div>

              <div class="flex flex-col gap-2 rounded-[11px] border border-line bg-surface-2/45 p-2">
                <div class="grid grid-cols-1 gap-2 min-[720px]:grid-cols-[minmax(0,1fr)_minmax(0,0.9fr)_auto]">
                  <div class="flex items-center gap-1.5">
                    <span class="shrink-0 text-[11px] font-medium text-muted">Tên Màn:</span>
                    <input
                      type="text"
                      list="kounter-defined-screen-names"
                      value={screen.screenName ?? ''}
                      placeholder="Tự nhập tên Màn hình (VD: Quản lý gói…)"
                      aria-label="Tên Màn hình"
                      onchange={(e) => saveTypedScreenName(screen, e.currentTarget.value)}
                      class="ctl h-7 min-w-0 flex-1 px-2 text-[11.5px]"
                    />
                    <datalist id="kounter-defined-screen-names">
                      {#each definedScreenNames as sn (sn)}
                        <option value={sn}></option>
                      {/each}
                    </datalist>
                  </div>

                  <Input
                    inputSize="sm"
                    value={screen.stateLabel ?? ''}
                    placeholder="Trạng thái (VD: Có data, Lỗi, Tìm kiếm rỗng…)"
                    aria-label="Trạng thái của frame"
                    onchange={(e) => saveQuickMeta(screen, { stateLabel: e.currentTarget.value.trim() })}
                  />

                  <button
                    type="button"
                    disabled={curScreenRole === 'reference'}
                    onclick={() => toggleSelectedScreenComponent(screen)}
                    class={cx(
                      'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-[8px] border px-2.5 text-[11px] font-medium transition-colors disabled:opacity-45',
                      curScreenIsComp
                        ? 'border-indigo/55 bg-indigo-soft text-indigo'
                        : 'border-line bg-surface text-muted hover:text-fg-strong',
                    )}
                    title="Đánh dấu frame này là một Component (Modal / Popup / Drawer / Form con)"
                  >
                    {curScreenIsComp ? '🧩 Là Component' : 'Không phải Component'}
                  </button>
                </div>

                {#if curScreenIsComp}
                  <div class="grid grid-cols-1 gap-2 min-[720px]:grid-cols-[minmax(0,0.65fr)_minmax(0,1.35fr)]">
                    <Input
                      inputSize="sm"
                      value={screen.componentName ?? ''}
                      placeholder="Tên Component (VD: Modal confirm hủy gói)"
                      aria-label="Tên Component"
                      onchange={(e) => saveQuickMeta(screen, { componentName: e.currentTarget.value.trim() })}
                    />
                    <Input
                      inputSize="sm"
                      value={screen.displayCondition ?? ''}
                      placeholder="Hiển thị khi nào? (VD: Khi bấm nút Hủy gói trên dòng đang hoạt động)"
                      aria-label="Điều kiện hiển thị Component"
                      onchange={(e) => saveQuickMeta(screen, { displayCondition: e.currentTarget.value.trim() })}
                    />
                  </div>
                {/if}
              </div>
            </div>
          {/key}

          <div class="shrink-0">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <button
                type="button"
                onclick={() => (codeOpen = !codeOpen)}
                class="inline-flex items-center gap-1.5 text-2xs font-medium text-muted transition-colors hover:text-fg-strong"
              >
                <CodeXml size={13} class="text-orchid" />
                {codeOpen ? 'Ẩn' : 'Xem'} Assets ({screen.assets?.length ?? 0}) &amp; Mã IR Figma
              </button>

              <div class="flex items-center gap-1.5">
                {#if (screen.assets?.length ?? 0) > 0}
                  <button
                    type="button"
                    onclick={() => (exportOpen = true)}
                    class={cx(
                      'inline-flex h-6.5 items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
                      screenExported.length > 0
                        ? 'border-success/40 bg-success-soft text-success hover:bg-success/20'
                        : 'border-accent/40 bg-accent-soft text-lavender hover:border-accent/70 hover:text-fg-strong',
                    )}
                  >
                    <Download size={11} />
                    {screenExported.length > 0 ? `Đã xuất ${screenExported.length} (SHA-256)` : 'Kiểm duyệt & Xuất SVG'}
                  </button>
                {/if}
              </div>
            </div>

            {#if codeOpen}
              <div class="mt-2.5 flex animate-fade-in flex-col gap-2.5">
                {#if (screen.assets?.length ?? 0) > 0}
                  <div class="flex gap-2 overflow-x-auto pb-1">
                    {#each screen.assets ?? [] as a (a.fileName)}
                      {@const url = taskFileUrl(task.id, `screens/${screen.id}/assets/${a.fileName}`, screen.updatedAt)}
                      <button
                        type="button"
                        onclick={() => ui.openLightbox(url)}
                        title={a.fileName}
                        class="flex size-13 shrink-0 items-center justify-center rounded-[10px] border border-line bg-surface-2/80 p-1.5 transition-colors hover:border-accent/50"
                      >
                        <img src={url} alt={a.fileName} loading="lazy" class="max-h-full max-w-full object-contain" />
                      </button>
                    {/each}
                  </div>
                {/if}
                <Tabs
                  variant="pill"
                  ariaLabel="Mã Figma"
                  class="self-start"
                  value={codeTab}
                  onchange={(id) => (codeTab = id)}
                  items={[
                    { id: 'summary', label: 'design-summary.md' },
                    { id: 'html', label: 'raw.html' },
                    { id: 'css', label: 'raw.css' },
                    { id: 'ir', label: 'design-ir.json' },
                    { id: 'variants', label: 'variants.json' },
                  ]}
                />
                <CodeViewer class="h-[200px]" title={codeFiles[codeTab]} content={code} />
              </div>
            {/if}
          </div>
        </div>
      {/if}
    </section>

    <!-- RIGHT BENTO COLUMN: Guided Precision Studio (or Fast Companion) + Reference Docs -->
    <div class="flex min-h-0 flex-col gap-3 min-[1080px]:overflow-y-auto min-[1080px]:pr-0.5">
      {#if guideMode === 'guided'}
        <PrecisionGuidePanel
          {task}
          activeStep={activeGuideStep}
          {primaryScreens}
          {totalAssets}
          exportedAssetsCount={totalExportedAssets}
          readinessScore={readinessPct}
          issues={readinessIssues}
          onstepchange={(step) => (activeGuideStep = step)}
          onopenassets={() => (exportOpen = true)}
          onopenorganizer={() => (organizerOpen = true)}
          onopenparity={(sid) => openParityStudio(sid)}
          onopenparityall={() => openParityStudio(null)}
          onpreviewprompt={openContextPreview}
        />
      {:else}
        <section class="clay-card-hero flex shrink-0 flex-col gap-3.5 p-4.5">
          <div class="flex items-start justify-between gap-3">
            <div class="flex items-center gap-2.5">
              <span class="glass-orb-active flex size-9 shrink-0 items-center justify-center rounded-full">
                <KounterIcon name="antigravity" size={18} active />
              </span>
              <div>
                <h3 class="text-[14.5px] leading-tight font-semibold tracking-tight text-fg-strong">
                  Chuyển ngữ cảnh sang Antigravity
                </h3>
                <p class="mt-0.5 text-[11px] text-muted">Copy hoặc gửi trực tiếp gói Figma &amp; tài liệu</p>
              </div>
            </div>

            <button
              type="button"
              onclick={() => ui.openAgentDrawer()}
              title="Mở Antigravity Chat"
              class="inline-flex h-7 items-center gap-1.5 rounded-full border border-line-strong bg-surface/80 px-2.5 text-[11px] font-medium text-fg transition-colors hover:border-accent/55 hover:text-fg-strong dark:border-white/15 dark:bg-black/30"
            >
              <MessageSquare size={11} aria-hidden="true" class="text-orchid" /> Chat
            </button>
          </div>

          <!-- Diagonal-striped Liquid Glass Context Readiness bar + Harness Checklist -->
          <div class="flex flex-col gap-2">
            <div class="flex items-center gap-2.5">
              <span class="shrink-0 text-[11px] font-medium text-muted">Độ chuẩn Input:</span>
              <div class="h-2.5 flex-1 overflow-hidden rounded-full border border-line-strong bg-surface-2/85 p-[1px] dark:border-white/15 dark:bg-black/40">
                <div
                  class="glass-progress-fill h-full rounded-full transition-[width] duration-300 ease-out"
                  style={`width: ${readinessPct}%;`}
                ></div>
              </div>
              <span class="shrink-0 rounded-full border border-accent/40 bg-accent-soft px-2 py-0.5 font-mono text-[10.5px] font-semibold text-fg-strong tabular-nums">
                {readinessPct}%
              </span>
            </div>

            <div class="flex flex-wrap items-center gap-1.5">
              {#each readinessChecks as item (item.label)}
                <span
                  class={cx(
                    'inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] font-medium transition-colors',
                    item.ok
                      ? 'border-success/35 bg-success-soft text-success'
                      : 'border-line bg-surface/70 text-subtle dark:bg-black/30',
                  )}
                >
                  <Check size={10} class={item.ok ? 'opacity-100' : 'opacity-35'} />
                  {item.label}
                </span>
              {/each}
              {#if readinessBlockerCount > 0}
                <button
                  type="button"
                  onclick={() => selectGuideStep(5)}
                  class="inline-flex items-center gap-1 rounded-full border border-danger/45 bg-danger-soft px-2 py-0.5 text-[10.5px] font-semibold text-danger transition-colors hover:border-danger"
                >
                  <ShieldCheck size={10} aria-hidden="true" /> {readinessBlockerCount} mục cần bổ sung →
                </button>
              {/if}
            </div>
          </div>

          {#if task.repoPath}
            <div
              class="truncate rounded-full border border-line-strong bg-surface/80 px-3 py-1.5 font-mono text-[11px] text-fg dark:border-white/12 dark:bg-black/35 dark:text-lavender/90"
              title={task.repoPath}
            >
              {task.repoPath}
            </div>
          {:else}
            <div class="flex items-center justify-between gap-2 rounded-[12px] border border-warning/40 bg-warning-soft px-3 py-2 text-[11.5px] text-warning">
              <span class="inline-flex min-w-0 items-center gap-1.5">
                <AlertTriangle size={13} class="shrink-0" />
                <span class="truncate">Chưa chọn thư mục Repo đích</span>
              </span>
              <button
                type="button"
                onclick={pickRepoQuick}
                class="inline-flex shrink-0 items-center gap-1 rounded-full border border-warning/45 bg-surface px-2.5 py-0.5 text-[11px] font-medium text-fg-strong hover:border-warning"
              >
                <FolderOpen size={11} /> Chọn Repo…
              </button>
            </div>
          {/if}

          <!-- Primary Companion Actions: Copy Context + Preview Context -->
          <div class="flex items-center gap-2">
            <Button
              variant="primary"
              icon={ClipboardCopy}
              loading={copyingCtx}
              onclick={handleCopyContext}
              class="h-10 flex-1 rounded-[12px] text-[13px]"
            >
              Copy Context cho Antigravity
            </Button>
            <Button
              variant="secondary"
              icon={Eye}
              onclick={openContextPreview}
              title="Kiểm tra nội dung Context trước khi gửi sang Antigravity"
              class="h-10 shrink-0 rounded-[12px] px-3"
            >
              Xem
            </Button>
          </div>

          <!-- Secondary Optional CLI Runner -->
          <div class="grid grid-cols-2 gap-2">
            <Button icon={Play} variant="secondary" size="sm" disabled={running} onclick={runPlan} class="rounded-[10px]">
              Chạy Plan (CLI)
            </Button>
            {#if running}
              <Button icon={Square} variant="danger" size="sm" onclick={() => tasks.stop()} class="rounded-[10px]">
                Dừng CLI
              </Button>
            {:else}
              <Button icon={Code} variant="soft" size="sm" onclick={runCode} class="rounded-[10px]">
                Chạy Code (CLI)
              </Button>
            {/if}
          </div>
        </section>
      {/if}

      <!-- Bottom Right Card: Reference Docs & Prompt -->
      <section class="clay-card flex min-h-[225px] shrink-0 flex-1 flex-col overflow-hidden">
        <header class="flex items-center justify-between gap-2 border-b border-line px-4.5 py-3">
          <h3 class="text-[13.5px] font-semibold tracking-tight text-fg-strong">Tài liệu &amp; Prompt bổ sung</h3>
          <Tabs
            variant="pill"
            ariaLabel="Loại tài liệu"
            value={docTab}
            onchange={(id) => (docTab = id)}
            items={[
              { id: 'tlnv', label: 'Đặc tả', badge: tlnvFiles.length || '' },
              { id: 'api', label: 'API', badge: apiFiles.length || '' },
              { id: 'prompt', label: 'Prompt' },
            ]}
          />
        </header>

        <div class="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4">
          {#if docTab === 'prompt'}
            <Input
              inputSize="sm"
              value={task.tlnvScope}
              placeholder="Phạm vi ưu tiên (bỏ trống nếu làm toàn bộ)…"
              aria-label="Phạm vi ưu tiên"
              onchange={(e) => tasks.savePatch({ tlnvScope: e.currentTarget.value.trim() })}
            />
            <Textarea
              rows={7}
              class="min-h-[130px] flex-1"
              value={task.extraPrompt}
              placeholder="Ghi chú bổ sung gửi kèm cho Antigravity (VD: Dựng Angular 20 trong src/app/features/..., giữ chuẩn i18n vi.json)…"
              aria-label="Yêu cầu bổ sung"
              onchange={(e) => tasks.savePatch({ extraPrompt: e.currentTarget.value })}
            />
          {:else}
            <div class="flex items-center gap-2">
              <button
                type="button"
                data-drop-category={activeDocCategory}
                onclick={chooseDocs}
                ondragover={(e) => {
                  e.preventDefault();
                  htmlDragOver = true;
                }}
                ondragleave={() => (htmlDragOver = false)}
                ondrop={onDrop}
                disabled={uploading}
                class={cx(
                  'flex h-10 flex-1 items-center justify-center gap-2 rounded-[11px] border border-dashed text-[12px] transition-colors',
                  dropHighlighted
                    ? 'border-accent bg-accent-soft text-fg-strong'
                    : 'border-line-strong text-muted hover:border-accent/55 hover:text-fg-strong',
                )}
              >
                <Upload size={14} class="text-orchid" />
                {docTab === 'tlnv' ? 'Đính kèm tài liệu (.md, .docx)' : 'Đính kèm API spec (.json, .yaml)'}
              </button>

              <button
                type="button"
                onclick={() => (showPathInput = !showPathInput)}
                title="Dán đường dẫn file trên máy"
                class={cx(
                  'flex size-10 shrink-0 items-center justify-center rounded-[11px] border transition-colors',
                  showPathInput ? 'border-accent/50 bg-accent-soft text-orchid' : 'border-line bg-surface-2/80 text-muted hover:text-fg-strong',
                )}
              >
                <Link2 size={14} />
              </button>
            </div>

            {#if showPathInput}
              <div class="flex gap-1.5">
                <Input
                  inputSize="sm"
                  mono
                  bind:value={pathValue}
                  placeholder="Dán đường dẫn file rồi nhấn Enter…"
                  onkeydown={(e) => {
                    if (e.key === 'Enter' && !isImeComposing(e)) void attachPath();
                  }}
                />
                <Button size="sm" variant="secondary" disabled={!pathValue.trim()} onclick={attachPath}>Gắn</Button>
              </div>
            {/if}

            {#if activeDocFiles.length > 0}
              <div class="flex flex-col gap-1.5">
                {#each activeDocFiles as f (f.absPath)}
                  <div class="glass-subcard flex items-center gap-2.5 px-3 py-2" title={f.absPath}>
                    {#if docTab === 'tlnv'}
                      <FileText size={14} class="shrink-0 text-orchid" />
                    {:else}
                      <FileCode size={14} class="shrink-0 text-indigo" />
                    {/if}
                    <div class="min-w-0 flex-1">
                      <div class="truncate text-[12px] font-medium text-fg-strong">{f.name}</div>
                      {#if f.sizeBytes}
                        <div class="text-[10.5px] text-subtle">{formatKb(f.sizeBytes)}</div>
                      {/if}
                    </div>
                    <button
                      type="button"
                      aria-label={`Gỡ ${f.name}`}
                      onclick={() => tasks.removeDoc(activeDocCategory, f.absPath)}
                      class="rounded-full p-1 text-subtle transition-colors hover:bg-danger-soft hover:text-danger"
                    >
                      <X size={13} />
                    </button>
                  </div>
                {/each}
              </div>
            {/if}

            {#if docTab === 'tlnv'}
              <Textarea
                rows={4}
                class="min-h-[92px] flex-1"
                value={task.tlnvNote}
                placeholder="Ghi chú nghiệp vụ, edge case hoặc luồng tương tác…"
                aria-label="Ghi chú nghiệp vụ"
                onchange={(e) => tasks.savePatch({ tlnvNote: e.currentTarget.value })}
              />
            {:else}
              <Textarea
                rows={4}
                mono
                class="min-h-[92px] flex-1"
                value={task.apiNote}
                placeholder="Dán nhanh endpoint / JSON payload mẫu tại đây…"
                aria-label="Ghi chú API"
                onchange={(e) => tasks.savePatch({ apiNote: e.currentTarget.value })}
              />
            {/if}
          {/if}
        </div>
      </section>
    </div>
  </div>
</div>

<!-- Liquid Glass Context Packet Preview Modal (Harness Transparency Gate) -->
<Dialog
  open={previewOpen}
  onclose={() => (previewOpen = false)}
  label="Xem trước Context cho Antigravity"
  class="flex max-h-[84vh] w-[780px] max-w-[94vw] flex-col overflow-hidden"
>
  <header class="flex shrink-0 items-center justify-between gap-3 border-b border-line px-5 py-3.5">
    <div class="flex items-center gap-2.5">
      <span class="glass-orb-active flex size-8 items-center justify-center rounded-full">
        <KounterIcon name="antigravity" size={16} active />
      </span>
      <div>
        <h3 class="text-[14px] font-semibold tracking-tight text-fg-strong">Antigravity Context Packet</h3>
        <p class="text-[11px] text-muted">
          {#if previewLoading}
            Đang tổng hợp Figma IR, đường dẫn Assets &amp; đặc tả…
          {:else}
            {formatKb(previewPrompt.length)} · ~{Math.max(1, Math.round(previewPrompt.length / 4)).toLocaleString()} tokens ước tính
          {/if}
        </p>
      </div>
    </div>
    <div class="flex items-center gap-2">
      <Button size="sm" variant="primary" icon={ClipboardCopy} disabled={previewLoading || !previewPrompt} onclick={copyPreviewPrompt}>
        Copy tất cả
      </Button>
      <button
        type="button"
        aria-label="Đóng"
        onclick={() => (previewOpen = false)}
        class="flex size-7 items-center justify-center rounded-full border border-line bg-surface-2/70 text-subtle transition-colors hover:text-fg-strong"
      >
        <X size={14} />
      </button>
    </div>
  </header>
  <div class="min-h-0 flex-1 overflow-hidden p-4">
    <CodeViewer
      class="h-[58vh]"
      title={`context-${task.id}.md`}
      content={previewLoading ? 'Đang dựng Context Packet…' : previewPrompt}
      wrap
      copyLabel="Sao chép"
      oncopy={copyPreviewPrompt}
    />
  </div>
</Dialog>

<!-- 3-Level Frame Organizer Modal (23 Frames -> Screens / Components / Shared / States / Responsive) -->
<FrameOrganizerModal
  open={organizerOpen}
  {task}
  onclose={() => (organizerOpen = false)}
/>

<!-- Pre-Export SHA-256 Asset Inspector & Repo Reuse Modal -->
<AssetInspectorModal
  open={exportOpen}
  {task}
  {screen}
  onclose={() => (exportOpen = false)}
/>
