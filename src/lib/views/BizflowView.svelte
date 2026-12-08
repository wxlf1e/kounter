<script lang="ts">
  import {
    AlertTriangle,
    BookOpenCheck,
    Bot,
    ChevronDown,
    ChevronRight,
    Copy,
    Cpu,
    Ellipsis,
    FileOutput,
    FileText,
    FolderGit2,
    GitBranch,
    Layers,
    Network,
    Plus,
    Search,
    Settings,
    Sparkles,
    Workflow,
    X,
  } from '@lucide/svelte';
  import type { LucideIcon } from '@lucide/svelte';
  import { onDestroy, untrack } from 'svelte';
  import { api } from '../api';
  import {
    filterHandbook,
    flattenHandbookApis,
    handbookToMarkdown,
    type BizflowHandbookResponse,
    type BusinessHandbook,
    type HandbookAction,
    type HandbookApiLookupRow,
    type HandbookScreen,
  } from '../bizflowHandbook';
  import HandbookActionDetail from '../components/bizflow/HandbookActionDetail.svelte';
  import HandbookApiLookup from '../components/bizflow/HandbookApiLookup.svelte';
  import HandbookGapsView from '../components/bizflow/HandbookGapsView.svelte';
  import HandbookVisualizeView from '../components/bizflow/HandbookVisualizeView.svelte';
  import Badge from '../components/ui/Badge.svelte';
  import Button from '../components/ui/Button.svelte';
  import EmptyState from '../components/ui/EmptyState.svelte';
  import ErrorBanner from '../components/ui/ErrorBanner.svelte';
  import Menu, { type MenuItem } from '../components/ui/Menu.svelte';
  import Select, { type SelectOption } from '../components/ui/Select.svelte';
  import Skeleton from '../components/ui/Skeleton.svelte';
  import { copyText, pickFiles } from '../native';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { DocFile, Task } from '../types';
  import { errMessage, formatDateTime, normalize } from '../utils';

  type SubTabId = 'flows' | 'visualize' | 'gaps' | 'apis';

  let { task }: { task: Task } = $props();

  let resp = $state<BizflowHandbookResponse | null>(null);
  let loading = $state(true);
  let loadError = $state('');
  let busy = $state<'' | 'summarize' | 'map-code' | 'attach' | 'export-tlgp'>('');
  let activeSubTab = $state<SubTabId>('flows');
  let searchQuery = $state('');
  let selectedScope = $state('');
  let selectedScreenId = $state<string | null>(null);
  let selectedActionId = $state<string | null>(null);
  let collapsedScreens = $state<Record<string, boolean>>({});
  let savingGapId = $state<string | null>(null);
  let copiedMarkdown = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let destroyed = false;

  onDestroy(() => {
    destroyed = true;
    if (copyTimer) clearTimeout(copyTimer);
  });

  const running = $derived(task.status === 'running');
  const hasRepo = $derived(Boolean(task.repoPath?.trim()));
  const handbook = $derived<BusinessHandbook | null>(resp?.handbook ?? null);
  const tlnvFiles = $derived<DocFile[]>(task.tlnvFiles ?? resp?.tlnvFiles ?? []);
  const apiFiles = $derived<DocFile[]>(task.apiFiles ?? resp?.apiFiles ?? []);
  const figmaScreens = $derived(resp?.figmaScreens ?? []);
  const featureDirs = $derived<string[]>(resp?.featureDirs ?? []);
  const hasCodeMap = $derived(Boolean(handbook?.mappedAt?.trim()));
  const hasAnySources = $derived(tlnvFiles.length > 0 || apiFiles.length > 0);
  let includeFigma = $state(true);

  interface NextStep {
    stepLabel: string;
    label: string;
    hint: string;
    icon: LucideIcon;
    loading: boolean;
    disabled: boolean;
    run: () => void;
  }

  // Exactly one recommended action at a time, so users always know what to click next.
  const nextStep = $derived.by<NextStep>(() => {
    const aiBusy = running || busy !== '';
    if (!handbook && !hasAnySources) {
      return {
        stepLabel: 'Bước 1/3',
        label: 'Thêm tài liệu nghiệp vụ',
        hint: 'Gắn file tài liệu nghiệp vụ (TLNV: .docx, .md, .pdf) và/hoặc tài liệu API để bắt đầu',
        icon: Plus,
        loading: busy === 'attach',
        disabled: aiBusy,
        run: () => void attachTlnv(),
      };
    }
    if (!hasRepo) {
      return {
        stepLabel: 'Cần thư mục dự án',
        label: 'Chọn thư mục dự án',
        hint: 'AI cần biết thư mục dự án để đọc tài liệu và đối chiếu code',
        icon: FolderGit2,
        loading: false,
        disabled: false,
        run: () => ui.openSettings('workspace'),
      };
    }
    if (!handbook) {
      return {
        stepLabel: 'Bước 1/3',
        label: 'Tổng hợp tài liệu',
        hint: 'AI đọc tài liệu nghiệp vụ + API (+ Figma) và lập sổ tay: màn hình, thao tác, API, chỗ còn mơ hồ',
        icon: BookOpenCheck,
        loading: busy === 'summarize' || running,
        disabled: aiBusy,
        run: () => void runSummarize(),
      };
    }
    if (!hasCodeMap || resp?.isStale) {
      return {
        stepLabel: 'Bước 2/3',
        label: hasCodeMap ? 'Ghép lại với code mới' : 'Đối chiếu với code',
        hint: 'AI đối chiếu sổ tay với code thật: gắn file, API, trường dữ liệu và chỉ ra chỗ code làm khác tài liệu',
        icon: Cpu,
        loading: busy === 'map-code' || running,
        disabled: aiBusy,
        run: () => void runMapCode(),
      };
    }
    return {
      stepLabel: 'Bước 3/3',
      label: 'Đẩy sang TLGP',
      hint: 'Xuất mô tả màn hình và bảng tương tác sang Tài liệu giải pháp (TLGP) & copy vào clipboard',
      icon: FileOutput,
      loading: busy === 'export-tlgp',
      disabled: busy !== '',
      run: () => void exportHandbookToTlgp(),
    };
  });

  const overflowItems = $derived<MenuItem[]>([
    {
      label: handbook ? 'Tổng hợp lại tài liệu từ đầu' : 'Tổng hợp tài liệu',
      icon: BookOpenCheck,
      disabled: running || busy !== '' || !hasRepo || !hasAnySources,
      hint: hasAnySources ? undefined : 'Cần gắn tài liệu trước',
      onselect: () => void runSummarize(),
    },
    {
      label: hasCodeMap ? 'Ghép lại với code mới' : 'Đối chiếu với code',
      icon: Cpu,
      disabled: running || busy !== '' || !hasRepo || (!handbook && !hasAnySources),
      onselect: () => void runMapCode(),
    },
    {
      label: 'Đẩy sang TLGP',
      icon: FileOutput,
      disabled: !handbook || busy !== '',
      onselect: () => void exportHandbookToTlgp(),
    },
    {
      label: 'Copy sổ tay (Markdown)',
      icon: Copy,
      disabled: !handbook,
      onselect: () => void copyHandbookMarkdown(),
    },
  ]);

  const filtered = $derived(
    handbook
      ? filterHandbook(handbook, searchQuery)
      : {
          screens: [] as HandbookScreen[],
          gaps: [],
          matchedActionIds: new Set<string>(),
          matchedScreenIds: new Set<string>(),
          totalMatches: 0,
        },
  );

  const openGapCount = $derived((handbook?.gaps ?? []).filter((g) => !g.resolved).length);
  const totalGapCount = $derived((handbook?.gaps ?? []).length);
  const staleScreenIds = $derived(new Set<string>(resp?.drift?.staleScreenIds ?? []));
  const staleActionIds = $derived(new Set<string>(resp?.drift?.staleActionIds ?? []));
  const allApiRows = $derived(handbook ? flattenHandbookApis(handbook) : []);
  const filteredApiRows = $derived(filterApiLookupRows(allApiRows, searchQuery));

  const scopeOptions = $derived.by<SelectOption[]>(() => {
    const list = [...featureDirs];
    const current = selectedScope.trim();
    if (current && !list.includes(current)) {
      list.unshift(current);
    }
    return list.map((dir) => ({ value: dir, label: dir }));
  });

  const selectedScreen = $derived.by<HandbookScreen | null>(() => {
    if (filtered.screens.length === 0) return null;
    return filtered.screens.find((s) => s.id === selectedScreenId) ?? filtered.screens[0] ?? null;
  });

  const selectedAction = $derived.by<HandbookAction | null>(() => {
    if (!selectedScreen) return null;
    const actions = selectedScreen.actions ?? [];
    if (actions.length === 0) return null;
    return actions.find((a) => a.id === selectedActionId) ?? actions[0] ?? null;
  });

  function filterApiLookupRows(rows: HandbookApiLookupRow[], query: string): HandbookApiLookupRow[] {
    const tokens = normalize(query).trim().split(/\s+/).filter(Boolean);
    if (tokens.length === 0) return rows;
    return rows.filter((row) => {
      const parts: string[] = [
        row.method,
        row.endpoint,
        row.purpose,
        row.screenName,
        row.actionName,
        row.codeRef,
      ];
      for (const f of row.fields ?? []) {
        parts.push(f.uiLabel, f.apiField, f.uiTarget ?? '', f.note);
      }
      for (const rb of row.responseBehaviors ?? []) {
        parts.push(rb.condition, rb.uiHandling, rb.actualInCode ?? '');
      }
      for (const ec of row.errorCases ?? []) {
        parts.push(ec.scenario, ec.expectedByTlnv, ec.actualInCode ?? '');
      }
      const haystack = normalize(parts.filter(Boolean).join(' '));
      return tokens.every((tok) => haystack.includes(tok));
    });
  }

  function pickDefaultScope(data: BizflowHandbookResponse): string {
    const fromHandbook = data.handbook?.featureScope?.trim() ?? '';
    if (fromHandbook) return fromHandbook;
    const fromDefault = data.defaultScope?.trim() ?? '';
    if (fromDefault) return fromDefault;
    return data.featureDirs?.[0]?.trim() ?? '';
  }

  async function load(silent = false): Promise<void> {
    const reqTaskId = task.id;
    if (!silent) loading = true;
    loadError = '';
    try {
      const data = await api<BizflowHandbookResponse>(`/api/tasks/${reqTaskId}/bizflow`);
      if (task.id !== reqTaskId) return;
      resp = data;
      const fallbackScope = pickDefaultScope(data);
      if (!selectedScope.trim() && fallbackScope) {
        selectedScope = fallbackScope;
      } else if (selectedScope.trim() && data.handbook?.featureScope?.trim() && !silent) {
        selectedScope = data.handbook.featureScope.trim();
      }
    } catch (err) {
      if (task.id !== reqTaskId) return;
      loadError = errMessage(err);
    } finally {
      if (task.id === reqTaskId) {
        loading = false;
      }
    }
  }

  let lastTaskId = '';
  let lastUpdatedAt = '';
  $effect(() => {
    const tid = task.id;
    const updated = task.bizflowUpdatedAt ?? '';
    const isNewTask = tid !== lastTaskId;
    if (isNewTask) {
      lastTaskId = tid;
      lastUpdatedAt = updated;
      untrack(() => {
        resp = null;
        searchQuery = '';
        selectedScreenId = null;
        selectedActionId = null;
        selectedScope = '';
        collapsedScreens = {};
        void load(false);
      });
      return;
    }
    if (updated !== lastUpdatedAt) {
      lastUpdatedAt = updated;
      untrack(() => void load(true));
    }
  });

  let prevStatusTaskId = '';
  let prevTaskStatus = '';
  $effect(() => {
    const tid = task.id;
    const nextStatus = task.status;
    if (tid !== prevStatusTaskId) {
      prevStatusTaskId = tid;
      prevTaskStatus = nextStatus;
      return;
    }
    const wasRunning = prevTaskStatus === 'running';
    prevTaskStatus = nextStatus;
    if (wasRunning && nextStatus !== 'running') {
      untrack(() => void load(true));
    }
  });

  let lastBranchTick = gitStore.branchSwitchTick;
  $effect(() => {
    const bTick = gitStore.branchSwitchTick;
    if (bTick === lastBranchTick) return;
    lastBranchTick = bTick;
    untrack(() => void load(true));
  });

  // Auto-select first visible screen + action when handbook loads or filter narrows
  $effect(() => {
    const screens = filtered.screens;
    if (screens.length === 0) {
      if (selectedScreenId !== null || selectedActionId !== null) {
        selectedScreenId = null;
        selectedActionId = null;
      }
      return;
    }

    const matchedScreen = screens.find((s) => s.id === selectedScreenId);
    if (!matchedScreen) {
      const firstScreen = screens[0];
      selectedScreenId = firstScreen.id;
      selectedActionId = firstScreen.actions?.[0]?.id ?? null;
      return;
    }

    const actions = matchedScreen.actions ?? [];
    if (actions.length === 0) {
      if (selectedActionId !== null) selectedActionId = null;
      return;
    }

    const hasAction = actions.some((a) => a.id === selectedActionId);
    if (!hasAction) {
      selectedActionId = actions[0].id;
    }
  });

  function subTabButtonClass(tab: SubTabId): string {
    if (activeSubTab === tab) {
      return 'bg-fg-strong text-bg';
    }
    return 'text-muted hover:text-fg-strong';
  }

  function toggleScreenCollapse(screenId: string): void {
    collapsedScreens = {
      ...collapsedScreens,
      [screenId]: !collapsedScreens[screenId],
    };
  }

  function isScreenExpanded(screenId: string): boolean {
    if (searchQuery.trim().length > 0) return true;
    return !collapsedScreens[screenId];
  }

  function selectAction(screenId: string, actionId: string | null): void {
    selectedScreenId = screenId;
    selectedActionId = actionId;
  }

  function jumpToAction(screenId: string, actionId?: string): void {
    const inFiltered = filtered.screens.some(
      (s) => s.id === screenId && (!actionId || (s.actions ?? []).some((a) => a.id === actionId)),
    );
    if (!inFiltered) {
      searchQuery = '';
    }
    activeSubTab = 'flows';
    collapsedScreens = { ...collapsedScreens, [screenId]: false };
    const targetScreen = (handbook?.screens ?? []).find((s) => s.id === screenId);
    const resolvedActionId = actionId || targetScreen?.actions?.[0]?.id || null;
    selectedScreenId = screenId;
    selectedActionId = resolvedActionId;
  }

  async function attachTlnv(): Promise<void> {
    if (busy) return;
    const paths = await pickFiles({
      filters: [{ name: 'TLNV (.md, .docx, .txt, .pdf)', extensions: ['md', 'markdown', 'txt', 'docx', 'pdf'] }],
    });
    if (paths.length === 0) return;

    busy = 'attach';
    try {
      const ok = await tasks.addLocalDocPaths('tlnv', paths);
      if (!ok) return;
      await load(true);
    } finally {
      if (busy === 'attach') busy = '';
    }
  }

  async function attachApi(): Promise<void> {
    if (busy) return;
    const paths = await pickFiles({
      filters: [{ name: 'API Spec (.md, .pdf, .json, .yaml, .txt, .docx)', extensions: ['md', 'markdown', 'pdf', 'txt', 'docx', 'json', 'yaml', 'yml'] }],
    });
    if (paths.length === 0) return;

    busy = 'attach';
    try {
      const ok = await tasks.addLocalDocPaths('api', paths);
      if (!ok) return;
      await load(true);
    } finally {
      if (busy === 'attach') busy = '';
    }
  }

  async function removeDoc(category: 'tlnv' | 'api', absPath: string): Promise<void> {
    if (busy || running) return;
    await tasks.removeDoc(category, absPath);
    await load(true);
  }

  async function runSummarize(): Promise<void> {
    if (!hasRepo) {
      toasts.error('Feature chưa chọn Repo. Hãy chọn Repo trong Cài đặt trước khi tổng hợp nghiệp vụ.');
      return;
    }
    if (!hasAnySources) {
      toasts.error('Chưa có file TLNV hoặc tài liệu API. Hãy bấm "+ Thêm TLNV" hoặc "+ Thêm API" trước.');
      return;
    }
    busy = 'summarize';
    try {
      const useFigma = includeFigma && figmaScreens.length > 0;
      const ok = await tasks.runBizflowSummarize(useFigma);
      if (ok) {
        toasts.show(
          `${ui.agentLabel} đang tổng hợp TLNV, tài liệu API & Figma để lập Sổ tay nghiệp vụ.`,
          'neutral',
          3200,
        );
      }
    } finally {
      busy = '';
    }
  }

  async function runMapCode(): Promise<void> {
    if (!hasRepo) {
      toasts.error('Feature chưa chọn Repo. Hãy chọn Repo trong Cài đặt trước khi ghép Code & API.');
      return;
    }
    busy = 'map-code';
    try {
      const ok = await tasks.runBizflowMapCode(selectedScope.trim());
      if (ok) {
        toasts.show(
          `${ui.agentLabel} đang quét Code FE để ghép API, trường dữ liệu và đối chiếu TLNV.`,
          'neutral',
          3200,
        );
      }
    } finally {
      busy = '';
    }
  }

  async function copyHandbookMarkdown(): Promise<void> {
    if (!handbook) return;
    try {
      const md = handbookToMarkdown(handbook);
      await copyText(md);
      copiedMarkdown = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedMarkdown = false;
      }, 1800);
      toasts.success('Đã copy Sổ tay Nghiệp vụ (Markdown) vào clipboard.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy Markdown' });
    }
  }

  async function exportHandbookToTlgp(): Promise<void> {
    if (!handbook || busy) return;
    const reqTaskId = task.id;
    busy = 'export-tlgp';
    try {
      const res = await api<{
        ok: boolean;
        draftMdPath: string;
        screenCount: number;
        actionCount: number;
        apiCount: number;
        markdown: string;
      }>(`/api/tasks/${encodeURIComponent(reqTaskId)}/bizflow/export-tlgp`, {
        method: 'POST',
        body: {},
      });
      if (destroyed || reqTaskId !== task.id) return;
      if (res.markdown) {
        try {
          await copyText(res.markdown);
        } catch {
          // clipboard failure should not block export
        }
      }
      toasts.success(
        `Đã xuất bản nháp TLGP (${res.screenCount} màn, ${res.actionCount} thao tác, ${res.apiCount} API) & copy clipboard. Chuyển sang tab TLGP…`,
      );
      ui.setTab('tlgp');
    } catch (err) {
      if (destroyed || reqTaskId !== task.id) return;
      toasts.error(errMessage(err), { title: 'Đẩy sang TLGP' });
    } finally {
      if (!destroyed && reqTaskId === task.id) {
        busy = '';
      }
    }
  }

  async function handleSaveGap(gapId: string, resolved: boolean, resolutionNote: string): Promise<void> {
    savingGapId = gapId;
    try {
      const res = await api<{ ok: boolean; handbook: BusinessHandbook }>(
        `/api/tasks/${task.id}/bizflow/gaps/${encodeURIComponent(gapId)}`,
        {
          method: 'PUT',
          body: { resolved, resolutionNote },
        },
      );
      if (resp) {
        resp = { ...resp, handbook: res.handbook };
      }
      toasts.success(resolved ? 'Đã đánh dấu chốt lỗ hổng.' : 'Đã lưu ghi chú lỗ hổng.');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Lưu lỗ hổng tài liệu' });
      throw err;
    } finally {
      savingGapId = null;
    }
  }

  function handleActionAskAi(prompt: string, label: string): void {
    ui.sendToAgentChat({
      contextLabel: label,
      sourceTab: 'bizflow',
      mode: 'plan',
      directChat: true,
      prompt,
    });
  }

  function handleSearchAskAi(): void {
    const q = searchQuery.trim();
    const lines: string[] = [];
    const scope = selectedScope.trim() || handbook?.featureScope?.trim() || '';

    if (q) {
      lines.push(`Câu hỏi về nghiệp vụ feature "${handbook?.featureName || task.title}":`);
      lines.push(`"${q}"`);
    } else if (selectedScreen && selectedAction) {
      lines.push(
        `Giải thích chi tiết nghiệp vụ thao tác "${selectedAction.name}" thuộc màn hình "${selectedScreen.name}" trong feature "${handbook?.featureName || task.title}".`,
      );
    } else {
      lines.push(
        `Tóm tắt tổng quan nghiệp vụ, các luồng chính và điểm cần chú ý của feature "${handbook?.featureName || task.title}".`,
      );
    }

    if (scope) {
      lines.push(`- Phạm vi code FE: ${scope}`);
    }

    if (tlnvFiles.length > 0) {
      const fileLines = tlnvFiles.map((f) => `${f.name} (${f.absPath})`).join('; ');
      lines.push(`- Tài liệu TLNV đính kèm: ${fileLines}`);
    }
    if (apiFiles.length > 0) {
      const apiFileLines = apiFiles.map((f) => `${f.name} (${f.absPath})`).join('; ');
      lines.push(`- Tài liệu API đính kèm: ${apiFileLines}`);
    }
    if (figmaScreens.length > 0) {
      lines.push(`- Màn hình Figma của Feature (${figmaScreens.length}): ${figmaScreens.slice(0, 6).map((s) => s.name).join(', ')}`);
    }

    if (handbook) {
      if (handbook.summary?.trim()) {
        lines.push(`- Tóm tắt hiện có: ${handbook.summary.trim()}`);
      }

      const matchedActionSnippets: string[] = [];
      for (const scr of filtered.screens.slice(0, 3)) {
        for (const act of (scr.actions ?? []).slice(0, 3)) {
          const apis = (act.apis ?? [])
            .map((a) => `${(a.method || '').toUpperCase()} ${a.endpoint}`.trim())
            .filter(Boolean)
            .join(', ');
          const apiNote = apis ? ` [API: ${apis}]` : '';
          const refNote = act.codeRef ? ` (@${act.codeRef})` : '';
          matchedActionSnippets.push(`  • ${scr.name} → ${act.name}${apiNote}${refNote}`);
          if (matchedActionSnippets.length >= 6) break;
        }
        if (matchedActionSnippets.length >= 6) break;
      }

      if (matchedActionSnippets.length > 0) {
        lines.push('- Các thao tác liên quan trong sổ tay:');
        lines.push(...matchedActionSnippets);
      }

      if (filtered.gaps.length > 0) {
        lines.push('- Lỗ hổng / sai lệch liên quan:');
        for (const g of filtered.gaps.slice(0, 3)) {
          lines.push(`  • [${g.severity}] ${g.title}${g.questionForTeam ? ` — Hỏi team: ${g.questionForTeam}` : ''}`);
        }
      }
    }

    lines.push('', 'Hãy trả lời ngắn gọn, rõ ràng bằng tiếng Việt dễ hiểu (kèm dẫn chứng file/API trong repo nếu có).');

    let contextLabel = `Hiểu nghiệp vụ · ${handbook?.featureName || task.title}`;
    if (q) {
      const shortQuery = q.length > 36 ? `${q.slice(0, 36)}…` : q;
      contextLabel = `Hiểu nghiệp vụ · ${shortQuery}`;
    }

    ui.sendToAgentChat({
      contextLabel,
      sourceTab: 'bizflow',
      mode: 'plan',
      directChat: true,
      prompt: lines.join('\n'),
    });
  }

  function actionSummaryCountLabel(action: HandbookAction): string {
    const apiCount = (action.apis ?? []).length;
    if (apiCount > 0) return `${apiCount} API`;
    const ruleCount = (action.rules ?? []).length;
    if (ruleCount > 0) return `${ruleCount} rule`;
    return '';
  }

  const canAskGlobalAi = $derived(Boolean(searchQuery.trim() || handbook || hasAnySources));
