<script lang="ts">
  import {
    Camera,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    ClipboardCopy,
    Columns2,
    Ellipsis,
    Eye,
    Flame,
    Globe,
    MessageSquare,
    RefreshCw,
    SlidersHorizontal,
    Sparkles,
    Upload,
    X,
    Zap,
  } from '@lucide/svelte';
  import { api, taskFileUrl } from '../api';
  import {
    buildFeatureFrameTree,
    computeCanvasPixelDiff,
    effectiveFrameRole,
    type PixelDiffResult,
  } from '../frameTree';
  import { copyText } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import type {
    BatchCaptureResultItem,
    LiveAuditCheck,
    LiveAuditCheckCategory,
    LiveAuditReport,
    LiveChromeStatus,
    Screen,
    Task,
  } from '../types';
  import { cx, errMessage, isImeComposing } from '../utils';
  import Button from './ui/Button.svelte';
  import Dialog from './ui/Dialog.svelte';
  import Input from './ui/Input.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    task: Task;
    screen?: Screen | null;
    initialScreenId?: string | null;
  }

  let { open, onclose, task, screen = null, initialScreenId = null }: Props = $props();

  type ImageMode = 'split' | 'side' | 'diff';
  type DimFilter = 'all' | 'typography' | 'spacing' | 'surface' | 'shadow' | 'text' | 'missing';

  const REMOTE_DEBUG_URL = 'chrome://inspect/#remote-debugging';
  const CLUSTER_KEY = '__cluster__';

  let activeScreenId = $state('');
  let viewMode = $state<'screen' | 'cluster'>('screen');
  let autoMatchedBadge = $state(false);
  let dimFilter = $state<DimFilter>('all');

  let showImageCompare = $state(false);
  let imageMode = $state<ImageMode>('split');
  let splitPct = $state(50);
  let showMoreMenu = $state(false);
  let showChromeGuide = $state(false);
  let showOkChecks = $state(false);

  // Advanced/rare controls hidden inside the `⋯` menu
  let liveUrl = $state('');
  let captureSelector = $state('');
  let selectedTabId = $state('');
  let extraNote = $state('');

  let chromeStatus = $state<LiveChromeStatus | null>(null);
  let checkingChrome = $state(false);
  let probingTabs = $state(false);
  let launchingChrome = $state(false);
  let scanningActive = $state(false);
  let scanningCluster = $state(false);
  let capturingUrl = $state(false);
  let uploadingImage = $state(false);
  let copyingPrompt = $state(false);
  let sendingAiFix = $state(false);
  let captureError = $state('');

  let auditByKey = $state<Record<string, LiveAuditReport>>({});
  let auditStampByScreen = $state<Record<string, string>>({});
  let checkedByKey = $state<Record<string, Record<string, boolean>>>({});
  let auditLoading = $state(false);

  let diffLoading = $state(false);
  let diffResult = $state<PixelDiffResult | null>(null);
  let lastDiffKey = '';
  let fileInputEl = $state<HTMLInputElement | null>(null);

  const allScreens = $derived<Screen[]>(task.screens ?? []);
  const tree = $derived(buildFeatureFrameTree(allScreens));

  // Primary root screens that have a Route or prior Live URL (used for 1-click "Soi cả cụm")
  const primaryRouteScreens = $derived<Screen[]>(
    tree.screens
      .map((b) => b.screen)
      .filter((s) => Boolean(s.routeHint?.trim() || s.livePreviewUrl?.trim())),
  );

  // Flat list for the compact dropdown selector
  const selectorOptions = $derived.by(() => {
    const opts: { id: string; label: string }[] = [];
    for (let i = 0; i < tree.screens.length; i++) {
      const br = tree.screens[i];
      opts.push({ id: br.screen.id, label: `Màn ${i + 1}: ${br.screen.name}` });
      for (const st of br.states) {
        opts.push({ id: st.id, label: `  ↳ ${st.stateLabel || st.name}` });
      }
      for (const rp of br.responsives) {
        opts.push({ id: rp.id, label: `  ↳ ${rp.stateLabel || rp.name}` });
      }
      for (const cb of br.components) {
        opts.push({ id: cb.component.id, label: `  ↳ ${cb.component.componentName || cb.component.name}` });
        for (const cv of cb.variants) {
          opts.push({ id: cv.id, label: `    ↳ ${cv.stateLabel || cv.name}` });
        }
      }
    }
    for (const sc of tree.sharedComponents) {
      opts.push({ id: sc.component.id, label: `Dùng chung: ${sc.component.componentName || sc.component.name}` });
      for (const sv of sc.variants) {
        opts.push({ id: sv.id, label: `  ↳ ${sv.stateLabel || sv.name}` });
      }
    }
    return opts;
  });

  const activeScreen = $derived<Screen | null>(
    allScreens.find((s) => s.id === activeScreenId) ??
      (screen ? allScreens.find((s) => s.id === screen.id) ?? null : null) ??
      tree.screens[0]?.screen ??
      allScreens[0] ??
      null,
  );

  const currentAuditKey = $derived(
    viewMode === 'cluster' ? CLUSTER_KEY : activeScreen?.id ?? '',
  );

  const currentAudit = $derived<LiveAuditReport | null>(
    currentAuditKey ? auditByKey[currentAuditKey] ?? null : null,
  );

  const issueChecks = $derived<LiveAuditCheck[]>(
    (currentAudit?.checks ?? []).filter((c) => c.status !== 'ok'),
  );

  const filteredIssueChecks = $derived<LiveAuditCheck[]>(
    dimFilter === 'all' ? issueChecks : issueChecks.filter((c) => c.category === dimFilter),
  );

  const okChecks = $derived<LiveAuditCheck[]>(
    (currentAudit?.checks ?? []).filter((c) => c.status === 'ok'),
  );

  const activeCheckedMap = $derived<Record<string, boolean>>(
    currentAuditKey ? checkedByKey[currentAuditKey] ?? {} : {},
  );

  const selectedIssues = $derived<LiveAuditCheck[]>(
    issueChecks.filter((c) => Boolean(activeCheckedMap[c.id])),
  );

  const selectedCount = $derived(selectedIssues.length);

  const activeSpecScore = $derived.by<number | null>(() => {
    if (currentAudit?.available && typeof currentAudit.specScorePct === 'number') {
      return currentAudit.specScorePct;
    }
    if (viewMode === 'screen') {
      return activeScreen?.liveSpecScorePct ?? null;
    }
    return null;
  });

  const dimensionChips = $derived.by(() => {
    const dims = currentAudit?.dimensions;
    if (!dims) return [];
    const entries: {
      id: Exclude<DimFilter, 'all' | 'missing'>;
      label: string;
      passed: number;
      failed: number;
    }[] = [
      { id: 'typography', label: 'Font', passed: dims.typography?.passed ?? 0, failed: dims.typography?.failed ?? 0 },
      { id: 'spacing', label: 'Space/Size', passed: dims.spacing?.passed ?? 0, failed: dims.spacing?.failed ?? 0 },
      { id: 'surface', label: 'Màu/Viền', passed: dims.surface?.passed ?? 0, failed: dims.surface?.failed ?? 0 },
      { id: 'shadow', label: 'Shadow', passed: dims.shadow?.passed ?? 0, failed: dims.shadow?.failed ?? 0 },
      { id: 'text', label: 'Chữ', passed: dims.text?.passed ?? 0, failed: dims.text?.failed ?? 0 },
    ];
    return entries.filter((e) => e.passed + e.failed > 0);
  });

  const capturedScreenCount = $derived(
    allScreens.filter((s) => effectiveFrameRole(s) !== 'reference' && Boolean(s.hasLivePreview)).length,
  );

  const refUrl = $derived(
    activeScreen?.hasReferencePng
      ? taskFileUrl(task.id, `screens/${activeScreen.id}/reference.png`, activeScreen.updatedAt || task.updatedAt)
      : '',
  );

  const liveImgUrl = $derived(
    activeScreen?.hasLivePreview
      ? taskFileUrl(
          task.id,
          `screens/${activeScreen.id}/live-preview.png`,
          activeScreen.livePreviewAt || task.updatedAt,
        )
      : '',
  );

  const canShowImage = $derived(viewMode === 'screen' && Boolean(refUrl && liveImgUrl));

  function defaultOrigin(): string {
    if (chromeStatus?.devServerUrl) return chromeStatus.devServerUrl;
    return 'http://localhost:4200';
  }

  function buildDefaultUrl(scr: Screen): string {
    const prev = scr.livePreviewUrl?.trim() ?? '';
    if (prev.startsWith('http://') || prev.startsWith('https://')) return prev;
    const origin = defaultOrigin();
    const hint = (scr.routeHint ?? '').trim();
    if (hint.startsWith('http://') || hint.startsWith('https://')) return hint;
    if (hint.startsWith('/')) return `${origin}${hint}`;
    if (hint) return `${origin}/${hint}`;
    return `${origin}/`;
  }

  function applyAuditReport(key: string, report: LiveAuditReport | null | undefined, stamp = ''): void {
    if (!key || !report) return;
    auditByKey = { ...auditByKey, [key]: report };
    if (stamp && key !== CLUSTER_KEY) {
      auditStampByScreen = { ...auditStampByScreen, [key]: stamp };
    }
    const issues = (report.checks ?? []).filter((c) => c.status !== 'ok');
    const prev = checkedByKey[key] ?? {};
    const nextMap: Record<string, boolean> = {};
    for (const item of issues) {
      // Auto-check all concrete CSS/text mismatches; leave 'missing' unchecked by default
      const defaultChecked = item.category !== 'missing';
      nextMap[item.id] = item.id in prev ? prev[item.id] : defaultChecked;
    }
    checkedByKey = { ...checkedByKey, [key]: nextMap };
    if (issues.length === 0 && report.okCount > 0) {
      showOkChecks = true;
    }
  }

  async function loadScreenAudit(screenId: string, stamp: string): Promise<void> {
    if (!screenId) return;
    auditLoading = true;
    try {
      const report = await api<LiveAuditReport>(
        `/api/tasks/${task.id}/live-audit?screenId=${encodeURIComponent(screenId)}`,
      );
      applyAuditReport(screenId, report, stamp);
    } catch {
      // Non-blocking
    } finally {
      auditLoading = false;
    }
  }

  async function loadClusterAudit(): Promise<void> {
    auditLoading = true;
    try {
      const report = await api<LiveAuditReport>(`/api/tasks/${task.id}/live-audit-cluster`);
      applyAuditReport(CLUSTER_KEY, report);
    } catch {
      // Non-blocking
    } finally {
      auditLoading = false;
    }
  }

  async function refreshChromeStatus(probeMain = false): Promise<void> {
    if (probeMain) probingTabs = true;
    else checkingChrome = true;
    try {
      const endpoint = probeMain ? '/api/live-chrome/status?probeMain=1' : '/api/live-chrome/status';
      const res = await api<{ ok: boolean; chrome: LiveChromeStatus }>(endpoint);
      chromeStatus = res.chrome;
      if (res.chrome?.source === 'main-chrome') {
        showChromeGuide = false;
      }
      const tabs = res.chrome?.tabs ?? [];
      if (tabs.length > 0 && !tabs.some((t) => t.id === selectedTabId)) {
        const localTab = tabs.find((t) => /^https?:\/\/(localhost|127\.0\.0\.1)/i.test(t.url));
        selectedTabId = localTab?.id ?? tabs[0].id;
      }
    } catch {
      chromeStatus = null;
    } finally {
      checkingChrome = false;
      probingTabs = false;
    }
  }

  async function copyRemoteDebugUrl(): Promise<void> {
    await copyText(REMOTE_DEBUG_URL);
    toasts.success(
      'Đã copy! Dán lên thanh địa chỉ Chrome đang đăng nhập → bật "Allow remote debugging" → bấm Kiểm tra lại.',
      { category: 'figma', title: 'Kết nối Chrome chính' },
    );
  }

  async function launchKounterChrome(): Promise<void> {
    launchingChrome = true;
    captureError = '';
    try {
      const startUrl = liveUrl.trim() || `${defaultOrigin()}/`;
      await api('/api/live-chrome/launch', {
        method: 'POST',
        body: { url: startUrl },
      });
      await refreshChromeStatus(false);
      showMoreMenu = false;
      toasts.success('Đã mở Chrome Kounter riêng — sẵn sàng Soi Live!', { category: 'figma' });
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      launchingChrome = false;
    }
  }

  // Initialize when modal opens
  $effect(() => {
    if (!open) return;
    const preferred = initialScreenId || screen?.id || tree.screens[0]?.screen.id || allScreens[0]?.id || '';
    activeScreenId = preferred;
    viewMode = 'screen';
    autoMatchedBadge = false;
    showImageCompare = false;
    showMoreMenu = false;
    captureError = '';
    dimFilter = 'all';
    void refreshChromeStatus(false);
  });

  // Sync rare URL/selector fields when screen changes
  $effect(() => {
    if (!open || !activeScreen) return;
    liveUrl = buildDefaultUrl(activeScreen);
    captureSelector = activeScreen.captureSelector ?? '';
    dimFilter = 'all';
  });

  // Load saved audit when switching to a screen that already has a capture
  $effect(() => {
    if (!open || viewMode !== 'screen' || !activeScreen || !activeScreen.hasLivePreview) return;
    const sid = activeScreen.id;
    const stamp = activeScreen.livePreviewAt || activeScreen.updatedAt || 'init';
    if (auditStampByScreen[sid] === stamp && auditByKey[sid]) return;
    void loadScreenAudit(sid, stamp);
  });

  // Only compute Canvas Pixel Heatmap when the user explicitly turns on `👁 Ảnh` -> `Heatmap`
  $effect(() => {
    if (!open || !showImageCompare || imageMode !== 'diff' || !refUrl || !liveImgUrl) {
      return;
    }
    const sid = activeScreen?.id || '';
    if (!sid) return;
    const key = `${sid}|${refUrl}|${liveImgUrl}`;
    if (key === lastDiffKey && diffResult) return;
    lastDiffKey = key;

    const rUrl = refUrl;
    const lUrl = liveImgUrl;
    let cancelled = false;
    diffLoading = true;
    computeCanvasPixelDiff(rUrl, lUrl)
      .then((res) => {
        if (!cancelled) diffResult = res;
      })
      .catch(() => {
        if (!cancelled) diffResult = null;
      })
      .finally(() => {
        if (!cancelled) diffLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  // Global Cmd+V paste listener
  $effect(() => {
    if (!open) return;
    function onPaste(ev: ClipboardEvent): void {
      const target = ev.target as HTMLElement | null;
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return;
      const items = ev.clipboardData?.items;
      if (!items) return;
      for (const item of items) {
        if (item.type.startsWith('image/')) {
          const blob = item.getAsFile();
          if (blob) {
            ev.preventDefault();
            void uploadBlobAsLivePreview(blob);
            return;
          }
        }
      }
    }
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
  });

  async function uploadBlobAsLivePreview(blob: Blob): Promise<void> {
    if (!activeScreen || uploadingImage) return;
    uploadingImage = true;
    captureError = '';
    try {
      const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = () => reject(new Error('Không đọc được ảnh từ clipboard/file.'));
        reader.readAsDataURL(blob);
      });
      const res = await api<{ ok: boolean; task: Task }>(`/api/tasks/${task.id}/upload-live-preview`, {
        method: 'POST',
        body: { screenId: activeScreen.id, imageBase64: dataUrl },
      });
      if (res.task) tasks.upsert(res.task);
      showImageCompare = true;
      toasts.success(`Đã gắn ảnh đối chiếu cho "${activeScreen.name}"!`, { category: 'figma' });
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      uploadingImage = false;
    }
  }

  function handleFilePicked(ev: Event): void {
    const input = ev.currentTarget as HTMLInputElement;
    const f = input.files?.[0];
    input.value = '';
    if (f) void uploadBlobAsLivePreview(f);
  }

  /** Primary Button 1: Scans whatever Screen/Modal is open on Chrome and auto-matches the best Figma frame. */
  async function scanOpenTab(autoMatch = true): Promise<void> {
    if (scanningActive) return;
    if (!chromeStatus?.running) {
      showChromeGuide = true;
      return;
    }
    scanningActive = true;
    captureError = '';
    try {
      const res = await api<{
        ok: boolean;
        task: Task;
        matchedScreenId?: string;
        matchedScreenName?: string;
        autoMatched?: boolean;
        auditReport?: LiveAuditReport;
      }>(`/api/tasks/${task.id}/capture-live-active`, {
        method: 'POST',
        body: {
          screenId: activeScreen?.id ?? '',
          autoMatch,
          tabId: selectedTabId,
          selector: captureSelector.trim(),
        },
      });
      if (res.task) tasks.upsert(res.task);
      const targetId = res.matchedScreenId || activeScreen?.id || '';
      if (targetId) {
        activeScreenId = targetId;
        viewMode = 'screen';
        autoMatchedBadge = Boolean(res.autoMatched);
        const updated = res.task?.screens?.find((s) => s.id === targetId);
        const stamp = updated?.livePreviewAt || updated?.updatedAt || String(Date.now());
        if (res.auditReport) {
          applyAuditReport(targetId, res.auditReport, stamp);
        }
      }
      dimFilter = 'all';
      if (res.auditReport && !res.auditReport.available && res.auditReport.error) {
        captureError = res.auditReport.error;
        toasts.error(res.auditReport.error, { category: 'figma', title: 'Soi Live CSS' });
        return;
      }
      const cssErrs = res.auditReport?.cssIssueCount ?? res.auditReport?.issueCount ?? 0;
      const scoreTxt =
        typeof res.auditReport?.specScorePct === 'number'
          ? `Spec CSS ${res.auditReport.specScorePct.toFixed(0)}% · `
          : '';
      const screenLabel = res.matchedScreenName || activeScreen?.name || 'màn hiện tại';
      if (cssErrs === 0) {
        toasts.success(`✅ ${screenLabel}: ${scoreTxt}khớp chuẩn 100% CSS Figma!`, {
          category: 'figma',
          title: 'Soi Live CSS',
        });
      } else {
        toasts.success(`Đã soi "${screenLabel}": ${scoreTxt}${cssErrs} lỗi CSS cần Self-Check!`, {
          category: 'figma',
          title: 'Soi Live CSS',
        });
      }
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      scanningActive = false;
    }
  }

  /** Secondary CTA: Scans ONLY the primary route screens and deduplicates repeated CSS issues across the feature. */
  async function scanCluster(): Promise<void> {
    if (scanningCluster) return;
    if (!chromeStatus?.running) {
      showChromeGuide = true;
      return;
    }
    scanningCluster = true;
    captureError = '';
    toasts.show(
      `Đang soi ngầm ${primaryRouteScreens.length} màn chính trên tab nền (không làm gián đoạn Chrome — bạn có thể đóng cửa sổ này làm việc khác)…`,
      'neutral',
      4200,
      { category: 'figma', title: 'Soi ngầm cả cụm' },
    );
    try {
      const baseOrigin = defaultOrigin();
      const res = await api<{
        ok: boolean;
        task: Task;
        capturedCount: number;
        totalRequested: number;
        clusterAudit?: LiveAuditReport;
        results: BatchCaptureResultItem[];
      }>(`/api/tasks/${task.id}/capture-live-batch`, {
        method: 'POST',
        body: {
          baseOrigin,
          primaryOnly: true,
          waitMs: 1800,
        },
      });
      if (res.task) tasks.upsert(res.task);
      auditStampByScreen = {};
      if (res.clusterAudit?.available) {
        applyAuditReport(CLUSTER_KEY, res.clusterAudit);
        viewMode = 'cluster';
        showImageCompare = false;
      }
      dimFilter = 'all';
      const failed = (res.results ?? []).filter((r) => !r.ok);
      if (failed.length > 0) {
        captureError = `${failed.length} màn lỗi: ${failed[0].error || 'Không chụp được'}`;
      }
      if (res.capturedCount === 0 || !res.clusterAudit?.available) {
        const reason =
          res.clusterAudit?.error ||
          failed[0]?.error ||
          'Không soi được màn nào — kiểm tra app localhost (http/https) đã đăng nhập chưa.';
        captureError = reason;
        toasts.error(reason, { category: 'figma', title: 'Soi ngầm cả cụm' });
        return;
      }
      const dedup = res.clusterAudit?.dedupSavedCount ?? 0;
      const dedupTxt = dedup > 0 ? ` (đã gộp ${dedup} lỗi trùng)` : '';
      const cssErrs = res.clusterAudit?.cssIssueCount ?? res.clusterAudit?.issueCount ?? 0;
      const scoreTxt =
        typeof res.clusterAudit?.specScorePct === 'number'
          ? `Spec CSS ${res.clusterAudit.specScorePct.toFixed(0)}% · `
          : '';
      toasts.success(
        `✅ Soi ngầm xong ${res.capturedCount}/${res.totalRequested} màn: ${scoreTxt}${cssErrs} lỗi CSS${dedupTxt}!`,
        { category: 'figma', title: 'Soi ngầm cả cụm' },
      );
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      scanningCluster = false;
    }
  }

  async function captureLiveByUrl(): Promise<void> {
    if (!activeScreen || capturingUrl) return;
    const cleanUrl = liveUrl.trim();
    if (!cleanUrl) return;
    capturingUrl = true;
    captureError = '';
    try {
      const res = await api<{
        ok: boolean;
        task: Task;
        auditReport?: LiveAuditReport;
      }>(`/api/tasks/${task.id}/capture-live-screen`, {
        method: 'POST',
        body: {
          screenId: activeScreen.id,
          url: cleanUrl,
          selector: captureSelector.trim(),
          waitMs: 1800,
        },
      });
      if (res.task) tasks.upsert(res.task);
      viewMode = 'screen';
      autoMatchedBadge = false;
      if (res.auditReport) {
        const updated = res.task?.screens?.find((s) => s.id === activeScreen.id);
        applyAuditReport(activeScreen.id, res.auditReport, updated?.livePreviewAt || String(Date.now()));
      }
      showMoreMenu = false;
      toasts.success(`Đã soi URL cho "${activeScreen.name}"!`, { category: 'figma' });
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      capturingUrl = false;
    }
  }

  function handleScopeSelect(val: string): void {
    dimFilter = 'all';
    autoMatchedBadge = false;
    if (val === CLUSTER_KEY) {
      viewMode = 'cluster';
      showImageCompare = false;
      if (!auditByKey[CLUSTER_KEY]) {
        void loadClusterAudit();
      }
    } else {
      viewMode = 'screen';
      activeScreenId = val;
    }
  }

  function toggleIssueCheck(checkId: string): void {
    if (!currentAuditKey) return;
    const cur = checkedByKey[currentAuditKey] ?? {};
    checkedByKey = {
      ...checkedByKey,
      [currentAuditKey]: { ...cur, [checkId]: !cur[checkId] },
    };
  }

  function toggleAllIssues(): void {
    if (!currentAuditKey) return;
    const selectAll = selectedCount < issueChecks.length;
    const nextMap: Record<string, boolean> = {};
    for (const item of issueChecks) {
      nextMap[item.id] = selectAll;
    }
    checkedByKey = { ...checkedByKey, [currentAuditKey]: nextMap };
  }

  function categoryTag(cat: LiveAuditCheckCategory): string {
    if (cat === 'typography') return 'Font/Chữ';
    if (cat === 'spacing') return 'Space/Size';
    if (cat === 'surface') return 'Màu/Viền';
    if (cat === 'shadow') return 'Shadow';
    if (cat === 'style') return 'Style';
    if (cat === 'text') return 'Sai chữ';
    if (cat === 'missing') return 'Chưa thấy';
    return 'Chuẩn';
  }

  function categoryPillCls(cat: LiveAuditCheckCategory): string {
    if (cat === 'typography' || cat === 'style') return 'border-warning/45 bg-warning-soft text-warning';
    if (cat === 'spacing') return 'border-accent/45 bg-accent-soft text-lavender';
    if (cat === 'surface') return 'border-danger/45 bg-danger-soft text-danger';
    if (cat === 'shadow') return 'border-orchid/45 bg-accent-soft/70 text-orchid';
    if (cat === 'text') return 'border-danger/45 bg-danger-soft text-danger';
    if (cat === 'missing') return 'border-line bg-surface-2 text-muted';
    return 'border-success/45 bg-success-soft text-success';
  }

  function scorePillCls(pct: number): string {
    if (pct >= 95) return 'border-success/45 bg-success-soft text-success';
    if (pct >= 80) return 'border-warning/45 bg-warning-soft text-warning';
    return 'border-danger/45 bg-danger-soft text-danger';
  }

  function dimChipCls(isSelected: boolean, failed: number): string {
    if (isSelected) return 'border-accent bg-accent-soft text-fg-strong';
    if (failed > 0) return 'border-danger/40 bg-danger-soft/45 text-danger hover:border-danger/70';
    return 'border-success/40 bg-success-soft/45 text-success hover:border-success/70';
  }

  function formatIssueLine(item: LiveAuditCheck): string {
    const sel = item.selector ? ` (${item.selector})` : '';
    return `- [${categoryTag(item.category)}] ${item.label}${sel}: ${item.detail}`;
  }

  /** Builds payload for single-screen OR deduplicated cluster fix. */
  function buildFixPayload(): {
    screenId?: string;
    screenIds?: string[];
    feedbackNote?: string;
    notesById?: Record<string, string>;
    scopeLabel?: string;
  } {
    const note = extraNote.trim();
    if (viewMode === 'cluster') {
      const notesMap: Record<string, string[]> = {};
      const allTargetIds = new Set<string>(currentAudit?.screenIds ?? []);
      for (const item of selectedIssues) {
        const line = formatIssueLine(item);
        const owners = item.screenIds && item.screenIds.length > 0 ? item.screenIds : Array.from(allTargetIds);
        for (const sid of owners) {
          allTargetIds.add(sid);
          if (!notesMap[sid]) notesMap[sid] = [];
          notesMap[sid].push(line);
        }
      }
      const finalNotes: Record<string, string> = {};
      for (const sid of allTargetIds) {
        const lines = notesMap[sid] ?? [];
        const parts: string[] = [];
        if (lines.length > 0) {
          parts.push('Confirmed Figma CSS Spec discrepancies:');
          parts.push(...lines);
        }
        if (note) parts.push(`User note: ${note}`);
        if (parts.length > 0) finalNotes[sid] = parts.join('\n');
      }
      const targetList = Array.from(allTargetIds);
      return {
        screenIds: targetList,
        notesById: finalNotes,
        scopeLabel: `${task.title} (${targetList.length} màn chính)`,
      };
    }

    const parts: string[] = [];
    if (selectedIssues.length > 0) {
      parts.push('User Self-Check confirmed Figma CSS Spec discrepancies (FIX ALL TO 100% FIGMA):');
      for (const item of selectedIssues) {
        parts.push(formatIssueLine(item));
      }
    }
    if (note) {
      parts.push(selectedIssues.length > 0 ? `Additional user note: ${note}` : note);
    }
    return {
      screenId: activeScreen?.id ?? '',
      feedbackNote: parts.join('\n'),
    };
  }

  /** Primary Button 2: Dispatches user-approved Self-Check CSS discrepancies straight to Antigravity. */
  async function sendToAiFix(): Promise<void> {
    if (sendingAiFix) return;
    sendingAiFix = true;
    try {
      const payload = buildFixPayload();
      const ok = await tasks.runVisualParityFix(payload);
      if (ok) {
        toasts.success(
          selectedCount > 0
            ? `Đã gửi ${selectedCount} lỗi CSS đã duyệt cho Antigravity tự Fix!`
            : 'Đã gửi yêu cầu chỉnh sửa chuẩn Figma cho Antigravity!',
          { category: 'antigravity', title: 'AI Fix CSS Live' },
        );
        onclose();
      }
    } finally {
      sendingAiFix = false;
    }
  }

  async function copyApprovedPrompt(): Promise<void> {
    if (copyingPrompt) return;
    copyingPrompt = true;
    try {
      const payload = buildFixPayload();
      const isBatch = (payload.screenIds?.length ?? 0) > 1;
      const endpoint = isBatch
        ? `/api/tasks/${task.id}/visual-parity-batch-prompt`
        : `/api/tasks/${task.id}/visual-parity-prompt`;
      const res = await api<{ ok: boolean; prompt: string }>(endpoint, {
        method: 'POST',
        body: payload,
      });
      await copyText(res.prompt);
      showMoreMenu = false;
      toasts.success('Đã copy Prompt sửa CSS (kèm checklist đã tick)!', { category: 'antigravity' });
    } catch (err) {
      toasts.error(errMessage(err), { category: 'antigravity' });
    } finally {
      copyingPrompt = false;
    }
  }

  function chromeDotCls(): string {
    if (chromeStatus?.source === 'main-chrome') return 'bg-success';
    if (chromeStatus?.running) return 'bg-lavender';
    return 'bg-warning';
  }

  function chromeShortLabel(): string {
    if (chromeStatus?.source === 'main-chrome') return 'Chrome chính';
    if (chromeStatus?.running) return 'Chrome riêng';
    return 'Chưa nối Chrome';
  }

  function fixButtonLabel(): string {
    if (sendingAiFix) return 'Đang gửi AI…';
    if (selectedCount > 0) return `Gửi AI Fix (${selectedCount} lỗi)`;
    return 'Gửi AI Fix';
  }

  const canSendFix = $derived(
    selectedCount > 0 || Boolean(extraNote.trim()) || Boolean(currentAudit?.available || activeScreen?.hasLivePreview),
  );
</script>

<Dialog
  {open}
  {onclose}
  label="Soi Live CSS — Self-Check"
  class="flex max-h-[92vh] w-[960px] max-w-[96vw] flex-col overflow-hidden"
>
  <input
    bind:this={fileInputEl}
    type="file"
    accept="image/png,image/jpeg,image/webp"
    class="hidden"
    onchange={handleFilePicked}
  />

  <!-- ULTRA-MINIMAL HEADER: STATUS + 2 SCAN BUTTONS + OPTIONAL IMAGE TOGGLE + OVERFLOW MENU -->
  <header class="flex shrink-0 flex-wrap items-center justify-between gap-2.5 border-b border-line px-5 py-3">
    <div class="flex min-w-0 items-center gap-2.5">
      <span class="flex size-7.5 shrink-0 items-center justify-center rounded-md border border-line bg-bg text-fg-strong">
        <Columns2 size={14} aria-hidden="true" />
      </span>
      <h3 class="font-title truncate text-[15px] text-fg-strong">Soi Live CSS</h3>
      <button
        type="button"
        onclick={() => {
          if (chromeStatus?.source !== 'main-chrome') showChromeGuide = !showChromeGuide;
          else void refreshChromeStatus(false);
        }}
        title={chromeStatus?.source === 'main-chrome'
          ? 'Đã nối Chrome chính (giữ nguyên đăng nhập & data) — bấm để kiểm tra lại'
          : 'Bấm để xem hướng dẫn nối Chrome chính đã đăng nhập'}
        class="inline-flex h-6.5 items-center gap-1.5 rounded-full border border-line bg-surface-2/80 px-2.5 text-[11px] font-medium text-fg transition-colors hover:border-line-strong"
      >
        <span class={cx('size-1.5 rounded-full', chromeDotCls())}></span>
        {chromeShortLabel()}
      </button>
    </div>

    <div class="flex flex-wrap items-center gap-1.5">
      <Button
        size="xs"
        variant="primary"
        icon={Camera}
        loading={scanningActive}
        onclick={() => scanOpenTab(true)}
        title="Tự nhận diện màn hình / modal đang mở trên Chrome và đối chiếu toàn bộ CSS với Figma"
      >
        {scanningActive ? 'Đang soi…' : 'Soi màn đang mở'}
      </Button>

      {#if primaryRouteScreens.length > 0}
        <Button
          size="xs"
          variant="secondary"
          icon={Zap}
          loading={scanningCluster}
          onclick={scanCluster}
          title="Chạy soi ngầm trên tab nền (không đổi tab bạn đang mở, tự đóng tab sau khi xong) rồi gộp & khử trùng lỗi CSS"
        >
          {scanningCluster ? 'Đang soi ngầm…' : `Soi ngầm cả cụm (${primaryRouteScreens.length})`}
        </Button>
      {/if}

      {#if canShowImage}
        <button
          type="button"
          onclick={() => (showImageCompare = !showImageCompare)}
          class={cx(
            'inline-flex h-7 items-center gap-1 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
            showImageCompare
              ? 'border-accent/55 bg-accent-soft text-lavender'
              : 'border-line bg-surface-2/80 text-muted hover:text-fg-strong',
          )}
          title="Bật/tắt ảnh đối chiếu trực quan Figma ↔ Live"
        >
          <Eye size={12} aria-hidden="true" />
          Ảnh
        </button>
      {/if}

      <button
        type="button"
        onclick={() => (showMoreMenu = !showMoreMenu)}
        aria-label="Tùy chọn nâng cao"
        title="Tùy chọn phụ (Copy Prompt, chọn Tab, chụp theo URL / CSS Selector, đổi Chrome)"
        class={cx(
          'flex size-7 items-center justify-center rounded-full border transition-colors',
          showMoreMenu
            ? 'border-accent/55 bg-accent-soft text-lavender'
            : 'border-line bg-surface-2/80 text-muted hover:text-fg-strong',
        )}
      >
        <Ellipsis size={14} aria-hidden="true" />
      </button>

      <button
        type="button"
        aria-label="Đóng Soi Live CSS"
        onclick={onclose}
        class="flex size-7 items-center justify-center rounded-full border border-line bg-surface-2/80 text-subtle transition-colors hover:text-fg-strong"
      >
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  </header>

  <!-- 1-LINE CHROME SETUP BAR (AUTO-HIDDEN ONCE MAIN CHROME IS CONNECTED) -->
  {#if (chromeStatus && !chromeStatus.running) || (showChromeGuide && chromeStatus?.source !== 'main-chrome')}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/35 bg-warning-soft/30 px-5 py-2 text-[11.5px]">
      <p class="min-w-0 flex-1 text-fg">
        <b class="text-fg-strong">Nối Chrome chính đã đăng nhập (1 lần):</b>
        Dán <code class="rounded bg-surface-2 px-1.5 py-0.5 font-mono text-[11px] text-lavender">{REMOTE_DEBUG_URL}</code>
        lên Chrome → bật <b>Allow remote debugging</b> → bấm <b>Kiểm tra lại</b>.
      </p>
      <div class="flex items-center gap-1.5">
        <Button size="xs" variant="primary" icon={ClipboardCopy} onclick={copyRemoteDebugUrl}>
          Copy link cài đặt
        </Button>
        <Button size="xs" variant="secondary" icon={RefreshCw} loading={checkingChrome} onclick={() => refreshChromeStatus(false)}>
          Kiểm tra lại
        </Button>
        {#if !chromeStatus?.running}
          <Button size="xs" variant="ghost" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
            Mở Chrome riêng
          </Button>
        {/if}
      </div>
    </div>
  {/if}

  <!-- COMPACT OVERFLOW MENU `⋯` (RARE TOOLS KEPT OUT OF THE MAIN FLOW) -->
  {#if showMoreMenu}
    <div class="flex shrink-0 flex-col gap-2 border-b border-line bg-chrome/80 px-5 py-2.5 text-[11.5px]">
      <div class="flex flex-wrap items-center gap-2">
        <div class="min-w-[200px] flex-1">
          <Input
            mono
            inputSize="sm"
            bind:value={liveUrl}
            placeholder="http://localhost:4200/..."
            aria-label="URL cần chụp thủ công"
            onkeydown={(e) => {
              if (e.key === 'Enter' && !isImeComposing(e)) void captureLiveByUrl();
            }}
          />
        </div>
        <div class="w-[165px]">
          <Input
            mono
            inputSize="sm"
            bind:value={captureSelector}
            placeholder="CSS Selector (tuỳ chọn)"
            aria-label="CSS Selector vùng Modal"
          />
        </div>
        <Button size="xs" variant="secondary" icon={Camera} loading={capturingUrl} onclick={captureLiveByUrl}>
          Soi URL này
        </Button>
        <Button size="xs" variant="ghost" icon={Upload} loading={uploadingImage} onclick={() => fileInputEl?.click()}>
          Tải ảnh / Cmd+V
        </Button>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2 text-[11px]">
        <div class="flex min-w-0 flex-1 items-center gap-2">
          {#if (chromeStatus?.tabs?.length ?? 0) > 0}
            <Select
              inputSize="xs"
              class="max-w-sm flex-1"
              minMenuWidth={280}
              ariaLabel="Chọn tab Chrome"
              bind:value={selectedTabId}
              options={(chromeStatus?.tabs ?? []).map<SelectOption>((t) => ({
                value: t.id,
                label: t.title || 'Tab',
                hint: t.url,
              }))}
            />
          {:else}
            <span class="text-subtle">Tự động bắt tab localhost đang mở trên Chrome</span>
          {/if}
          {#if chromeStatus?.running}
            <Button size="xs" variant="ghost" icon={RefreshCw} loading={probingTabs} onclick={() => refreshChromeStatus(true)}>
              Tải tab
            </Button>
          {/if}
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          <Button size="xs" variant="ghost" icon={ClipboardCopy} loading={copyingPrompt} onclick={copyApprovedPrompt}>
            Copy Prompt
          </Button>
          <Button size="xs" variant="ghost" icon={ClipboardCopy} onclick={copyRemoteDebugUrl}>
            Copy link Chrome chính
          </Button>
          <Button size="xs" variant="ghost" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
            Mở Chrome riêng
          </Button>
        </div>
      </div>
    </div>
  {/if}

  {#if captureError}
    <div role="alert" class="shrink-0 border-b border-danger/35 bg-danger-soft px-5 py-2 text-[11.5px] text-danger">
      {captureError}
    </div>
  {/if}

  <!-- SLIM CONTEXT BAR: WHICH SCREEN / CLUSTER IS BEING SELF-CHECKED + SPEC CSS % -->
  {#if allScreens.length > 0}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-surface/55 px-5 py-2">
      <div class="flex min-w-0 items-center gap-2">
        <span class="text-[11px] font-medium text-muted">Đang soi:</span>
        <Select
          inputSize="sm"
          class="max-w-[340px]"
          minMenuWidth={260}
          ariaLabel="Chọn màn hình hoặc cả cụm đang xem"
          value={viewMode === 'cluster' ? CLUSTER_KEY : activeScreen?.id ?? ''}
          onvaluechange={(val) => handleScopeSelect(val)}
          options={[
            ...(capturedScreenCount > 1 || auditByKey[CLUSTER_KEY]?.available
              ? [
                  {
                    value: CLUSTER_KEY,
                    label: `Cả cụm (${auditByKey[CLUSTER_KEY]?.screenCount ?? capturedScreenCount} màn đã soi — đã khử trùng)`,
                  },
                ]
              : []),
            ...selectorOptions.map<SelectOption>((opt) => ({ value: opt.id, label: opt.label })),
          ]}
        />

        {#if autoMatchedBadge && viewMode === 'screen'}
          <span class="rounded-full border border-accent/40 bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-lavender">
            Tự khớp
          </span>
        {/if}

        {#if viewMode === 'cluster' && (currentAudit?.dedupSavedCount ?? 0) > 0}
          <span class="rounded-full border border-success/35 bg-success-soft/60 px-2 py-0.5 text-[10px] font-medium text-success">
            Đã gộp {currentAudit?.dedupSavedCount} lỗi trùng
          </span>
        {/if}
      </div>

      {#if currentAudit?.available}
        <div class="flex items-center gap-1.5 font-mono text-[11px] font-semibold">
          {#if activeSpecScore !== null}
            <span class={cx('rounded-full border px-2.5 py-0.5', scorePillCls(activeSpecScore))}>
              Spec CSS {activeSpecScore.toFixed(1)}%
            </span>
          {/if}
          <span class="rounded-full border border-success/40 bg-success-soft/70 px-2 py-0.5 text-success">
            ✓ {currentAudit.okCount}
          </span>
          <span
            class={cx(
              'rounded-full border px-2 py-0.5',
              (currentAudit.cssIssueCount ?? currentAudit.issueCount) > 0
                ? 'border-danger/45 bg-danger-soft text-danger'
                : 'border-success/40 bg-success-soft/70 text-success',
            )}
          >
            ✕ {currentAudit.cssIssueCount ?? currentAudit.issueCount}
          </span>
        </div>
      {/if}
    </div>
  {/if}

  <!-- CENTER STAGE: FULL-WIDTH SELF-CHECK CSS BOARD (PLUS OPTIONAL IMAGE PREVIEW WHEN TOGGLED) -->
  <div class="flex min-h-0 flex-1 flex-col overflow-y-auto bg-bg/55 px-5 py-4">
    {#if showImageCompare && canShowImage}
      <div class="mb-4 flex flex-col gap-2.5 rounded-[14px] border border-line bg-surface/70 p-3">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-1 rounded-full border border-line bg-surface-2/85 p-0.5">
            {#each [
              { id: 'split' as const, label: 'Trượt', icon: SlidersHorizontal },
              { id: 'side' as const, label: 'Song song', icon: Columns2 },
              { id: 'diff' as const, label: 'Heatmap', icon: Flame },
            ] as m (m.id)}
              {@const IconComp = m.icon}
              <button
                type="button"
                onclick={() => (imageMode = m.id)}
                class={cx(
                  'inline-flex h-6 items-center gap-1 rounded-full border px-2.5 text-[11px] font-medium transition-colors',
                  imageMode === m.id ? 'glass-seg-active' : 'border-transparent text-muted hover:text-fg-strong',
                )}
              >
                <IconComp size={11} aria-hidden="true" />
                {m.label}
              </button>
            {/each}
          </div>
          <button
            type="button"
            onclick={() => (showImageCompare = false)}
            class="text-[11px] text-muted transition-colors hover:text-fg-strong"
          >
            Ẩn ảnh ✕
          </button>
        </div>

        <div class="flex justify-center">
          {#if imageMode === 'side'}
            <div class="grid w-full grid-cols-1 gap-3 sm:grid-cols-2">
              <img src={refUrl} alt="Figma gốc" class="mx-auto max-h-[32vh] rounded-lg border border-accent/35 object-contain" />
              <img src={liveImgUrl} alt="Live App" class="mx-auto max-h-[32vh] rounded-lg border border-success/35 object-contain" />
            </div>
          {:else if imageMode === 'split'}
            <div class="relative inline-block max-h-[34vh] max-w-full overflow-hidden rounded-lg border border-line-strong bg-black/40">
              <img src={refUrl} alt="Figma gốc" class="block max-h-[34vh] max-w-full select-none object-contain" draggable="false" />
              <div class="pointer-events-none absolute inset-0" style={`clip-path: inset(0 0 0 ${splitPct}%);`}>
                <img src={liveImgUrl} alt="Live App" class="size-full select-none object-contain" draggable="false" />
              </div>
              <div class="pointer-events-none absolute top-0 bottom-0 w-[2px] bg-accent" style={`left: ${splitPct}%;`}></div>
              <input
                type="range"
                min="0"
                max="100"
                bind:value={splitPct}
                aria-label="Kéo so sánh ảnh"
                class="absolute inset-0 h-full w-full cursor-ew-resize opacity-0"
              />
            </div>
          {:else if diffLoading}
            <p class="py-6 text-[12px] text-muted">Đang tạo Heatmap…</p>
          {:else if diffResult}
            <img src={diffResult.heatmapDataUrl} alt="Heatmap" class="max-h-[34vh] rounded-lg border border-danger/45 object-contain" />
          {/if}
        </div>
      </div>
    {/if}

    {#if allScreens.length === 0}
      <div class="flex flex-1 items-center justify-center text-[13px] text-muted">
        Feature này chưa có màn hình Figma nào để soi.
      </div>
    {:else if auditLoading}
      <div class="flex flex-1 items-center justify-center text-[12.5px] text-muted">
        Đang đối chiếu Font, Size, Padding/Gap, Màu sắc, Border, Radius & Box-Shadow với Figma…
      </div>
    {:else if !currentAudit?.available}
      <!-- CLEAN ZERO-CLUTTER START STATE -->
      <div class="mx-auto my-auto flex max-w-lg flex-col items-center gap-4 rounded-[16px] border border-dashed border-line-strong bg-surface/55 p-7 text-center">
        <span class="flex size-12 items-center justify-center rounded-full border border-accent/35 bg-accent-soft text-orchid">
          <Camera size={22} aria-hidden="true" />
        </span>
        <div class="space-y-1.5">
          <p class="text-[14.5px] font-semibold text-fg-strong">Soi CSS 100% chuẩn Figma trong 1 bấm</p>
          <p class="text-[12px] leading-relaxed text-muted">
            Mở màn hình hoặc Modal bất kỳ trên Chrome đã đăng nhập → bấm <b class="text-fg-strong">Soi màn đang mở</b>.
            Kounter tự khớp frame Figma và liệt kê mọi điểm lệch về
            <b class="text-fg">Font, Size, Padding/Gap, Màu, Border, Radius, Box-Shadow</b> để bạn duyệt trước khi gửi AI Fix.
          </p>
        </div>
        <div class="flex flex-wrap justify-center gap-2">
          {#if chromeStatus?.running}
            <Button size="sm" variant="primary" icon={Camera} loading={scanningActive} onclick={() => scanOpenTab(true)}>
              Soi màn đang mở
            </Button>
            {#if primaryRouteScreens.length > 0}
              <Button size="sm" variant="secondary" icon={Zap} loading={scanningCluster} onclick={scanCluster}>
                Soi cả cụm ({primaryRouteScreens.length} màn)
              </Button>
            {/if}
          {:else}
            <Button size="sm" variant="primary" icon={ClipboardCopy} onclick={copyRemoteDebugUrl}>
              Copy link kết nối Chrome chính
            </Button>
            <Button size="sm" variant="secondary" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
              Hoặc mở Chrome riêng
            </Button>
          {/if}
        </div>
      </div>
    {:else}
      <!-- FULL-WIDTH SELF-CHECK CSS LIST -->
      <div class="flex flex-col gap-3">
        <!-- 1-ROW DIMENSION FILTER BAR -->
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onclick={() => (dimFilter = 'all')}
              class={cx(
                'rounded-full border px-2.5 py-0.5 text-[11px] font-semibold transition-colors',
                dimFilter === 'all'
                  ? 'border-accent bg-accent-soft text-fg-strong'
                  : 'border-line bg-surface-2/70 text-muted hover:text-fg-strong',
              )}
            >
              Tất cả ({issueChecks.length})
            </button>
            {#each dimensionChips as dc (dc.id)}
              <button
                type="button"
                onclick={() => (dimFilter = dimFilter === dc.id ? 'all' : dc.id)}
                class={cx(
                  'inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 font-mono text-[10.5px] font-semibold transition-colors',
                  dimChipCls(dimFilter === dc.id, dc.failed),
                )}
              >
                <span>{dc.label}</span>
                <span>{dc.failed > 0 ? `✕${dc.failed}` : '✓'}</span>
              </button>
            {/each}
          </div>

          {#if issueChecks.length > 0}
            <button
              type="button"
              onclick={toggleAllIssues}
              class="text-[11px] font-medium text-lavender transition-colors hover:underline"
            >
              {selectedCount === issueChecks.length ? 'Bỏ chọn tất cả' : 'Chọn tất cả'}
            </button>
          {/if}
        </div>

        <!-- MISMATCH ROWS -->
        {#if issueChecks.length === 0}
          <div class="flex items-center gap-3 rounded-[12px] border border-success/40 bg-success-soft/20 px-4 py-3.5 text-success">
            <CheckCircle2 size={18} aria-hidden="true" class="shrink-0" />
            <div class="text-[12.5px]">
              <p class="font-semibold">Chuẩn 100% Figma Spec!</p>
              <p class="text-[11.5px] text-fg">
                Không phát hiện sai lệch về Font, Size, Padding/Gap, Màu sắc, Border, Radius hay Box-Shadow.
              </p>
            </div>
          </div>
        {:else if filteredIssueChecks.length === 0}
          <div class="rounded-[12px] border border-success/35 bg-success-soft/15 px-4 py-3 text-[12px] text-success">
            Nhóm thuộc tính này đã chuẩn 100% Figma!
          </div>
        {:else}
          <div class="flex flex-col gap-1.5">
            {#each filteredIssueChecks as item (item.id)}
              {@const isChecked = Boolean(activeCheckedMap[item.id])}
              <label
                class={cx(
                  'flex cursor-pointer items-start gap-3 rounded-[11px] border px-3.5 py-2.5 transition-colors',
                  isChecked
                    ? 'border-danger/35 bg-surface/90 text-fg-strong'
                    : 'border-line/70 bg-surface/40 text-muted opacity-65 hover:opacity-100',
                )}
              >
                <input
                  type="checkbox"
                  checked={isChecked}
                  onchange={() => toggleIssueCheck(item.id)}
                  class="mt-0.5 size-4 shrink-0 accent-accent"
                />
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-2">
                    <span
                      class={cx(
                        'rounded-full border px-2 py-0.25 text-[10px] font-semibold',
                        categoryPillCls(item.category),
                      )}
                    >
                      {categoryTag(item.category)}
                    </span>
                    <span class="font-semibold text-[12.5px] text-fg-strong">{item.label}</span>
                    {#if item.selector}
                      <code class="rounded bg-surface-2 px-1.5 py-0.25 font-mono text-[10.5px] text-subtle">
                        {item.selector}
                      </code>
                    {/if}
                    {#if item.screenNames && item.screenNames.length > 1}
                      <span
                        class="rounded-full border border-accent/35 bg-accent-soft/60 px-2 py-0.25 text-[10px] font-medium text-lavender"
                        title={item.screenNames.join(', ')}
                      >
                        ở {item.screenNames.length} màn
                      </span>
                    {:else if viewMode === 'cluster' && item.screenNames && item.screenNames.length === 1}
                      <span class="text-[10.5px] text-subtle">· {item.screenNames[0]}</span>
                    {/if}
                  </div>
                  <p class="mt-1 break-words font-mono text-[11.5px] leading-relaxed text-muted">
                    {item.detail}
                  </p>
                </div>
              </label>
            {/each}
          </div>
        {/if}

        <!-- COLLAPSED OK SECTION -->
        {#if okChecks.length > 0}
          <div class="rounded-[11px] border border-success/30 bg-success-soft/10">
            <button
              type="button"
              onclick={() => (showOkChecks = !showOkChecks)}
              class="flex w-full items-center justify-between gap-2 px-3.5 py-2 text-left text-[12px] font-semibold text-success"
            >
              <span class="flex items-center gap-2">
                <CheckCircle2 size={14} aria-hidden="true" />
                {okChecks.length} mục đã chuẩn 100% Figma
              </span>
              {#if showOkChecks}
                <ChevronDown size={14} aria-hidden="true" />
              {:else}
                <ChevronRight size={14} aria-hidden="true" />
              {/if}
            </button>

            {#if showOkChecks}
              <div class="grid grid-cols-1 gap-1.5 border-t border-success/20 p-3 sm:grid-cols-2">
                {#each okChecks as okItem (okItem.id)}
                  <div class="flex items-center justify-between gap-2 rounded-[8px] bg-surface/75 px-2.5 py-1.5 text-[11px]">
                    <span class="truncate font-medium text-fg">{okItem.label}</span>
                    <span class="shrink-0 font-mono text-[10px] text-success">{okItem.detail}</span>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- ULTRA-MINIMAL FOOTER: 1 NOTE INPUT + PRIMARY BUTTON 2 (GỬI AI FIX) -->
  <footer class="flex shrink-0 items-center gap-2.5 border-t border-line bg-chrome/75 px-5 py-3">
    <span class="flex size-7 shrink-0 items-center justify-center rounded-full border border-accent/35 bg-accent-soft text-orchid">
      <MessageSquare size={12.5} aria-hidden="true" />
    </span>
    <div class="min-w-0 flex-1">
      <Input
        inputSize="sm"
        bind:value={extraNote}
        placeholder="Ghi chú thêm cho AI nếu cần (tuỳ chọn)…"
        aria-label="Ghi chú thêm cho AI"
      />
    </div>
    <Button
      size="sm"
      variant="primary"
      icon={Sparkles}
      loading={sendingAiFix}
      disabled={!canSendFix}
      onclick={sendToAiFix}
      title="Gửi đúng danh sách lỗi CSS bạn đã tick cho Antigravity tự sửa trực tiếp trong code"
    >
      {fixButtonLabel()}
    </Button>
  </footer>
</Dialog>
