<script lang="ts">
  import {
    AlertTriangle,
    Camera,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    ClipboardCopy,
    Copy,
    Ellipsis,
    Eye,
    Globe,
    Layers,
    MessageSquare,
    RefreshCw,
    Upload,
    Wrench,
  } from '@lucide/svelte';
  import { api, taskFileUrl } from '../api';
  import {
    buildFeatureFrameTree,
    effectiveFrameRole,
  } from '../frameTree';
  import { buildProofIndex, detectSharedComponent, formatCssFixSnippet } from '../liveProof';
  import {
    clusterAuditIssues,
    computeAuditDelta,
    filterChecksByTolerance,
    type AuditDeltaSummary,
    type AuditTolerancePx,
  } from '../liveAuditGrouping';
  import { copyText } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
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
  import LiveElementCrop from '../components/LiveElementCrop.svelte';
  import LiveVisualProof from '../components/LiveVisualProof.svelte';
  import Button from '../components/ui/Button.svelte';
  import ErrorBanner from '../components/ui/ErrorBanner.svelte';
  import Input from '../components/ui/Input.svelte';
  import Select, { type SelectOption } from '../components/ui/Select.svelte';

  let { task }: { task: Task } = $props();

  type DimFilter = 'all' | 'typography' | 'spacing' | 'surface' | 'shadow' | 'text' | 'missing';

  const REMOTE_DEBUG_URL = 'chrome://inspect/#remote-debugging';
  const CLUSTER_KEY = '__cluster__';
  const HEADLESS_STORAGE_KEY = 'kounter.live.headlessOnly';

  function readSavedHeadlessMode(): boolean {
    try {
      return typeof localStorage !== 'undefined' && localStorage.getItem(HEADLESS_STORAGE_KEY) === '1';
    } catch {
      return false;
    }
  }

  let activeTabKey = $state('');
  let autoMatchedScreenId = $state('');
  let dimFilter = $state<DimFilter>('all');
  let tolerancePx = $state<AuditTolerancePx>(0);
  let groupByCluster = $state(false);
  let deltaByKey = $state<Record<string, AuditDeltaSummary>>({});

  let showImageCompare = $state(true);
  let selectedCheckId = $state('');
  let headlessMode = $state(readSavedHeadlessMode());
  let showMoreMenu = $state(false);
  let showChromeGuide = $state(false);
  let showOkChecks = $state(false);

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
  let sendingAiFix = $state(false);
  let captureError = $state('');
  let lastFailedAction = $state<'open-tab' | 'cluster' | 'url' | null>(null);

  let auditByKey = $state<Record<string, LiveAuditReport>>({});
  let auditStampByScreen = $state<Record<string, string>>({});
  let checkedByKey = $state<Record<string, Record<string, boolean>>>({});
  let lastBatchResults = $state<BatchCaptureResultItem[]>([]);
  let coverageOpen = $state(true);
  let lastTaskId = $state('');
  let auditLoading = $state(false);

  let fileInputEl = $state<HTMLInputElement | null>(null);

  const allScreens = $derived<Screen[]>(task.screens ?? []);
  const tree = $derived(buildFeatureFrameTree(allScreens));

  // Primary screens rendered as top-level result tabs
  const primaryScreens = $derived<Screen[]>(tree.screens.map((b) => b.screen));

  const allAuditableFrames = $derived<Screen[]>(
    allScreens.filter((s) => effectiveFrameRole(s) !== 'reference'),
  );

  // Primary screens that have a route/URL for 1-click background cluster scan
  const primaryRouteScreens = $derived<Screen[]>(
    primaryScreens.filter((s) => Boolean(s.routeHint?.trim() || isHttpUrl(s.livePreviewUrl))),
  );

  // Child frames (Modals / States / Responsive / Shared) grouped into a compact dropdown on the tab bar
  const secondaryFrames = $derived.by<{ id: string; label: string; score?: number }[]>(() => {
    const out: { id: string; label: string; score?: number }[] = [];
    for (let i = 0; i < tree.screens.length; i++) {
      const br = tree.screens[i];
      for (const st of br.states) {
        out.push({ id: st.id, label: `Màn ${i + 1} · ${st.stateLabel || st.name}`, score: st.liveSpecScorePct });
      }
      for (const rp of br.responsives) {
        out.push({ id: rp.id, label: `Màn ${i + 1} · ${rp.stateLabel || rp.name}`, score: rp.liveSpecScorePct });
      }
      for (const cb of br.components) {
        out.push({
          id: cb.component.id,
          label: `Màn ${i + 1} · ${cb.component.componentName || cb.component.name}`,
          score: cb.component.liveSpecScorePct,
        });
        for (const cv of cb.variants) {
          out.push({
            id: cv.id,
            label: `Màn ${i + 1} · ${cb.component.componentName || cb.component.name} / ${cv.stateLabel || cv.name}`,
            score: cv.liveSpecScorePct,
          });
        }
      }
    }
    for (const sc of tree.sharedComponents) {
      out.push({
        id: sc.component.id,
        label: `Dùng chung · ${sc.component.componentName || sc.component.name}`,
        score: sc.component.liveSpecScorePct,
      });
      for (const sv of sc.variants) {
        out.push({
          id: sv.id,
          label: `Dùng chung · ${sc.component.componentName || sc.component.name} / ${sv.stateLabel || sv.name}`,
          score: sv.liveSpecScorePct,
        });
      }
    }
    return out;
  });

  const auditedScreenCount = $derived(
    allScreens.filter((s) => effectiveFrameRole(s) !== 'reference' && typeof s.liveSpecScorePct === 'number').length,
  );

  const isClusterView = $derived(activeTabKey === CLUSTER_KEY);

  const activeScreen = $derived<Screen | null>(
    isClusterView
      ? null
      : allScreens.find((s) => s.id === activeTabKey) ?? primaryScreens[0] ?? allScreens[0] ?? null,
  );

  const isSecondaryActive = $derived(
    Boolean(activeScreen && !primaryScreens.some((p) => p.id === activeScreen.id)),
  );

  const currentAuditKey = $derived(isClusterView ? CLUSTER_KEY : activeScreen?.id ?? '');

  const currentAudit = $derived<LiveAuditReport | null>(
    currentAuditKey ? auditByKey[currentAuditKey] ?? null : null,
  );

  const rawIssueChecks = $derived<LiveAuditCheck[]>(
    (currentAudit?.checks ?? []).filter((c) => c.status !== 'ok'),
  );

  const toleranceFiltered = $derived(filterChecksByTolerance(rawIssueChecks, tolerancePx));

  const issueChecks = $derived<LiveAuditCheck[]>(toleranceFiltered.visible);

  const suppressedMinorCount = $derived(toleranceFiltered.suppressedCount);

  const filteredIssueChecks = $derived<LiveAuditCheck[]>(
    dimFilter === 'all' ? issueChecks : issueChecks.filter((c) => c.category === dimFilter),
  );

  const clusteredIssues = $derived(clusterAuditIssues(filteredIssueChecks));

  const currentDelta = $derived<AuditDeltaSummary | null>(
    currentAuditKey ? deltaByKey[currentAuditKey] ?? null : null,
  );

  const okChecks = $derived<LiveAuditCheck[]>(
    (currentAudit?.checks ?? []).filter((c) => c.status === 'ok'),
  );

  const proofIndex = $derived(buildProofIndex(currentAudit?.checks ?? []));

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
    if (!isClusterView && activeScreen && typeof activeScreen.liveSpecScorePct === 'number') {
      return activeScreen.liveSpecScorePct;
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

  const canShowImage = $derived(!isClusterView && Boolean(refUrl && liveImgUrl));

  function isHttpUrl(url: string | undefined): boolean {
    const u = (url ?? '').trim();
    return u.startsWith('http://') || u.startsWith('https://');
  }

  function defaultOrigin(): string {
    if (chromeStatus?.devServerUrl) return chromeStatus.devServerUrl;
    return ui.devServerHint;
  }

  function buildDefaultUrl(scr: Screen): string {
    if (isHttpUrl(scr.livePreviewUrl)) return (scr.livePreviewUrl ?? '').trim();
    const origin = defaultOrigin();
    const hint = (scr.routeHint ?? '').trim();
    if (hint.startsWith('http://') || hint.startsWith('https://')) return hint;
    if (hint.startsWith('/')) return `${origin}${hint}`;
    if (hint) return `${origin}/${hint}`;
    return `${origin}/`;
  }

  function specScoreToneClass(score: number): string {
    if (score >= 95) return 'text-success';
    if (score >= 80) return 'text-warning';
    return 'text-danger';
  }

  function shortScreenTitle(scr: Screen, idx: number): string {
    const raw = (scr.screenName || scr.name || `Màn ${idx + 1}`).trim();
    const cleaned = raw.replace(/^Màn hình:\s*/i, '').trim();
    return cleaned.length > 26 ? `${cleaned.slice(0, 25)}…` : cleaned;
  }

  function applyAuditReport(key: string, report: LiveAuditReport | null | undefined, stamp = ''): void {
    if (!key || !report) return;
    const prevReport = auditByKey[key];
    const issues = (report.checks ?? []).filter((c) => c.status !== 'ok');
    if (prevReport && prevReport.available && report.available) {
      const prevIssues = (prevReport.checks ?? []).filter((c) => c.status !== 'ok').length;
      const prevStamp = key !== CLUSTER_KEY ? auditStampByScreen[key] ?? '' : '';
      const hasNewStamp = Boolean(stamp && prevStamp && stamp !== prevStamp);
      const countChanged = prevIssues !== issues.length;
      if (countChanged || hasNewStamp) {
        deltaByKey = {
          ...deltaByKey,
          [key]: computeAuditDelta(
            prevIssues,
            issues.length,
            typeof prevReport.specScorePct === 'number' ? prevReport.specScorePct : null,
            typeof report.specScorePct === 'number' ? report.specScorePct : null,
          ),
        };
      }
    }
    auditByKey = { ...auditByKey, [key]: report };
    if (stamp && key !== CLUSTER_KEY) {
      auditStampByScreen = { ...auditStampByScreen, [key]: stamp };
    }
    const prev = checkedByKey[key] ?? {};
    const nextMap: Record<string, boolean> = {};
    for (const item of issues) {
      const defaultChecked = item.category !== 'missing';
      nextMap[item.id] = item.id in prev ? prev[item.id] : defaultChecked;
    }
    checkedByKey = { ...checkedByKey, [key]: nextMap };
    if (issues.length === 0 && report.okCount > 0) {
      showOkChecks = true;
    }
    if (key === currentAuditKey) {
      const oks = (report.checks ?? []).filter((c) => c.status === 'ok');
      selectedCheckId = issues[0]?.id ?? oks[0]?.id ?? '';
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

  async function loadClusterAudit(silent = false): Promise<void> {
    if (!silent) auditLoading = true;
    try {
      const report = await api<LiveAuditReport>(`/api/tasks/${task.id}/live-audit-cluster`);
      applyAuditReport(CLUSTER_KEY, report);
    } catch {
      // Non-blocking
    } finally {
      if (!silent) auditLoading = false;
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
        body: { url: startUrl, forceKounterProfile: true },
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

  // Initialize tab selection & probe Chrome when mounted / task changes
  $effect(() => {
    if (task.id !== lastTaskId) {
      lastTaskId = task.id;
      auditByKey = {};
      auditStampByScreen = {};
      deltaByKey = {};
      tolerancePx = 0;
      groupByCluster = false;
      checkedByKey = {};
      activeTabKey = '';
      selectedCheckId = '';
      autoMatchedScreenId = '';
      extraNote = '';
      lastBatchResults = [];
      coverageOpen = true;
      captureError = '';
      lastFailedAction = null;
    }
    const requested = ui.liveInitialScreenId;
    if (requested && allScreens.some((s) => s.id === requested)) {
      activeTabKey = requested;
      ui.liveInitialScreenId = null;
    } else if (!activeTabKey || (activeTabKey !== CLUSTER_KEY && !allScreens.some((s) => s.id === activeTabKey))) {
      // Pick the first screen that already has a live CSS result, or fallback to first primary screen
      const firstAudited = primaryScreens.find((s) => typeof s.liveSpecScorePct === 'number');
      activeTabKey = firstAudited?.id ?? primaryScreens[0]?.id ?? allScreens[0]?.id ?? '';
    }
    captureError = '';
    void refreshChromeStatus(false);
    if (auditedScreenCount >= 2 && !auditByKey[CLUSTER_KEY]) {
      void loadClusterAudit(true);
    }
  });

  // Sync URL & selector whenever activeScreen changes
  $effect(() => {
    if (!activeScreen) return;
    liveUrl = buildDefaultUrl(activeScreen);
    captureSelector = activeScreen.captureSelector ?? '';
    dimFilter = 'all';
    const rep = auditByKey[activeScreen.id];
    const chks = rep?.checks ?? [];
    selectedCheckId = chks.find((c) => c.status !== 'ok')?.id ?? chks[0]?.id ?? '';
  });

  // Load saved per-screen audit report automatically whenever user clicks any screen tab
  $effect(() => {
    if (isClusterView) {
      if (!auditByKey[CLUSTER_KEY] && auditedScreenCount > 0) {
        void loadClusterAudit(false);
      }
      return;
    }
    if (!activeScreen || !activeScreen.hasLivePreview) return;
    const sid = activeScreen.id;
    const stamp = activeScreen.livePreviewAt || activeScreen.updatedAt || 'init';
    if (auditStampByScreen[sid] === stamp && auditByKey[sid]) return;
    void loadScreenAudit(sid, stamp);
  });

  // Global Cmd+V paste listener
  $effect(() => {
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
            if (!activeScreen) {
              toasts.show('Hãy chọn 1 màn hình cụ thể trước khi dán ảnh đối chiếu.', 'neutral', 3000, { category: 'figma' });
              return;
            }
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
    if (uploadingImage) return;
    if (!activeScreen) {
      toasts.show('Hãy chọn 1 màn hình cụ thể (không phải tab Cả cụm) để gắn ảnh.', 'neutral', 3000, { category: 'figma' });
      return;
    }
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
      const nextAuditMap = { ...auditByKey };
      delete nextAuditMap[activeScreen.id];
      auditByKey = nextAuditMap;
      const nextStampMap = { ...auditStampByScreen };
      delete nextStampMap[activeScreen.id];
      auditStampByScreen = nextStampMap;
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

  async function scanOpenTab(autoMatch = true): Promise<void> {
    if (scanningActive) return;
    if (!chromeStatus?.running) {
      await refreshChromeStatus(false);
    }
    if (!chromeStatus?.running) {
      lastFailedAction = 'open-tab';
      showChromeGuide = true;
      return;
    }
    scanningActive = true;
    captureError = '';
    lastFailedAction = null;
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
        activeTabKey = targetId;
        autoMatchedScreenId = res.autoMatched ? targetId : '';
        const updated = res.task?.screens?.find((s) => s.id === targetId);
        const stamp = updated?.livePreviewAt || updated?.updatedAt || String(Date.now());
        if (res.auditReport) {
          applyAuditReport(targetId, res.auditReport, stamp);
        }
      }
      dimFilter = 'all';
      if (res.auditReport && !res.auditReport.available && res.auditReport.error) {
        captureError = res.auditReport.error;
        lastFailedAction = 'open-tab';
        toasts.error(res.auditReport.error, { category: 'figma', title: 'Soi Live CSS' });
        return;
      }
      const cssErrs = res.auditReport?.cssIssueCount ?? res.auditReport?.issueCount ?? 0;
      const scoreTxt =
        typeof res.auditReport?.specScorePct === 'number'
          ? `Khớp Figma ${res.auditReport.specScorePct.toFixed(0)}% · `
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
      lastFailedAction = 'open-tab';
      toasts.error(captureError, { category: 'figma' });
    } finally {
      scanningActive = false;
    }
  }

  async function scanCluster(): Promise<void> {
    if (scanningCluster) return;
    if (!headlessMode && !chromeStatus?.running) {
      await refreshChromeStatus(false);
    }
    if (!headlessMode && !chromeStatus?.running) {
      lastFailedAction = 'cluster';
      showChromeGuide = true;
      return;
    }
    scanningCluster = true;
    captureError = '';
    lastFailedAction = null;
    const plannedCount = allAuditableFrames.length > 0 ? allAuditableFrames.length : primaryRouteScreens.length;
    toasts.show(
      headlessMode
        ? `Đang chạy Chrome ngầm soi toàn bộ ${plannedCount} case Figma (tự ép rỗng / lỗi / loading / mở component)…`
        : `Đang soi ngầm toàn bộ ${plannedCount} case Figma trên tab nền (tự ép rỗng / lỗi / loading / click mở component)…`,
      'neutral',
      4500,
      { category: 'figma', title: 'Soi ngầm mọi case' },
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
          primaryOnly: false,
          includeAllCases: true,
          headlessOnly: headlessMode,
          waitMs: 1800,
        },
      });
      if (res.task) tasks.upsert(res.task);
      lastBatchResults = res.results ?? [];
      coverageOpen = true;
      // Clear cached screen stamps so clicking any screen tab immediately pulls its fresh audit
      auditStampByScreen = {};
      if (res.clusterAudit?.available) {
        applyAuditReport(CLUSTER_KEY, res.clusterAudit);
        activeTabKey = CLUSTER_KEY;
        showImageCompare = false;
      }
      dimFilter = 'all';
      const failed = (res.results ?? []).filter((r) => !r.ok);
      if (res.capturedCount === 0 || !res.clusterAudit?.available) {
        const reason =
          res.clusterAudit?.error ||
          failed[0]?.error ||
          'Không soi được case nào — kiểm tra app localhost (http/https) đã đăng nhập chưa.';
        captureError = reason;
        lastFailedAction = 'cluster';
        toasts.error(reason, { category: 'figma', title: 'Soi ngầm mọi case' });
        return;
      }
      const manualOrSkipped = failed.length;
      if (manualOrSkipped > 0) {
        captureError = `${manualOrSkipped} case chưa chạy tự động (${failed[0].error || 'cần mở tay hoặc thiếu Route'}). Xem danh sách Độ phủ Case bên dưới.`;
      }
      const dedup = res.clusterAudit?.dedupSavedCount ?? 0;
      const dedupTxt = dedup > 0 ? ` (đã gộp ${dedup} lỗi trùng)` : '';
      const cssErrs = res.clusterAudit?.cssIssueCount ?? res.clusterAudit?.issueCount ?? 0;
      const scoreTxt =
        typeof res.clusterAudit?.specScorePct === 'number'
          ? `Khớp Figma ${res.clusterAudit.specScorePct.toFixed(0)}% · `
          : '';
      toasts.success(
        `Soi ngầm xong ${res.capturedCount}/${res.totalRequested} case: ${scoreTxt}${cssErrs} lỗi CSS${dedupTxt}`,
        { category: 'figma', title: 'Soi ngầm mọi case' },
      );
    } catch (err) {
      captureError = errMessage(err);
      lastFailedAction = 'cluster';
      toasts.error(captureError, { category: 'figma', title: 'Soi ngầm mọi case' });
    } finally {
      scanningCluster = false;
    }
  }

  async function rescanCurrentScreen(): Promise<void> {
    if (!activeScreen) return;
    if (activeScreen.routeHint?.trim() || isHttpUrl(activeScreen.livePreviewUrl)) {
      liveUrl = buildDefaultUrl(activeScreen);
      await captureLiveByUrl();
    } else {
      await scanOpenTab(false);
    }
  }

  async function captureLiveByUrl(): Promise<void> {
    if (capturingUrl) return;
    if (!activeScreen) {
      toasts.show('Hãy chọn 1 màn hình cụ thể trước khi Soi URL thủ công.', 'neutral', 3000, { category: 'figma' });
      return;
    }
    const cleanUrl = liveUrl.trim();
    if (!cleanUrl) return;
    capturingUrl = true;
    captureError = '';
    lastFailedAction = null;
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
          headlessOnly: headlessMode,
          waitMs: 1800,
        },
      });
      if (res.task) tasks.upsert(res.task);
      activeTabKey = activeScreen.id;
      autoMatchedScreenId = '';
      if (res.auditReport) {
        const updated = res.task?.screens?.find((s) => s.id === activeScreen.id);
        applyAuditReport(activeScreen.id, res.auditReport, updated?.livePreviewAt || String(Date.now()));
      }
      showMoreMenu = false;
      if (res.auditReport && !res.auditReport.available && res.auditReport.error) {
        captureError = res.auditReport.error;
        lastFailedAction = 'url';
        toasts.error(res.auditReport.error, { category: 'figma' });
        return;
      }
      toasts.success(`Đã soi ngầm "${activeScreen.name}"!`, { category: 'figma' });
    } catch (err) {
      captureError = errMessage(err);
      lastFailedAction = 'url';
      toasts.error(captureError, { category: 'figma' });
    } finally {
      capturingUrl = false;
    }
  }

  function retryLastFailed(): void {
    if (lastFailedAction === 'cluster') void scanCluster();
    else if (lastFailedAction === 'url') void captureLiveByUrl();
    else void scanOpenTab(true);
  }

  async function copyCssFix(check: LiveAuditCheck): Promise<void> {
    const snippet = formatCssFixSnippet(check);
    if (!snippet) {
      toasts.show('Mục này chưa có thuộc tính CSS cần sửa tự động.', 'neutral', 2400);
      return;
    }
    await copyText(snippet);
    toasts.success('Đã copy đoạn CSS chuẩn Figma!', { category: 'figma', title: 'Copy CSS sửa' });
  }

  async function fixSingleIssue(check: LiveAuditCheck): Promise<void> {
    if (sendingAiFix) return;
    const ownerId =
      !isClusterView && activeScreen
        ? activeScreen.id
        : check.screenIds?.[0] ?? activeScreen?.id ?? '';
    if (!ownerId) return;
    sendingAiFix = true;
    try {
      const line = formatIssueLine(check);
      const fixCss = formatCssFixSnippet(check);
      const feedbackNote = fixCss
        ? `User selected 1 confirmed Figma CSS Spec discrepancy (FIX TO 100% FIGMA):\n${line}\n\nTarget CSS:\n${fixCss}`
        : `User selected 1 confirmed Figma CSS Spec discrepancy (FIX TO 100% FIGMA):\n${line}`;
      const ok = await tasks.runVisualParityFix({
        screenId: ownerId,
        feedbackNote,
      });
      if (ok) {
        toasts.success(`Đã gửi lỗi "${check.label}" cho ${ui.agentLabel} sửa ngay!`, {
          category: 'antigravity',
          title: 'Fix riêng 1 lỗi',
        });
      }
    } finally {
      sendingAiFix = false;
    }
  }

  function toggleHeadlessMode(): void {
    headlessMode = !headlessMode;
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(HEADLESS_STORAGE_KEY, headlessMode ? '1' : '0');
      }
    } catch {
      // ignore storage failure
    }
  }

  function focusCheck(checkId: string): void {
    selectedCheckId = checkId;
    if (!isClusterView && canShowImage) {
      showImageCompare = true;
    }
  }

  function selectTab(key: string): void {
    activeTabKey = key;
    dimFilter = 'all';
    const rep = auditByKey[key];
    const chks = rep?.checks ?? [];
    selectedCheckId = chks.find((c) => c.status !== 'ok')?.id ?? chks[0]?.id ?? '';
    if (key === CLUSTER_KEY) {
      showImageCompare = false;
      if (!auditByKey[CLUSTER_KEY]) {
        void loadClusterAudit(false);
      }
    } else if (auditByKey[key]?.available && activeScreen) {
      showImageCompare = true;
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

  function screenTabScore(scr: Screen): number | null {
    const rep = auditByKey[scr.id];
    if (rep?.available && typeof rep.specScorePct === 'number') return rep.specScorePct;
    if (typeof scr.liveSpecScorePct === 'number') return scr.liveSpecScorePct;
    return null;
  }

  function formatIssueLine(item: LiveAuditCheck): string {
    const sel = item.selector ? ` (${item.selector})` : '';
    const shared = detectSharedComponent(item);
    const sharedNote = shared
      ? ` [Cảnh báo component chung: ${shared.source} — cẩn thận tránh sửa global ảnh hưởng màn khác]`
      : '';
    return `- [${categoryTag(item.category)}] ${item.label}${sel}: ${item.detail}${sharedNote}`;
  }

  function buildFixPayload(): {
    screenId?: string;
    screenIds?: string[];
    feedbackNote?: string;
    notesById?: Record<string, string>;
    scopeLabel?: string;
  } {
    const note = extraNote.trim();
    if (isClusterView) {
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

  function askInChat(): void {
    const scopeName = isClusterView
      ? `Cụm màn hình (${currentAudit?.screenCount ?? (task.screens ?? []).length} màn)`
      : (activeScreen?.name ?? task.title);
    const issues = selectedIssues.length > 0 ? selectedIssues : issueChecks;
    const score =
      currentAudit?.available && typeof currentAudit.specScorePct === 'number'
        ? `${currentAudit.specScorePct}%`
        : null;
    const lines: string[] = [
      `Mình đang soi Live CSS cho "${scopeName}"${score ? ` (độ khớp Figma: ${score})` : ''}:`,
    ];
    if (liveUrl.trim()) lines.push(`- URL đang soi: ${liveUrl.trim()}`);
    if (issues.length > 0) {
      lines.push(`- Các điểm lệch đang quan tâm (${Math.min(issues.length, 15)}/${issues.length}):`);
      for (const item of issues.slice(0, 15)) {
        lines.push(formatIssueLine(item));
      }
    } else {
      lines.push('- Chưa có điểm lệch cụ thể được chọn; cần hỗ trợ kiểm tra CSS / spacing / token so với Figma.');
    }
    if (extraNote.trim()) lines.push(`- Ghi chú thêm: ${extraNote.trim()}`);
    lines.push('', 'Hãy phân tích các điểm lệch trên, chỉ rõ file SCSS/HTML tương ứng và đề xuất cách chỉnh gọn nhất.');
    ui.sendToAgentChat({
      contextLabel: `Live CSS · ${isClusterView ? 'Cụm màn' : (activeScreen?.name ?? 'Audit')}`,
      sourceTab: 'live',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  async function sendToAiFix(): Promise<void> {
    if (sendingAiFix) return;
    sendingAiFix = true;
    try {
      const payload = buildFixPayload();
      const ok = await tasks.runVisualParityFix(payload);
      if (ok) {
        toasts.success(
          selectedCount > 0
            ? `Đã gửi ${selectedCount} lỗi CSS đã duyệt cho ${ui.agentLabel} tự Fix!`
            : `Đã gửi yêu cầu chỉnh sửa chuẩn Figma cho ${ui.agentLabel}!`,
          { category: 'antigravity', title: 'AI Fix CSS Live' },
        );
      }
    } finally {
      sendingAiFix = false;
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

  function coverageStatusText(r: BatchCaptureResultItem): string {
    if (r.ok) {
      return typeof r.specScorePct === 'number' ? `${r.specScorePct.toFixed(0)}%` : 'Đã soi';
    }
    if (r.status === 'needs_manual') return 'Cần mở tay';
    if (r.status === 'skipped_no_route') return 'Thiếu Route';
    return 'Lỗi';
  }

  function coverageStatusCls(r: BatchCaptureResultItem): string {
    if (r.ok) {
      if (typeof r.specScorePct === 'number' && r.specScorePct < 80) return 'text-danger';
      if (typeof r.specScorePct === 'number' && r.specScorePct < 95) return 'text-warning';
      return 'text-success';
    }
    if (r.status === 'needs_manual' || r.status === 'skipped_no_route') return 'text-warning';
    return 'text-danger';
  }

  function toneForCheck(chk: LiveAuditCheck): 'error' | 'missing' | 'ok' {
    if (chk.status === 'ok') return 'ok';
    if (chk.status === 'missing') return 'missing';
    return 'error';
  }

  function resolveCheckFigmaImage(item: LiveAuditCheck): string {
    if (!isClusterView) {
      return refUrl;
    }
    const ownerId = item.screenIds?.[0] ?? '';
    if (!ownerId) return '';
    const ownerScreen = allScreens.find((s) => s.id === ownerId);
    if (!ownerScreen || !ownerScreen.hasReferencePng) return '';
    return taskFileUrl(task.id, `screens/${ownerScreen.id}/reference.png`, ownerScreen.updatedAt || task.updatedAt);
  }
</script>

<div class="flex h-full min-h-0 flex-col overflow-hidden bg-bg">
  <input
    bind:this={fileInputEl}
    type="file"
    accept="image/png,image/jpeg,image/webp"
    class="hidden"
    onchange={handleFilePicked}
  />

  <!-- BAR 1: Single Flush Command Bar -->
  <header class="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-line px-3.5">
    <div class="flex min-w-0 items-center gap-2">
      <button
        type="button"
        onclick={() => {
          if (chromeStatus?.source !== 'main-chrome') showChromeGuide = !showChromeGuide;
          else void refreshChromeStatus(false);
        }}
        title={chromeStatus?.source === 'main-chrome'
          ? 'Đã nối Chrome chính (giữ nguyên đăng nhập) — bấm để kiểm tra lại'
          : 'Bấm để xem hướng dẫn nối Chrome chính'}
        class="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border border-line bg-surface px-2 text-[11px] font-medium text-fg transition-colors hover:border-line-strong hover:bg-surface-2"
      >
        <Globe size={11.5} class={chromeStatus?.running ? 'text-success' : 'text-warning'} aria-hidden="true" />
        <span>{chromeShortLabel()}</span>
      </button>

      <button
        type="button"
        onclick={toggleHeadlessMode}
        title="Bật/tắt chạy Chrome Headless ngầm hoàn toàn (dùng profile đăng nhập Kounter, không mở cửa sổ Chrome)"
        class={cx(
          'inline-flex h-7 shrink-0 items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
          headlessMode
            ? 'border-accent/55 bg-accent-soft text-fg-strong'
            : 'border-line bg-surface text-muted hover:border-line-strong hover:text-fg-strong',
        )}
      >
        <span class={cx('size-1.5 rounded-full', headlessMode ? 'bg-accent' : 'bg-muted/50')}></span>
        <span>Chạy ngầm</span>
      </button>

      {#if activeScreen && !isClusterView}
        {#if isHttpUrl(activeScreen.livePreviewUrl)}
          <code class="hidden max-w-[320px] truncate font-mono text-[10.5px] text-muted @min-[860px]:inline" title={activeScreen.livePreviewUrl}>
            {activeScreen.livePreviewUrl}
          </code>
        {:else if activeScreen.routeHint}
          <code class="hidden max-w-[260px] truncate font-mono text-[10.5px] text-muted @min-[860px]:inline" title={activeScreen.routeHint}>
            {activeScreen.routeHint}
          </code>
        {/if}
      {/if}
    </div>

    <div class="flex shrink-0 items-center gap-1.5">
      {#if canShowImage}
        <button
          type="button"
          onclick={() => (showImageCompare = !showImageCompare)}
          class={cx(
            'inline-flex h-7 items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
            showImageCompare
              ? 'border-line-strong bg-surface-2 text-fg-strong'
              : 'border-line bg-surface text-muted hover:text-fg-strong',
          )}
          title="Bật/tắt ảnh đối chiếu trực quan Figma ↔ Live"
        >
          <Eye size={11.5} aria-hidden="true" />
          Ảnh
        </button>
      {/if}

      {#if primaryRouteScreens.length > 0}
        <Button
          size="xs"
          variant="secondary"
          icon={Layers}
          loading={scanningCluster}
          onclick={scanCluster}
          title="Soi ngầm tất cả màn chính, Empty/Error/Loading và Component có trigger click qua tab nền"
        >
          {scanningCluster ? 'Đang soi…' : `Tất cả case (${allAuditableFrames.length})`}
        </Button>
      {/if}

      <Button
        size="xs"
        variant="primary"
        icon={Camera}
        loading={scanningActive}
        onclick={() => scanOpenTab(true)}
        title="Tự nhận diện màn hình / modal đang mở trên Chrome và soi CSS với Figma"
      >
        {scanningActive ? 'Đang soi…' : 'Soi màn đang mở'}
      </Button>

      <button
        type="button"
        onclick={() => (showMoreMenu = !showMoreMenu)}
        aria-label="Tùy chọn nâng cao"
        title="Soi URL thủ công, CSS Selector, Tải ảnh, Cài Chrome"
        class={cx(
          'flex size-7 items-center justify-center rounded-md border transition-colors',
          showMoreMenu
            ? 'border-line-strong bg-surface-2 text-fg-strong'
            : 'border-line bg-surface text-muted hover:border-line-strong hover:text-fg-strong',
        )}
      >
        <Ellipsis size={13} aria-hidden="true" />
      </button>
    </div>
  </header>

  <!-- 1-Line Chrome / Headless Login Strip -->
  {#if headlessMode && chromeStatus && !chromeStatus.hasHeadlessProfile && chromeStatus.source !== 'kounter-chrome'}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-info/35 bg-surface/65 px-3.5 py-1.5 text-[11px]">
      <p class="min-w-0 flex-1 text-fg">
        Chế độ <strong class="font-medium">chạy ngầm</strong> (Chrome không mở cửa sổ) đã bật. Nếu app của bạn cần đăng nhập, bấm <strong class="font-medium">Đăng nhập 1 lần</strong> để lưu phiên vào profile riêng của Kounter (từ sau chạy ngầm 100%).
      </p>
      <Button size="xs" variant="primary" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
        Đăng nhập 1 lần
      </Button>
    </div>
  {:else if (!headlessMode && chromeStatus && !chromeStatus.running) || (showChromeGuide && chromeStatus?.source !== 'main-chrome')}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/35 bg-warning-soft/35 px-3.5 py-1.5 text-[11px]">
      <p class="min-w-0 flex-1 text-fg">
        Chưa nối Chrome: copy link <code class="rounded-[4px] bg-bg px-1.5 py-0.5 font-mono text-[10.5px] text-fg-strong">{REMOTE_DEBUG_URL}</code> dán vào thanh địa chỉ Chrome để bật kết nối, hoặc dùng nút <strong class="font-medium">Chrome riêng</strong>.
      </p>
      <div class="flex items-center gap-1.5">
        <Button size="xs" variant="primary" icon={ClipboardCopy} onclick={copyRemoteDebugUrl}>Copy link</Button>
        <Button size="xs" variant="secondary" icon={RefreshCw} loading={checkingChrome} onclick={() => refreshChromeStatus(false)}>
          Kiểm tra lại
        </Button>
        {#if !chromeStatus?.running}
          <Button size="xs" variant="ghost" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
            Chrome riêng
          </Button>
        {/if}
      </div>
    </div>
  {/if}

  <!-- Collapsible Overflow Drawer (Manual URL / Selector / Tabs / Prompt) -->
  {#if showMoreMenu}
    <div class="flex shrink-0 flex-col gap-2 border-b border-line bg-surface/55 px-3.5 py-2.5 text-[11.5px]">
      <div class="flex flex-wrap items-center gap-1.5">
        <div class="min-w-[200px] flex-1">
          <Input
            mono
            inputSize="sm"
            bind:value={liveUrl}
            placeholder={`${ui.devServerHint}/...`}
            aria-label="URL cần soi thủ công"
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
        <Button size="xs" variant="secondary" icon={Camera} loading={capturingUrl} disabled={!activeScreen} onclick={captureLiveByUrl}>
          Soi URL
        </Button>
        <Button size="xs" variant="ghost" icon={Upload} loading={uploadingImage} disabled={!activeScreen} onclick={() => fileInputEl?.click()}>
          Tải ảnh / ⌘V
        </Button>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2 text-[11px]">
        <div class="flex min-w-0 flex-1 items-center gap-1.5">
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
            <span class="text-muted">Tự dùng tab nền khi soi URL / cả cụm</span>
          {/if}
          {#if chromeStatus?.running}
            <Button size="xs" variant="ghost" icon={RefreshCw} loading={probingTabs} onclick={() => refreshChromeStatus(true)}>
              Tải tab
            </Button>
          {/if}
        </div>
        <div class="flex flex-wrap items-center gap-1">
          <Button size="xs" variant="ghost" icon={ClipboardCopy} onclick={copyRemoteDebugUrl}>
            Link Chrome
          </Button>
          <Button size="xs" variant="ghost" icon={Globe} loading={launchingChrome} onclick={launchKounterChrome}>
            Chrome riêng
          </Button>
        </div>
      </div>
    </div>
  {/if}

  {#if captureError}
    <div class="shrink-0 border-b border-line px-3.5 py-2">
      <ErrorBanner compact error={captureError} area="Soi Live CSS" onretry={retryLastFailed} />
    </div>
  {/if}

  <!-- BAR 2: Unified Screen Tabs + Compact Inline Score (Eliminates redundant Summary Strip!) -->
  {#if allScreens.length > 0}
    <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/40 px-3.5">
      <div class="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto">
        {#if auditedScreenCount >= 2 || auditByKey[CLUSTER_KEY]?.available}
          {@const clScore = auditByKey[CLUSTER_KEY]?.specScorePct}
          <button
            type="button"
            onclick={() => selectTab(CLUSTER_KEY)}
            class={cx(
              'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-2.5 text-[11.5px] font-medium whitespace-nowrap transition-colors',
              isClusterView
                ? 'border-line-strong bg-fg-strong text-bg'
                : 'border-transparent text-muted hover:bg-surface-2 hover:text-fg-strong',
            )}
          >
            <span>Cả cụm ({auditByKey[CLUSTER_KEY]?.screenCount ?? auditedScreenCount})</span>
            {#if typeof clScore === 'number'}
              <span class="font-mono text-[10px] opacity-85 tabular-nums">{clScore.toFixed(0)}%</span>
            {/if}
          </button>
        {/if}

        {#each primaryScreens as scr, idx (scr.id)}
          {@const isActive = !isClusterView && activeScreen?.id === scr.id}
          {@const sc = screenTabScore(scr)}
          <button
            type="button"
            onclick={() => selectTab(scr.id)}
            title={scr.name}
            class={cx(
              'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-md border px-2.5 text-[11.5px] whitespace-nowrap transition-colors',
              isActive
                ? 'border-line-strong bg-surface-2 font-medium text-fg-strong'
                : 'border-transparent text-muted hover:bg-surface-2/70 hover:text-fg-strong',
            )}
          >
            <span>{shortScreenTitle(scr, idx)}</span>
            {#if sc !== null}
              <span class={cx('font-mono text-[10.5px] tabular-nums', sc >= 95 ? 'text-success' : sc >= 80 ? 'text-warning' : 'text-danger')}>
                {sc.toFixed(0)}%
              </span>
            {:else}
              <span class="font-mono text-[10px] opacity-55">—</span>
            {/if}
          </button>
        {/each}

        {#if secondaryFrames.length > 0}
          <Select
            inputSize="sm"
            align="right"
            minMenuWidth={220}
            class="max-w-[200px] shrink-0"
            ariaLabel="Chọn Modal hoặc Trạng thái con"
            placeholder={`Modal / State (${secondaryFrames.length})`}
            value={isSecondaryActive && activeScreen ? activeScreen.id : ''}
            onvaluechange={(v) => {
              if (v) selectTab(v);
            }}
            options={secondaryFrames.map<SelectOption>((sf) => ({
              value: sf.id,
              label: `${sf.label}${typeof sf.score === 'number' ? ` (${sf.score.toFixed(0)}%)` : ''}`,
            }))}
          />
        {/if}
      </div>

      <!-- Inline Compact Score & Rescan (replaces heavy bordered Summary Strip) -->
      <div class="flex shrink-0 items-center gap-2 text-[11px]">
        {#if activeSpecScore !== null}
          <span
            class={cx('font-mono font-medium tabular-nums', specScoreToneClass(activeSpecScore))}
            title="Tỉ lệ thuộc tính CSS (font, cỡ chữ, khoảng cách, màu, viền, bo góc, bóng…) đúng với thiết kế Figma. 100% = giống hoàn toàn."
          >
            Khớp Figma {activeSpecScore.toFixed(1)}%
          </span>
        {/if}
        {#if currentDelta && currentDelta.diff !== 0}
          <span
            class={cx(
              'rounded-[4px] border px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums',
              currentDelta.diff < 0
                ? 'border-success/40 bg-success-soft/50 text-success'
                : 'border-warning/45 bg-warning-soft/50 text-warning',
            )}
            title={`Trước: ${currentDelta.prevIssues} lỗi → Hiện tại: ${currentDelta.currIssues} lỗi`}
          >
            {currentDelta.diff < 0 ? `↓ giảm ${Math.abs(currentDelta.diff)} lỗi` : `↑ +${currentDelta.diff} lỗi`}
          </span>
        {/if}
        {#if isClusterView && (currentAudit?.dedupSavedCount ?? 0) > 0}
          <span
            class="hidden text-[10.5px] text-muted sm:inline"
            title="Cùng một lỗi CSS xuất hiện ở nhiều màn (thường do component dùng chung) được gộp lại để chỉ cần sửa 1 lần"
          >
            gộp {currentAudit?.dedupSavedCount} lỗi lặp lại
          </span>
        {:else if !isClusterView && (currentAudit?.spatialMatchedCount ?? 0) > 0}
          <span
            class="hidden text-[10.5px] text-info sm:inline"
            title="Màn hình đang hiển thị dữ liệu thật khác Figma; Kounter khớp theo vị trí cho {currentAudit?.spatialMatchedCount} vùng có nội dung thay đổi (danh sách, tên người dùng…) nên chữ khác nhau không bị tính là lỗi"
          >
            Dữ liệu thật · khớp theo vị trí {currentAudit?.spatialMatchedCount} vùng
          </span>
        {:else if activeScreen && autoMatchedScreenId === activeScreen.id}
          <span class="hidden text-[10.5px] text-muted sm:inline" title="Kounter tự tìm đúng màn hình Figma tương ứng với trang đang mở">
            tự khớp màn
          </span>
        {/if}

      {#if activeScreen && !isClusterView}
          <button
            type="button"
            disabled={capturingUrl || scanningActive}
            onclick={rescanCurrentScreen}
            title="Soi lại riêng màn hình này"
            class="inline-flex h-6.5 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong disabled:opacity-45"
          >
            <RefreshCw size={10.5} class={capturingUrl || scanningActive ? 'animate-spin' : ''} aria-hidden="true" />
            Soi lại
          </button>
        {/if}
      </div>
    </div>
  {/if}

  <!-- Visual Proof Overlay & 1-1 Inspector Pane -->
  {#if showImageCompare && canShowImage}
    <LiveVisualProof
      {refUrl}
      {liveImgUrl}
      checks={currentAudit?.checks ?? []}
      {selectedCheckId}
      badgeById={proofIndex.badgeById}
      onselect={(id) => (selectedCheckId = id)}
      oncopyfix={copyCssFix}
      onfixsingle={fixSingleIssue}
    />
  {/if}

  <!-- MAIN CONTENT: Full-Height Flat Issue Rows -->
  <div class="flex min-h-0 flex-1 flex-col overflow-y-auto">
    {#if allScreens.length === 0}
      <div class="flex flex-1 items-center justify-center p-6 text-[12.5px] text-muted">
        Feature này chưa có màn hình Figma nào để soi.
      </div>
    {:else if auditLoading}
      <div class="flex flex-1 items-center justify-center p-6 text-[12px] text-muted">
        Đang đối chiếu CSS (Font, Size, Padding, Màu, Border, Radius, Shadow)…
      </div>
    {:else if !currentAudit?.available}
      <div class="mx-auto my-auto flex max-w-md flex-col items-center gap-3 p-8 text-center">
        {#if currentAudit?.error}
          <ErrorBanner
            class="w-full text-left"
            error={currentAudit.error}
            area="Soi Live CSS"
            onretry={rescanCurrentScreen}
          />
        {:else}
          <Camera size={22} class="text-muted" aria-hidden="true" />
          <div class="space-y-1">
            <p class="text-[13.5px] font-medium text-fg-strong">Màn hình này chưa có kết quả Soi Live</p>
            <p class="text-[12px] leading-relaxed text-muted">
              Mở đúng màn hình hoặc modal trên Chrome rồi bấm Soi màn đang mở, hoặc chạy Soi cả cụm.
            </p>
          </div>
        {/if}
      </div>
    {:else}
      {#if isClusterView && lastBatchResults.length > 0}
        {@const okBatchCount = lastBatchResults.filter((r) => r.ok).length}
        <div class="shrink-0 border-b border-line bg-surface/25 px-4 py-2 text-[11px]">
          <div class="flex items-center justify-between gap-2">
            <button
              type="button"
              onclick={() => (coverageOpen = !coverageOpen)}
              class="inline-flex items-center gap-1 font-medium text-fg-strong"
            >
              <ChevronRight size={11.5} class={cx('transition-transform', coverageOpen && 'rotate-90')} aria-hidden="true" />
              <span>Độ phủ Case Figma: {okBatchCount}/{lastBatchResults.length} đã soi ngầm</span>
            </button>
            <span class="text-[10px] text-muted">Bấm vào từng case để xem chi tiết</span>
          </div>
          {#if coverageOpen}
            <div class="mt-2 grid max-h-[150px] grid-cols-1 gap-1 overflow-y-auto sm:grid-cols-2 lg:grid-cols-3">
              {#each lastBatchResults as item (item.screenId)}
                <button
                  type="button"
                  onclick={() => selectTab(item.screenId)}
                  title={item.error || item.planLabel || item.screenName}
                  class="flex items-center justify-between gap-2 rounded-[4px] border border-line bg-bg px-2 py-1 text-left transition-colors hover:border-line-strong"
                >
                  <div class="min-w-0 flex-1">
                    <div class="truncate text-[10.5px] font-medium text-fg-strong">
                      {item.screenName || item.screenId}{item.stateLabel ? ` · ${item.stateLabel}` : ''}
                    </div>
                    <div class="truncate font-mono text-[9.5px] text-muted">
                      {item.planLabel || 'Data thật'}
                    </div>
                  </div>
                  <span class={cx('shrink-0 font-mono text-[10px] font-medium tabular-nums', coverageStatusCls(item))}>
                    {coverageStatusText(item)}
                  </span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      <!-- Compact 1-Line Dimension Filter Strip -->
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-2">
        <div class="flex flex-wrap items-center gap-1">
          <button
            type="button"
            onclick={() => (dimFilter = 'all')}
            class={cx(
              'rounded-[4px] border px-2 py-0.5 text-[11px] font-medium transition-colors',
              dimFilter === 'all'
                ? 'border-line-strong bg-fg-strong text-bg'
                : 'border-transparent text-muted hover:bg-surface-2 hover:text-fg-strong',
            )}
          >
            Tất cả ({issueChecks.length})
          </button>
          {#each dimensionChips as dc (dc.id)}
            <button
              type="button"
              onclick={() => (dimFilter = dimFilter === dc.id ? 'all' : dc.id)}
              class={cx(
                'inline-flex items-center gap-1 rounded-[4px] border px-2 py-0.5 font-mono text-[10.5px] transition-colors',
                dimFilter === dc.id
                  ? 'border-line-strong bg-fg-strong text-bg'
                  : dc.failed > 0
                    ? 'border-line bg-surface text-fg hover:border-line-strong'
                    : 'border-transparent text-muted/75 hover:text-fg-strong',
              )}
            >
              <span>{dc.label}</span>
              <span class={dimFilter === dc.id ? 'opacity-85' : dc.failed > 0 ? 'text-danger' : 'text-success'}>
                {dc.failed > 0 ? dc.failed : '✓'}
              </span>
            </button>
          {/each}
        </div>

        {#if issueChecks.length > 0 || suppressedMinorCount > 0}
          <div class="flex flex-wrap items-center gap-2">
            <!-- Pixel Tolerance Selector -->
            <div class="inline-flex items-center overflow-hidden rounded-[4px] border border-line bg-bg text-[10.5px]" role="group" aria-label="Ngưỡng dung sai pixel">
              {#each [{ v: 0 as AuditTolerancePx, label: '0px' }, { v: 1 as AuditTolerancePx, label: '±1px' }, { v: 2 as AuditTolerancePx, label: '±2px' }] as tol (tol.v)}
                <button
                  type="button"
                  aria-pressed={tolerancePx === tol.v}
                  onclick={() => (tolerancePx = tol.v)}
                  title={tol.v === 0 ? 'Khắt khe 0px' : `Ẩn lệch subpixel ≤ ${tol.v}px`}
                  class={cx(
                    'px-1.5 py-0.5 font-mono transition-colors',
                    tolerancePx === tol.v ? 'bg-fg-strong font-medium text-bg' : 'text-muted hover:text-fg-strong',
                  )}
                >
                  {tol.label}
                </button>
              {/each}
            </div>
            {#if suppressedMinorCount > 0}
              <span class="font-mono text-[10px] text-muted">ẩn {suppressedMinorCount} lệch nhỏ</span>
            {/if}
            {#if groupByCluster || (filteredIssueChecks.length > 1 && clusteredIssues.length < filteredIssueChecks.length)}
              <button
                type="button"
                aria-pressed={groupByCluster}
                onclick={() => (groupByCluster = !groupByCluster)}
                class={cx(
                  'inline-flex items-center gap-1 rounded-[4px] border px-2 py-0.5 text-[10.5px] transition-colors',
                  groupByCluster
                    ? 'border-line-strong bg-surface-2 font-medium text-fg-strong'
                    : 'border-line bg-bg text-muted hover:text-fg-strong',
                )}
              >
                <Layers size={10.5} aria-hidden="true" />
                {groupByCluster ? `Đang gom (${clusteredIssues.length} cụm)` : `Gom lỗi trùng (${clusteredIssues.length})`}
              </button>
            {/if}
            {#if issueChecks.length > 0}
              <button
                type="button"
                onclick={toggleAllIssues}
                class="text-[11px] text-muted transition-colors hover:text-fg-strong hover:underline"
              >
                {selectedCount === issueChecks.length ? 'Bỏ chọn tất cả' : 'Chọn tất cả'}
              </button>
            {/if}
          </div>
        {/if}
      </div>

      {#if groupByCluster && clusteredIssues.length > 0}
        <div class="divide-y divide-line border-b border-line bg-surface/25">
          {#each clusteredIssues as cl (cl.key)}
            {@const allInClusterChecked = cl.items.every((c) => Boolean(activeCheckedMap[c.id]))}
            <div class="flex items-start justify-between gap-3 px-4 py-2.5 hover:bg-surface/60">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="rounded-full border border-danger/35 bg-danger-soft/50 px-1.5 py-0.2 font-mono text-[10px] font-semibold text-danger">
                    ×{cl.items.length}
                  </span>
                  <span class="font-mono text-[11.5px] font-medium text-fg-strong">{cl.signature}</span>
                </div>
                <div class="mt-1 flex flex-wrap items-center gap-1 text-[10.5px] text-muted">
                  {#each cl.items.slice(0, 5) as ci (ci.id)}
                    <button
                      type="button"
                      onclick={() => focusCheck(ci.id)}
                      class="rounded border border-line bg-bg px-1.5 py-0.2 hover:border-line-strong hover:text-fg-strong"
                    >
                      {ci.label}
                    </button>
                  {/each}
                  {#if cl.items.length > 5}
                    <span class="text-subtle">+{cl.items.length - 5} phần tử khác</span>
                  {/if}
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-1.5">
                {#if cl.combinedCssFix}
                  <button
                    type="button"
                    onclick={async () => {
                      try {
                        await copyText(cl.combinedCssFix);
                        toasts.success(`Đã copy CSS sửa cho cụm ×${cl.items.length}!`);
                      } catch (err) {
                        toasts.error(errMessage(err), { title: 'Copy CSS' });
                      }
                    }}
                    class="inline-flex h-6 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-fg hover:border-line-strong"
                  >
                    <Copy size={10} /> Copy CSS
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={() => {
                    const next = { ...activeCheckedMap };
                    for (const ci of cl.items) next[ci.id] = !allInClusterChecked;
                    checkedByKey = { ...checkedByKey, [currentAuditKey]: next };
                  }}
                  class="inline-flex h-6 items-center rounded-[4px] border border-line bg-surface px-2 text-[10.5px] text-fg-strong hover:border-line-strong"
                >
                  {allInClusterChecked ? 'Bỏ chọn cụm' : 'Chọn cả cụm'}
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <!-- Flat Hairline-Divided Issue Rows -->
      {#if issueChecks.length === 0}
        <div class="flex items-center gap-2.5 border-b border-line bg-success-soft/20 px-4 py-3.5 text-success">
          <CheckCircle2 size={16} aria-hidden="true" class="shrink-0" />
          <div class="text-[12px]">
            {#if suppressedMinorCount > 0}
              <span class="font-medium">0 lỗi vượt ngưỡng ±{tolerancePx}px</span>
              <span class="ml-1.5 text-muted">— đã ẩn {suppressedMinorCount} lệch subpixel nhỏ (chọn 0px để xem toàn bộ).</span>
            {:else}
              <span class="font-medium">Chuẩn 100% Figma Spec</span>
              <span class="ml-1.5 text-muted">— không có sai lệch Font, Size, Padding, Màu, Border, Radius hay Shadow.</span>
            {/if}
          </div>
        </div>
      {:else if filteredIssueChecks.length === 0}
        <div class="px-4 py-4 text-[12px] text-success">
          Nhóm thuộc tính này đã đạt chuẩn Figma.
        </div>
      {:else}
        <div class="divide-y divide-line">
          {#each filteredIssueChecks as item (item.id)}
            {@const isChecked = Boolean(activeCheckedMap[item.id])}
            {@const isFocused = selectedCheckId === item.id}
            {@const badge = proofIndex.badgeById[item.id]}
            {@const failedProps = (item.props ?? []).filter((p) => !p.ok)}
            {@const fixSnippet = formatCssFixSnippet(item)}
            {@const sharedInfo = detectSharedComponent(item)}
            {@const rowFigmaUrl = resolveCheckFigmaImage(item)}
            <div
              class={cx(
                'flex items-start gap-3 border-l-2 px-4 py-2.5 transition-colors hover:bg-surface/60',
                isFocused ? 'border-l-danger bg-surface/55' : 'border-l-transparent',
                isChecked ? 'text-fg-strong' : 'opacity-65 hover:opacity-95',
              )}
            >
              <input
                type="checkbox"
                checked={isChecked}
                aria-label={`Chọn gửi AI sửa: ${item.label}`}
                onchange={() => toggleIssueCheck(item.id)}
                class="mt-1 size-3.5 shrink-0 cursor-pointer accent-fg-strong"
              />
              <button
                type="button"
                onclick={() => focusCheck(item.id)}
                class="min-w-0 flex-1 text-left"
              >
                <div class="flex flex-wrap items-center gap-2">
                  {#if badge}
                    <span
                      class={cx(
                        'inline-flex h-4 min-w-[16px] items-center justify-center rounded-full px-1 font-mono text-[9.5px] font-bold leading-none text-white',
                        item.status === 'missing' ? 'bg-warning text-bg' : 'bg-danger',
                      )}
                    >
                      {badge}
                    </span>
                  {/if}
                  <span class={cx('rounded-[4px] border px-1.5 py-px font-mono text-[10px]', categoryPillCls(item.category))}>
                    {categoryTag(item.category)}
                  </span>
                  <span class="text-[12.5px] font-medium text-fg-strong">{item.label}</span>
                  {#if item.selector}
                    <code class="font-mono text-[10.5px] text-muted">{item.selector}</code>
                  {/if}
                  {#if item.screenNames && item.screenNames.length > 1}
                    <span class="font-mono text-[10px] text-muted" title={item.screenNames.join(', ')}>
                      · {item.screenNames.length} màn
                    </span>
                  {:else if isClusterView && item.screenNames && item.screenNames.length === 1}
                    <span class="text-[10.5px] text-muted">· {item.screenNames[0]}</span>
                  {/if}
                  {#if sharedInfo}
                    <span
                      class="inline-flex items-center gap-1 rounded-[4px] border border-warning/45 bg-warning-soft/40 px-1.5 py-px text-[10px] font-medium text-warning"
                      title={sharedInfo.reason}
                    >
                      <AlertTriangle size={10} aria-hidden="true" class="shrink-0" />
                      <span>Component chung ({sharedInfo.source}) · Sửa có thể ảnh hưởng chỗ khác</span>
                    </span>
                  {/if}
                </div>

                {#if failedProps.length > 0}
                  <div class="mt-1.5 flex flex-wrap gap-1.5">
                    {#each failedProps as fp, fi (`${fp.prop}-${fi}`)}
                      <span class="inline-flex flex-wrap items-center gap-1.5 rounded-[4px] border border-danger/35 bg-danger-soft/20 px-2 py-0.5 font-mono text-[10.5px] text-fg-strong">
                        <span class="font-medium text-fg-strong">{fp.prop}:</span>
                        <span class="inline-flex items-center gap-1 text-danger">
                          <span class="opacity-85">Output:</span>
                          {#if fp.swatchLive}
                            <span class="size-2.5 shrink-0 rounded-[2px] border border-line-strong" style={`background:${fp.swatchLive}`}></span>
                          {/if}
                          <span class="font-medium">{fp.live}</span>
                        </span>
                        <span class="text-muted/70" aria-hidden="true">|</span>
                        <span class="inline-flex items-center gap-1 text-success">
                          <span class="opacity-85">Figma:</span>
                          {#if fp.swatchFigma}
                            <span class="size-2.5 shrink-0 rounded-[2px] border border-line-strong" style={`background:${fp.swatchFigma}`}></span>
                          {/if}
                          <span class="font-medium">{fp.figma}</span>
                        </span>
                      </span>
                    {/each}
                  </div>
                {:else}
                  <p class="mt-0.5 break-words font-mono text-[11px] leading-relaxed text-muted">
                    {item.detail}
                  </p>
                {/if}

                {#if item.figmaRect && rowFigmaUrl}
                  <div class="mt-2 flex items-center">
                    <LiveElementCrop
                      src={rowFigmaUrl}
                      rect={item.figmaRect}
                      tone={toneForCheck(item)}
                      label="Vị trí trên Figma"
                      maxW={180}
                      maxH={50}
                      compact
                    />
                  </div>
                {/if}
              </button>

              {#if fixSnippet}
                <button
                  type="button"
                  onclick={() => copyCssFix(item)}
                  title="Copy CSS sửa theo Figma"
                  aria-label="Copy CSS sửa"
                  class="mt-0.5 inline-flex h-6 shrink-0 items-center gap-1 rounded-[4px] border border-line bg-bg px-2 text-[10.5px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                >
                  <Copy size={10.5} aria-hidden="true" />
                  CSS
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      <!-- Collapsed OK Section -->
      {#if okChecks.length > 0}
        <div class="border-t border-line bg-surface/25">
          <button
            type="button"
            onclick={() => (showOkChecks = !showOkChecks)}
            class="flex w-full items-center justify-between gap-2 px-4 py-2 text-left text-[11.5px] font-medium text-success transition-colors hover:bg-surface/60"
          >
            <span class="flex items-center gap-1.5">
              <CheckCircle2 size={13} aria-hidden="true" />
              {okChecks.length} mục đã chuẩn Figma
            </span>
            {#if showOkChecks}
              <ChevronDown size={13} aria-hidden="true" />
            {:else}
              <ChevronRight size={13} aria-hidden="true" />
            {/if}
          </button>

          {#if showOkChecks}
            <div class="grid grid-cols-1 gap-1 border-t border-line px-4 py-2.5 sm:grid-cols-2">
              {#each okChecks as okItem (okItem.id)}
                <button
                  type="button"
                  onclick={() => focusCheck(okItem.id)}
                  class={cx(
                    'flex items-center justify-between gap-2 rounded-[4px] border px-2 py-1 text-left text-[11px] transition-colors',
                    selectedCheckId === okItem.id
                      ? 'border-success/60 bg-success-soft/25'
                      : 'border-transparent hover:border-line hover:bg-surface/60',
                  )}
                >
                  <span class="truncate text-fg">{okItem.label}</span>
                  <span class="shrink-0 font-mono text-[10px] text-success">{okItem.detail}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  </div>

  <!-- STICKY ACTION FOOTER -->
  <footer class="flex shrink-0 items-center gap-2 border-t border-line bg-surface/40 px-3.5 py-2.5">
    <div class="min-w-0 flex-1">
      <Input
        inputSize="sm"
        bind:value={extraNote}
        placeholder={isClusterView
          ? 'Ghi chú thêm cho AI khi sửa cả cụm (tuỳ chọn)…'
          : `Ghi chú thêm cho "${activeScreen?.name ?? 'màn này'}" (tuỳ chọn)…`}
        aria-label="Ghi chú thêm cho AI"
      />
    </div>
    <Button
      size="sm"
      variant="outline"
      icon={MessageSquare}
      onclick={askInChat}
      title={`Đưa danh sách lỗi Live CSS sang ${ui.agentLabel} Chat để phân tích hoặc trao đổi trước khi sửa`}
    >
      Hỏi Chat
    </Button>
    <Button
      size="sm"
      variant="primary"
      icon={Wrench}
      loading={sendingAiFix}
      disabled={!canSendFix}
      onclick={sendToAiFix}
      title={`Gửi đúng danh sách lỗi CSS đã tick cho ${ui.agentLabel} tự sửa trong code`}
    >
      {fixButtonLabel()}
    </Button>
  </footer>
</div>