</script>

<div class="flex h-full min-h-0 flex-col bg-bg">
  <!-- Calm 1-line warning banner if repoPath is missing -->
  {#if !hasRepo}
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/35 bg-warning-soft/50 px-3.5 py-2 text-[11.5px] text-fg">
      <div class="flex items-center gap-2">
        <AlertTriangle size={14} class="shrink-0 text-warning" aria-hidden="true" />
        <span>Feature chưa chọn thư mục Repo nên chưa thể chạy AI tóm tắt TLNV hay ghép Code &amp; API.</span>
      </div>
      <Button size="xs" variant="outline" icon={Settings} onclick={() => ui.openSettings('workspace')}>
        Mở Cài đặt Repo
      </Button>
    </div>
  {/if}

  {#if loading}
    <div class="flex flex-col gap-2.5 p-4">
      <Skeleton class="h-9" />
      <Skeleton class="h-10" />
      <Skeleton class="h-64" />
    </div>
  {:else if loadError}
    <div class="flex flex-1 items-center justify-center p-6">
      <ErrorBanner class="w-full max-w-lg" error={loadError} area="Hiểu nghiệp vụ" onretry={() => void load()} />
    </div>
  {:else}
    <!-- Top Bar: Sub-tabs + TLNV pills + Scope dropdown + Actions -->
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-surface/40 px-3.5 py-2">
      <!-- Left: 4 Sub-tabs -->
      <div class="inline-flex shrink-0 items-center gap-0.5 rounded-[6px] border border-line bg-surface p-0.5 text-[11px]">
        <button
          type="button"
          onclick={() => (activeSubTab = 'flows')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {subTabButtonClass('flows')}"
        >
          <Layers size={12} aria-hidden="true" />
          <span>Luồng &amp; Nghiệp vụ</span>
        </button>

        <button
          type="button"
          onclick={() => (activeSubTab = 'visualize')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {subTabButtonClass('visualize')}"
        >
          <Workflow size={12} aria-hidden="true" />
          <span>Sơ đồ trực quan</span>
        </button>

        <button
          type="button"
          onclick={() => (activeSubTab = 'gaps')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {subTabButtonClass('gaps')}"
        >
          <AlertTriangle size={12} aria-hidden="true" />
          <span>Lỗ hổng tài liệu ({openGapCount})</span>
        </button>

        <button
          type="button"
          onclick={() => (activeSubTab = 'apis')}
          class="inline-flex items-center gap-1.5 rounded-[4px] px-2.5 py-1 font-medium whitespace-nowrap transition-colors {subTabButtonClass('apis')}"
        >
          <Network size={12} aria-hidden="true" />
          <span>Tra cứu API &amp; Trường</span>
        </button>
      </div>

      <!-- Right: Sources (TLNV + API + Figma) + Scope + Primary CTAs -->
      <div class="flex flex-wrap items-center gap-1.5">
        {#each tlnvFiles.slice(0, 2) as file (file.absPath)}
          <span
            title={`TLNV: ${file.absPath}`}
            class="inline-flex h-6 max-w-[140px] items-center gap-1 rounded-[5px] border border-line bg-bg pl-2 pr-1 text-[10.5px] text-fg"
          >
            <FileText size={11} class="shrink-0 text-muted" aria-hidden="true" />
            <span class="truncate">{file.name}</span>
            <button
              type="button"
              aria-label={`Gỡ TLNV ${file.name}`}
              disabled={running || busy !== ''}
              onclick={() => void removeDoc('tlnv', file.absPath)}
              class="flex size-4 shrink-0 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong disabled:opacity-40"
            >
              <X size={10} aria-hidden="true" />
            </button>
          </span>
        {/each}
        {#if tlnvFiles.length > 2}
          <span
            title={tlnvFiles.slice(2).map((f) => f.name).join(', ')}
            class="inline-flex h-6 shrink-0 items-center rounded-[5px] border border-line bg-bg px-1.5 text-[10.5px] text-muted"
          >
            +{tlnvFiles.length - 2} TLNV
          </span>
        {/if}

        <Button
          size="xs"
          variant="outline"
          icon={Plus}
          loading={busy === 'attach'}
          disabled={running}
          onclick={() => void attachTlnv()}
          title="TLNV = Tài liệu Nghiệp vụ do BA viết (luồng, quy tắc, màn hình). Hỗ trợ .docx / .md / .pdf"
        >
          Thêm TLNV
        </Button>

        {#each apiFiles.slice(0, 2) as file (file.absPath)}
          <span
            title={`API: ${file.absPath}`}
            class="inline-flex h-6 max-w-[140px] items-center gap-1 rounded-[5px] border border-info/35 bg-info-soft/30 pl-2 pr-1 text-[10.5px] text-fg"
          >
            <Network size={11} class="shrink-0 text-info" aria-hidden="true" />
            <span class="truncate">{file.name}</span>
            <button
              type="button"
              aria-label={`Gỡ API ${file.name}`}
              disabled={running || busy !== ''}
              onclick={() => void removeDoc('api', file.absPath)}
              class="flex size-4 shrink-0 items-center justify-center rounded-[3px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong disabled:opacity-40"
            >
              <X size={10} aria-hidden="true" />
            </button>
          </span>
        {/each}
        {#if apiFiles.length > 2}
          <span
            title={apiFiles.slice(2).map((f) => f.name).join(', ')}
            class="inline-flex h-6 shrink-0 items-center rounded-[5px] border border-info/35 bg-info-soft/30 px-1.5 text-[10.5px] text-info"
          >
            +{apiFiles.length - 2} API
          </span>
        {/if}

        <Button
          size="xs"
          variant="outline"
          icon={Plus}
          loading={busy === 'attach'}
          disabled={running}
          onclick={() => void attachApi()}
        >
          Thêm API
        </Button>

        {#if figmaScreens.length > 0}
          <button
            type="button"
            onclick={() => (includeFigma = !includeFigma)}
            title="Bật/tắt đưa danh sách màn hình Figma của Feature vào phân tích"
            class="inline-flex h-6 items-center gap-1 rounded-[5px] border px-2 text-[10.5px] font-medium transition-colors {includeFigma
              ? 'border-fg-strong/40 bg-surface-2 text-fg-strong'
              : 'border-line bg-bg text-muted hover:text-fg'}"
          >
            <Layers size={11} aria-hidden="true" />
            <span>Figma ({figmaScreens.length} màn)</span>
          </button>
        {/if}

        {#if scopeOptions.length > 0}
          <Select
            inputSize="xs"
            mono
            icon={FolderGit2}
            class="w-[180px] max-w-[220px]"
            ariaLabel="Phạm vi code FE"
            title="Thư mục feature trong repo để ghép Code & API"
            options={scopeOptions}
            bind:value={selectedScope}
            placeholder="Phạm vi code…"
          />
        {/if}

        <!-- One obvious next step (changes with progress); everything else lives in the overflow menu -->
        <span class="hidden text-[10.5px] text-muted @min-[1100px]:inline" title={nextStep.hint}>{nextStep.stepLabel}</span>
        <Button
          size="xs"
          variant="primary"
          icon={nextStep.icon}
          loading={nextStep.loading}
          disabled={nextStep.disabled}
          title={nextStep.hint}
          onclick={nextStep.run}
        >
          {nextStep.label}
        </Button>

        <Menu icon={Ellipsis} label="Thao tác khác với Sổ tay" items={overflowItems} />
      </div>
    </div>

    <!-- Global 5-Second Instant Search Bar (hidden on Sơ đồ trực quan to maximize canvas height) -->
    {#if activeSubTab !== 'visualize'}
    <div class="flex shrink-0 flex-wrap items-center gap-2 border-b border-line bg-bg px-3.5 py-2">
      <div class="relative flex min-w-[240px] flex-1 items-center">
        <Search size={13} class="pointer-events-none absolute left-2.5 text-muted" aria-hidden="true" />
        <input
          type="text"
          bind:value={searchQuery}
          onkeydown={(e) => {
            if (e.key === 'Escape' && searchQuery) {
              searchQuery = '';
            }
          }}
          placeholder="Tìm nhanh lúc họp: gõ tên nút, trường, API, mã lỗi..."
          class="h-7.5 w-full rounded-[6px] border border-line bg-surface pr-8 pl-8 text-[12px] text-fg-strong placeholder:text-subtle focus:border-line-strong focus:outline-none"
        />
        {#if searchQuery}
          <button
            type="button"
            aria-label="Xóa từ khóa tìm kiếm"
            onclick={() => (searchQuery = '')}
            class="absolute right-2 flex size-5 items-center justify-center rounded-[4px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong"
          >
            <X size={12} aria-hidden="true" />
          </button>
        {/if}
      </div>

      {#if handbook && searchQuery.trim()}
        <span class="text-[11px] text-muted tabular-nums">
          {filtered.screens.length} màn hình · {filtered.gaps.length} lỗ hổng · {filteredApiRows.length} API
        </span>
      {/if}

      <Button
        size="sm"
        variant="soft"
        icon={Bot}
        disabled={!canAskGlobalAi}
        onclick={handleSearchAskAi}
        title={`Gửi câu hỏi hoặc từ khóa đang gõ kèm ngữ cảnh TLNV sang ${ui.agentLabel} Chat`}
      >
        Hỏi AI câu này
      </Button>
    </div>
    {/if}

    <!-- Body: Empty States or Handbook Views -->
    {#if !handbook}
      <div class="flex flex-1 items-center justify-center overflow-y-auto p-6">
        {#if !hasAnySources}
          <EmptyState
            icon={FileText}
            title="Chưa có TLNV hay Tài liệu API"
            description="Gắn file TLNV (.docx, .md, .pdf) và/hoặc tài liệu API (.md, .pdf, .json, .yaml) để Kounter ghép cùng Figma thành Sổ tay nghiệp vụ & sơ đồ liên kết UI ↔ API ↔ BE."
          >
            <div class="flex flex-wrap items-center justify-center gap-2">
              <Button variant="primary" icon={Plus} loading={busy === 'attach'} onclick={() => void attachTlnv()}>
                Chọn file TLNV
              </Button>
              <Button variant="outline" icon={Plus} loading={busy === 'attach'} onclick={() => void attachApi()}>
                Chọn tài liệu API (.md / .pdf)
              </Button>
            </div>
          </EmptyState>
        {:else}
          <div class="flex w-full max-w-lg flex-col items-center gap-3 rounded-[8px] border border-line bg-surface p-6 text-center">
            <div class="flex size-11 items-center justify-center rounded-[8px] border border-line bg-bg text-fg-strong">
              <Sparkles size={20} aria-hidden="true" />
            </div>

            <div class="space-y-1">
              <h3 class="text-[14px] font-semibold text-fg-strong">
                Đã gắn {tlnvFiles.length} TLNV · {apiFiles.length} tài liệu API{figmaScreens.length > 0 ? ` · ${figmaScreens.length} màn Figma` : ''}
              </h3>
              <p class="text-[12px] leading-relaxed text-muted">
                Chạy tổng hợp để Kounter ghép 3 nguồn thành bức tranh hoàn chỉnh: vào màn gọi API nào, ghép data lên vùng UI nào, xử lý phản hồi BE ra sao và chỗ nào còn mơ hồ.
              </p>
            </div>

            <div class="flex w-full flex-col gap-1.5 rounded-[6px] border border-line bg-bg p-2.5 text-left">
              {#each tlnvFiles as file (`tlnv-${file.absPath}`)}
                <div class="flex items-center gap-2 text-[11.5px] text-fg">
                  <FileText size={13} class="shrink-0 text-muted" aria-hidden="true" />
                  <span class="min-w-0 flex-1 truncate font-medium text-fg-strong">{file.name}</span>
                  <Badge tone="neutral">TLNV</Badge>
                </div>
              {/each}
              {#each apiFiles as file (`api-${file.absPath}`)}
                <div class="flex items-center gap-2 text-[11.5px] text-fg">
                  <Network size={13} class="shrink-0 text-info" aria-hidden="true" />
                  <span class="min-w-0 flex-1 truncate font-medium text-fg-strong">{file.name}</span>
                  <Badge tone="info">API</Badge>
                </div>
              {/each}
            </div>

            <div class="flex flex-wrap items-center justify-center gap-2 pt-1">
              <Button
                variant="primary"
                icon={BookOpenCheck}
                loading={busy === 'summarize' || running}
                disabled={!hasRepo || running || busy !== ''}
                onclick={() => void runSummarize()}
              >
                Tổng hợp TLNV + API &amp; Soi lỗ hổng
              </Button>
              <Button variant="outline" icon={Plus} disabled={running} onclick={() => void attachTlnv()} title="TLNV = Tài liệu Nghiệp vụ do BA viết (luồng, quy tắc, màn hình). Hỗ trợ .docx / .md / .pdf">
                Thêm TLNV
              </Button>
              <Button variant="outline" icon={Plus} disabled={running} onclick={() => void attachApi()}>
                Thêm API (.md/.pdf)
              </Button>
            </div>
          </div>
        {/if}
      </div>
    {:else if activeSubTab === 'flows'}
      <div class="flex min-h-0 flex-1 flex-col">
        <!-- Compact Top Summary Strip -->
        {#if resp?.lastParseError}
          <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-danger/35 bg-danger-soft/40 px-3.5 py-2 text-[11.5px] text-danger">
            <span class="min-w-0 flex-1">{resp.lastParseError}</span>
            <Button size="xs" variant="soft" disabled={running} onclick={() => void runSummarize()}>
              Chạy lại Tổng hợp
            </Button>
          </div>
        {:else if resp?.isStale && (resp.staleReasons?.length ?? 0) > 0}
          <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/35 bg-warning/10 px-3.5 py-2 text-[11.5px] text-fg">
            <span class="min-w-0 flex-1">
              <strong class="font-medium text-warning">Sổ tay có thể đã cũ:</strong> {resp.staleReasons?.join(' · ')}
            </span>
            <div class="flex items-center gap-1.5">
              <Button size="xs" variant="outline" disabled={running} onclick={() => void runSummarize()}>
                Tóm tắt lại
              </Button>
              {#if hasRepo}
                <Button size="xs" variant="soft" disabled={running} onclick={() => void runMapCode()}>
                  Ghép lại Code
                </Button>
              {/if}
            </div>
          </div>
        {/if}
        {#if handbook.summary?.trim() || handbook.featureName?.trim()}
          <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-surface/30 px-3.5 py-2">
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                {#if handbook.featureName?.trim()}
                  <span class="text-[12px] font-semibold text-fg-strong">{handbook.featureName.trim()}</span>
                {/if}
                {#if handbook.featureScope?.trim()}
                  <Badge mono tone="neutral">{handbook.featureScope.trim()}</Badge>
                {/if}
                {#if handbook.repoBranch?.trim()}
                  <Badge mono icon={GitBranch} tone="neutral">{handbook.repoBranch.trim()}</Badge>
                {/if}
                <Badge tone={hasCodeMap ? 'success' : 'warning'}>
                  {hasCodeMap ? 'Đã ghép Code & API' : 'Mới tóm tắt TLNV'}
                </Badge>
              </div>
              {#if handbook.summary?.trim()}
                <p class="mt-0.5 line-clamp-2 text-[11.5px] leading-relaxed text-muted">
                  {handbook.summary.trim()}
                </p>
              {/if}
            </div>

            {#if handbook.mappedAt || handbook.summarizedAt}
              <span class="shrink-0 font-mono text-[10.5px] text-subtle">
                {handbook.mappedAt ? `Ghép code: ${formatDateTime(handbook.mappedAt)}` : `Tóm tắt: ${formatDateTime(handbook.summarizedAt ?? '')}`}
              </span>
            {/if}
          </div>
        {/if}

        <!-- 2-Column Split: Left Screens/Actions Accordion, Right HandbookActionDetail -->
        {#if filtered.screens.length === 0}
          <div class="flex flex-1 items-center justify-center p-6">
            <EmptyState
              compact
              icon={Search}
              title={searchQuery.trim() ? 'Không tìm thấy màn hình hay thao tác khớp từ khóa' : 'Chưa có màn hình nào trong Sổ tay'}
              description={searchQuery.trim()
                ? `Không có mục nào khớp "${searchQuery.trim()}". Bạn có thể bấm "Hỏi AI câu này" để nhờ ${ui.agentLabel} tra trực tiếp từ TLNV và code.`
                : 'Hãy bấm "Tóm tắt TLNV" để trích xuất màn hình và thao tác từ tài liệu.'}
            >
              {#if searchQuery.trim()}
                <Button size="xs" variant="outline" onclick={() => (searchQuery = '')}>Xóa từ khóa</Button>
                <Button size="xs" variant="soft" icon={Bot} onclick={handleSearchAskAi}>Hỏi AI câu này</Button>
              {/if}
            </EmptyState>
          </div>
        {:else}
          <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line md:grid-cols-[290px_minmax(0,1fr)] md:divide-x md:divide-y-0 lg:grid-cols-[320px_minmax(0,1fr)]">
            <!-- Left: Compact Collapsible Screens & Actions -->
            <aside class="flex min-h-0 flex-col overflow-y-auto bg-surface/25 p-2">
              <div class="flex flex-col gap-1.5">
                {#each filtered.screens as screen (screen.id)}
                  {@const actions = screen.actions ?? []}
                  {@const expanded = isScreenExpanded(screen.id)}
                  {@const isScreenSelected = selectedScreen?.id === screen.id}
                  {@const figmaCount = (screen.figmaScreenNames ?? []).length}
                  {@const isScreenStale = staleScreenIds.has(screen.id)}

                  <div class="rounded-[6px] border border-line bg-surface">
                    <button
                      type="button"
                      onclick={() => toggleScreenCollapse(screen.id)}
                      class="flex w-full items-center justify-between gap-2 px-2.5 py-2 text-left transition-colors hover:bg-surface-2/60"
                    >
                      <div class="flex min-w-0 flex-1 items-center gap-1.5">
                        {#if expanded}
                          <ChevronDown size={13} class="shrink-0 text-muted" aria-hidden="true" />
                        {:else}
                          <ChevronRight size={13} class="shrink-0 text-muted" aria-hidden="true" />
                        {/if}
                        <span class="truncate text-[12px] font-semibold {isScreenSelected ? 'text-fg-strong' : 'text-fg'}">
                          {screen.name || screen.id}
                        </span>
                      </div>
                      <div class="flex shrink-0 items-center gap-1">
                        {#if isScreenStale}
                          <span
                            title="File code gắn với màn hình này vừa thay đổi sau lần Ghép Code gần nhất — nên bấm Ghép lại Code để sổ tay khớp code mới"
                            class="rounded-[4px] border border-warning/40 bg-warning/15 px-1 py-0.5 text-[9.5px] font-medium text-warning"
                          >
                            Code đã đổi
                          </span>
                        {/if}
                        {#if figmaCount > 0}
                          <span
                            title={`${figmaCount} frame Figma liên kết`}
                            class="rounded-[4px] border border-line bg-bg px-1 py-0.5 text-[9.5px] text-info tabular-nums"
                          >
                            {figmaCount} Figma
                          </span>
                        {/if}
                        <span
                          title={`${actions.length} thao tác (nút bấm, sự kiện khi vào màn…)`}
                          class="rounded-[4px] bg-bg px-1.5 py-0.5 text-[10px] text-muted tabular-nums"
                        >
                          {actions.length} thao tác
                        </span>
                      </div>
                    </button>

                    {#if expanded}
                      <div class="flex flex-col gap-0.5 border-t border-line/70 p-1">
                        {#if actions.length === 0}
                          <button
                            type="button"
                            onclick={() => selectAction(screen.id, null)}
                            class="rounded-[4px] px-2.5 py-1.5 text-left text-[11px] text-muted transition-colors hover:bg-surface-2"
                          >
                            Chưa tách thao tác cụ thể
                          </button>
                        {:else}
                          {#each actions as action (action.id)}
                            {@const isSelected = selectedScreen?.id === screen.id && selectedAction?.id === action.id}
                            {@const metaLabel = actionSummaryCountLabel(action)}
                            {@const devCount = (action.codeDeviations ?? []).length}
                            {@const isActionStale =
                              staleActionIds.has(`${screen.id}::${action.id}`) ||
                              (!screen.id && staleActionIds.has(action.id))}
                            <button
                              type="button"
                              onclick={() => selectAction(screen.id, action.id)}
                              class="flex w-full items-center justify-between gap-2 rounded-[4px] px-2.5 py-1.5 text-left text-[11.5px] transition-colors {isSelected
                                ? 'bg-fg-strong font-medium text-bg'
                                : 'text-fg hover:bg-surface-2 hover:text-fg-strong'}"
                            >
                              <span class="min-w-0 flex-1 truncate">
                                {#if action.phase === 'on_load'}
                                  <span class="mr-1 rounded-[3px] px-1 py-0 text-[9.5px] font-medium {isSelected ? 'bg-bg/20 text-bg' : 'bg-info-soft text-info'}">
                                    Vào màn
                                  </span>
                                {/if}
                                {action.name || action.id}
                              </span>
                              <span class="flex shrink-0 items-center gap-1">
                                {#if isActionStale}
                                  <span
                                    title="File code gắn với thao tác này vừa thay đổi trong Git — nên ghép lại code"
                                    class="inline-flex size-1.5 rounded-full bg-danger"
                                  ></span>
                                {/if}
                                {#if devCount > 0}
                                  <span
                                    title={`${devCount} điểm lệch Code vs TLNV`}
                                    class="inline-flex size-1.5 rounded-full bg-warning"
                                  ></span>
                                {/if}
                                {#if metaLabel}
                                  <span class="text-[10px] tabular-nums {isSelected ? 'text-bg/75' : 'text-muted'}">
                                    {metaLabel}
                                  </span>
                                {/if}
                              </span>
                            </button>
                          {/each}
                        {/if}
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>
            </aside>

            <!-- Right: Action Detail -->
            <main class="min-h-0 min-w-0 overflow-y-auto p-3.5">
              {#if selectedScreen && selectedAction}
                <HandbookActionDetail
                  screen={selectedScreen}
                  action={selectedAction}
                  {hasCodeMap}
                  onAskAi={handleActionAskAi}
                />
              {:else if selectedScreen}
                <div class="rounded-[6px] border border-line bg-surface p-4">
                  <h3 class="text-[13px] font-semibold text-fg-strong">{selectedScreen.name}</h3>
                  {#if selectedScreen.route?.trim()}
                    <p class="mt-1 font-mono text-[11px] text-info">{selectedScreen.route.trim()}</p>
                  {/if}
                  {#if selectedScreen.summary?.trim()}
                    <p class="mt-2 text-[12px] leading-relaxed text-fg">{selectedScreen.summary.trim()}</p>
                  {/if}
                  <p class="mt-2 text-[11.5px] text-muted">Màn hình này chưa có thao tác chi tiết nào được ghi nhận.</p>
                </div>
              {/if}
            </main>
          </div>
        {/if}
      </div>
    {:else if activeSubTab === 'visualize'}
      <div class="flex min-h-0 flex-1 flex-col p-3.5">
        <HandbookVisualizeView
          taskId={task.id}
          {handbook}
          {figmaScreens}
          {hasCodeMap}
          initialScreenId={selectedScreenId ?? ''}
          onJumpToAction={jumpToAction}
          onJumpToGaps={() => (activeSubTab = 'gaps')}
        />
      </div>
    {:else if activeSubTab === 'gaps'}
      <div class="min-h-0 flex-1 overflow-y-auto p-3.5">
        {#if searchQuery.trim() && filtered.gaps.length === 0 && totalGapCount > 0}
          <EmptyState
            compact
            icon={Search}
            title="Không có lỗ hổng nào khớp từ khóa"
            description={`Không tìm thấy lỗ hổng tài liệu khớp "${searchQuery.trim()}".`}
          >
            <Button size="xs" variant="outline" onclick={() => (searchQuery = '')}>Xóa từ khóa</Button>
          </EmptyState>
        {:else}
          {#key task.id}
            <HandbookGapsView
              gaps={filtered.gaps}
              screens={handbook.screens ?? []}
              {savingGapId}
              onSaveGap={handleSaveGap}
              onJumpToAction={jumpToAction}
            />
          {/key}
        {/if}
      </div>
    {:else}
      <div class="min-h-0 flex-1 overflow-y-auto p-3.5">
        <HandbookApiLookup
          rows={filteredApiRows}
          {hasCodeMap}
          onJumpToAction={jumpToAction}
        />
      </div>
    {/if}
  {/if}
</div>
