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
  import Button from '../components/ui/Button.svelte';
  import Input from '../components/ui/Input.svelte';

  let { task }: { task: Task } = $props();

  type ImageMode = 'split' | 'side' | 'diff';
  type DimFilter = 'all' | 'typography' | 'spacing' | 'surface' | 'shadow' | 'text' | 'missing';

  const REMOTE_DEBUG_URL = 'chrome://inspect/#remote-debugging';
  const CLUSTER_KEY = '__cluster__';

  let activeTabKey = $state('');
  let autoMatchedScreenId = $state('');
  let dimFilter = $state<DimFilter>('all');

  let showImageCompare = $state(false);
  let imageMode = $state<ImageMode>('split');
  let splitPct = $state(50);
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

  // Primary screens rendered as top-level result tabs
  const primaryScreens = $derived<Screen[]>(tree.screens.map((b) => b.screen));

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
    return 'https://localhost:4200';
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

  function shortScreenTitle(scr: Screen, idx: number): string {
    const raw = (scr.screenName || scr.name || `Màn ${idx + 1}`).trim();
    const cleaned = raw.replace(/^Màn hình:\s*/i, '').trim();
    return cleaned.length > 26 ? `${cleaned.slice(0, 25)}…` : cleaned;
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

  // Initialize tab selection & probe Chrome when mounted / task changes
  $effect(() => {
    void task.id;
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

  // Only compute Canvas Pixel Heatmap when the user explicitly toggles `👁 Ảnh` -> `Heatmap`
  $effect(() => {
    if (!showImageCompare || imageMode !== 'diff' || !refUrl || !liveImgUrl) return;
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

  async function scanCluster(): Promise<void> {
    if (scanningCluster) return;
    if (!chromeStatus?.running) {
      showChromeGuide = true;
      return;
    }
    scanningCluster = true;
    captureError = '';
    toasts.show(
      `Đang soi ngầm ${primaryRouteScreens.length} màn chính trên tab nền (không làm gián đoạn Chrome)…`,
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
          'Không soi được màn nào — kiểm tra app localhost (http/https) đã đăng nhập chưa.';
        captureError = reason;
        toasts.error(reason, { category: 'figma', title: 'Soi ngầm cả cụm' });
        return;
      }
      if (failed.length > 0) {
        captureError = `${failed.length} màn lỗi: ${failed[0].error || 'Không chụp được'}`;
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
      toasts.error(captureError, { category: 'figma', title: 'Soi ngầm cả cụm' });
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
      activeTabKey = activeScreen.id;
      autoMatchedScreenId = '';
      if (res.auditReport) {
        const updated = res.task?.screens?.find((s) => s.id === activeScreen.id);
        applyAuditReport(activeScreen.id, res.auditReport, updated?.livePreviewAt || String(Date.now()));
      }
      showMoreMenu = false;
      if (res.auditReport && !res.auditReport.available && res.auditReport.error) {
        captureError = res.auditReport.error;
        toasts.error(res.auditReport.error, { category: 'figma' });
        return;
      }
      toasts.success(`Đã soi ngầm "${activeScreen.name}"!`, { category: 'figma' });
    } catch (err) {
      captureError = errMessage(err);
      toasts.error(captureError, { category: 'figma' });
    } finally {
      capturingUrl = false;
    }
  }

  function selectTab(key: string): void {
    activeTabKey = key;
    dimFilter = 'all';
    if (key === CLUSTER_KEY) {
      showImageCompare = false;
      if (!auditByKey[CLUSTER_KEY]) {
        void loadClusterAudit(false);
      }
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
    return `- [${categoryTag(item.category)}] ${item.label}${sel}: ${item.detail}`;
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

<div class="clay-card flex h-full min-h-0 flex-col overflow-hidden rounded-[22px]">
  <input
    bind:this={fileInputEl}
    type="file"
    accept="image/png,image/jpeg,image/webp"
    class="hidden"
    onchange={handleFilePicked}
  />

  <!-- ROW 1: CLEAN TOP COMMAND BAR -->
  <header class="flex shrink-0 flex-wrap items-center justify-between gap-2.5 border-b border-line px-5 py-3">
    <div class="flex min-w-0 items-center gap-2.5">
      <span class="glass-orb-active flex size-8 shrink-0 items-center justify-center rounded-full">
        <Columns2 size={15} aria-hidden="true" />
      </span>
      <h2 class="truncate text-[14.5px] font-semibold tracking-tight text-fg-strong">Kết quả Soi Live CSS</h2>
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
        title="Tự nhận diện màn hình / modal đang mở trên Chrome và soi toàn bộ CSS với Figma"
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
          title="Chạy soi ngầm trên tab nền (không đổi tab bạn đang mở) qua tất cả các màn chính"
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
        title="Tùy chọn phụ (Copy Prompt, Soi URL, CSS Selector, đổi Chrome)"
        class={cx(
          'flex size-7 items-center justify-center rounded-full border transition-colors',
          showMoreMenu
            ? 'border-accent/55 bg-accent-soft text-lavender'
            : 'border-line bg-surface-2/80 text-muted hover:text-fg-strong',
        )}
      >
        <Ellipsis size={14} aria-hidden="true" />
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

  <!-- COMPACT OVERFLOW MENU `⋯` -->
  {#if showMoreMenu}
    <div class="flex shrink-0 flex-col gap-2 border-b border-line bg-chrome/80 px-5 py-2.5 text-[11.5px]">
      <div class="flex flex-wrap items-center gap-2">
        <div class="min-w-[200px] flex-1">
          <Input
            mono
            inputSize="sm"
            bind:value={liveUrl}
            placeholder="https://localhost:4200/..."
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
            <select bind:value={selectedTabId} aria-label="Chọn tab Chrome" class="ctl h-6.5 max-w-sm flex-1 px-2 text-[11px]">
              {#each chromeStatus?.tabs ?? [] as t (t.id)}
                <option value={t.id}>{t.title || 'Tab'} — {t.url}</option>
              {/each}
            </select>
          {:else}
            <span class="text-subtle">Tự động dùng tab nền ẩn khi soi URL/cả cụm</span>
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

  <!-- ROW 2: PER-SCREEN RESULT TABS STRIP (Màn 1 | Màn 2 | Màn 3 | Màn 4 | Cả cụm | Modal/State) -->
  {#if allScreens.length > 0}
    <div class="flex shrink-0 items-center gap-1.5 overflow-x-auto border-b border-line bg-surface/55 px-4 py-2">
      {#if auditedScreenCount >= 2 || auditByKey[CLUSTER_KEY]?.available}
        {@const clScore = auditByKey[CLUSTER_KEY]?.specScorePct}
        <button
          type="button"
          onclick={() => selectTab(CLUSTER_KEY)}
          class={cx(
            'inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[11.5px] font-semibold whitespace-nowrap transition-colors',
            isClusterView
              ? 'glass-seg-active text-fg-strong'
              : 'border-line bg-surface-2/65 text-muted hover:border-line-strong hover:text-fg-strong',
          )}
        >
          <Zap size={12} aria-hidden="true" class="text-orchid" />
          <span>Cả cụm ({auditByKey[CLUSTER_KEY]?.screenCount ?? auditedScreenCount})</span>
          {#if typeof clScore === 'number'}
            <span class={cx('rounded-full border px-1.5 py-0.25 font-mono text-[10px] font-bold', scorePillCls(clScore))}>
              {clScore.toFixed(0)}%
            </span>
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
            'inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[11.5px] whitespace-nowrap transition-colors',
            isActive
              ? 'glass-seg-active font-semibold text-fg-strong'
              : 'border-line bg-surface-2/55 font-medium text-muted hover:border-line-strong hover:text-fg-strong',
          )}
        >
          <span>Màn {idx + 1}: {shortScreenTitle(scr, idx)}</span>
          {#if sc !== null}
            <span class={cx('rounded-full border px-1.5 py-0.25 font-mono text-[10px] font-bold tabular-nums', scorePillCls(sc))}>
              {sc.toFixed(1)}%
            </span>
          {:else}
            <span class="rounded-full border border-line bg-surface-2 px-1.5 py-0.25 font-mono text-[9.5px] text-subtle">
              Chưa soi
            </span>
          {/if}
        </button>
      {/each}

      {#if isSecondaryActive && activeScreen}
        {@const sc = screenTabScore(activeScreen)}
        <span class="glass-seg-active inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[11.5px] font-semibold whitespace-nowrap text-fg-strong">
          <span>{activeScreen.stateLabel || activeScreen.componentName || activeScreen.name}</span>
          {#if sc !== null}
            <span class={cx('rounded-full border px-1.5 py-0.25 font-mono text-[10px] font-bold', scorePillCls(sc))}>
              {sc.toFixed(1)}%
            </span>
          {/if}
        </span>
      {/if}

      {#if secondaryFrames.length > 0}
        <select
          value={isSecondaryActive && activeScreen ? activeScreen.id : ''}
          onchange={(e) => {
            const v = e.currentTarget.value;
            if (v) selectTab(v);
          }}
          aria-label="Chọn Modal hoặc Trạng thái con"
          class="ctl ml-auto h-7.5 max-w-[210px] shrink-0 rounded-full px-2.5 text-[11px] text-muted"
        >
          <option value="">Modal / Trạng thái ({secondaryFrames.length}) ▾</option>
          {#each secondaryFrames as sf (sf.id)}
            <option value={sf.id}>
              {sf.label}{typeof sf.score === 'number' ? ` (${sf.score.toFixed(0)}%)` : ''}
            </option>
          {/each}
        </select>
      {/if}
    </div>
  {/if}

  <!-- ROW 3: FULL-HEIGHT SELF-CHECK CSS RESULTS BOARD -->
  <div class="flex min-h-0 flex-1 flex-col overflow-y-auto bg-bg/45 px-5 py-4">
    <!-- Selected Screen Summary Strip -->
    {#if activeScreen && !isClusterView}
      <div class="mb-3 flex flex-wrap items-center justify-between gap-2 rounded-[12px] border border-line/80 bg-surface/65 px-3.5 py-2">
        <div class="flex min-w-0 flex-wrap items-center gap-2">
          <span class="truncate text-[13px] font-semibold text-fg-strong">{activeScreen.name}</span>
          {#if autoMatchedScreenId === activeScreen.id}
            <span class="rounded-full border border-accent/40 bg-accent-soft px-2 py-0.25 text-[10px] font-medium text-lavender">
              Tự khớp
            </span>
          {/if}
          {#if isHttpUrl(activeScreen.livePreviewUrl)}
            <code class="truncate rounded bg-surface-2 px-1.5 py-0.5 font-mono text-[10.5px] text-subtle">
              {activeScreen.livePreviewUrl}
            </code>
          {:else if activeScreen.routeHint}
            <code class="truncate rounded bg-surface-2 px-1.5 py-0.5 font-mono text-[10.5px] text-subtle">
              {activeScreen.routeHint}
            </code>
          {/if}
        </div>

        <div class="flex items-center gap-1.5">
          {#if activeSpecScore !== null}
            <span class={cx('rounded-full border px-2.5 py-0.5 font-mono text-[11px] font-bold tabular-nums', scorePillCls(activeSpecScore))}>
              Spec CSS {activeSpecScore.toFixed(1)}%
            </span>
          {/if}
          {#if currentAudit?.available}
            <span class="rounded-full border border-success/40 bg-success-soft/70 px-2 py-0.5 font-mono text-[11px] font-semibold text-success">
              ✓ {currentAudit.okCount}
            </span>
            <span
              class={cx(
                'rounded-full border px-2 py-0.5 font-mono text-[11px] font-semibold',
                (currentAudit.cssIssueCount ?? currentAudit.issueCount) > 0
                  ? 'border-danger/45 bg-danger-soft text-danger'
                  : 'border-success/40 bg-success-soft/70 text-success',
              )}
            >
              ✕ {currentAudit.cssIssueCount ?? currentAudit.issueCount}
            </span>
          {/if}
          <Button
            size="xs"
            variant="ghost"
            icon={RefreshCw}
            loading={capturingUrl || scanningActive}
            onclick={rescanCurrentScreen}
            title="Soi lại riêng màn hình này"
          >
            Soi lại
          </Button>
        </div>
      </div>
    {:else if isClusterView && currentAudit?.available}
      <div class="mb-3 flex flex-wrap items-center justify-between gap-2 rounded-[12px] border border-accent/35 bg-accent-soft/15 px-3.5 py-2">
        <div class="flex flex-wrap items-center gap-2">
          <span class="text-[13px] font-semibold text-fg-strong">
            Tổng hợp cả cụm ({currentAudit.screenCount} màn chính)
          </span>
          {#if (currentAudit.dedupSavedCount ?? 0) > 0}
            <span class="rounded-full border border-success/40 bg-success-soft/65 px-2 py-0.25 text-[10.5px] font-medium text-success">
              Đã gộp {currentAudit.dedupSavedCount} lỗi CSS trùng nhau
            </span>
          {/if}
        </div>
        <div class="flex items-center gap-1.5 font-mono text-[11px] font-semibold">
          {#if activeSpecScore !== null}
            <span class={cx('rounded-full border px-2.5 py-0.5 font-bold', scorePillCls(activeSpecScore))}>
              Spec CSS {activeSpecScore.toFixed(1)}%
            </span>
          {/if}
          <span class="rounded-full border border-success/40 bg-success-soft/70 px-2 py-0.5 text-success">
            ✓ {currentAudit.okCount}
          </span>
          <span class="rounded-full border border-danger/45 bg-danger-soft px-2 py-0.5 text-danger">
            ✕ {currentAudit.cssIssueCount ?? currentAudit.issueCount}
          </span>
        </div>
      </div>
    {/if}

    <!-- Optional Visual Image Compare Drawer -->
    {#if showImageCompare && canShowImage}
      <div class="mb-4 flex flex-col gap-2.5 rounded-[14px] border border-line bg-surface/75 p-3">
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
              <img src={refUrl} alt="Figma gốc" class="mx-auto max-h-[34vh] rounded-lg border border-accent/35 object-contain" />
              <img src={liveImgUrl} alt="Live App" class="mx-auto max-h-[34vh] rounded-lg border border-success/35 object-contain" />
            </div>
          {:else if imageMode === 'split'}
            <div class="relative inline-block max-h-[36vh] max-w-full overflow-hidden rounded-lg border border-line-strong bg-black/40">
              <img src={refUrl} alt="Figma gốc" class="block max-h-[36vh] max-w-full select-none object-contain" draggable="false" />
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
            <img src={diffResult.heatmapDataUrl} alt="Heatmap" class="max-h-[36vh] rounded-lg border border-danger/45 object-contain" />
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
        Đang tải bảng đối chiếu CSS (Font, Size, Padding/Gap, Màu, Border, Radius & Box-Shadow)…
      </div>
    {:else if !currentAudit?.available}
      <div class="mx-auto my-auto flex max-w-lg flex-col items-center gap-4 rounded-[16px] border border-dashed border-line-strong bg-surface/55 p-7 text-center">
        <span class="flex size-12 items-center justify-center rounded-full border border-accent/35 bg-accent-soft text-orchid">
          <Camera size={22} aria-hidden="true" />
        </span>
        <div class="space-y-1.5">
          <p class="text-[14.5px] font-semibold text-fg-strong">Màn hình này chưa có kết quả Soi Live</p>
          <p class="text-[12px] leading-relaxed text-muted">
            {#if currentAudit?.error}
              {currentAudit.error}
            {:else}
              Bấm <b class="text-fg-strong">Soi ngầm cả cụm</b> để Kounter tự quét tất cả màn chính trên tab nền, hoặc mở đúng màn/modal trên Chrome rồi bấm <b class="text-fg-strong">Soi màn đang mở</b>.
            {/if}
          </p>
        </div>
        <div class="flex flex-wrap justify-center gap-2">
          {#if chromeStatus?.running}
            {#if primaryRouteScreens.length > 0}
              <Button size="sm" variant="primary" icon={Zap} loading={scanningCluster} onclick={scanCluster}>
                Soi ngầm cả cụm ({primaryRouteScreens.length} màn)
              </Button>
            {/if}
            <Button size="sm" variant="secondary" icon={Camera} loading={scanningActive} onclick={() => scanOpenTab(true)}>
              Soi màn đang mở
            </Button>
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
                    <span class="text-[12.5px] font-semibold text-fg-strong">{item.label}</span>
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
                    {:else if isClusterView && item.screenNames && item.screenNames.length === 1}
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

  <!-- ROW 4: STICKY ACTION FOOTER -->
  <footer class="flex shrink-0 items-center gap-2.5 border-t border-line bg-chrome/75 px-5 py-3">
    <span class="flex size-7 shrink-0 items-center justify-center rounded-full border border-accent/35 bg-accent-soft text-orchid">
      <MessageSquare size={12.5} aria-hidden="true" />
    </span>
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
</div>
