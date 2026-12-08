<script lang="ts">
  import {
    AlertTriangle,
    ArrowDown,
    AtSign,
    Check,
    CheckCircle2,
    ChevronDown,
    Circle,
    Copy,
    CornerDownLeft,
    FileCode2,
    FileDiff,
    History,
    ImagePlus,
    Maximize2,
    MessageSquare,
    MessageSquarePlus,
    Minimize2,
    PanelRight,
    RotateCcw,
    ShieldAlert,
    ShieldCheck,
    Square,
    Undo2,
    X,
    XCircle,
  } from '@lucide/svelte';
  import { onDestroy, tick } from 'svelte';
  import { focusTrap } from '../actions/focusTrap';
  import { api } from '../api';
  import { chooseBrowserFiles, copyText, readFileAsBase64 } from '../native';
  import { agent } from '../stores/agent.svelte';
  import { gitStore } from '../stores/git.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    AcpPermissionOption,
    AcpPlanEntry,
    AcpSlashCommand,
    AcpToolCall,
    PromptImageAttachment,
    Run,
    RunMode,
    Task,
  } from '../types';
  import { cx, errMessage, formatDateTime, isImeComposing, runMetaText } from '../utils';
  import BrailleSpinner from './BrailleSpinner.svelte';
  import ChatMarkdown from './ChatMarkdown.svelte';
  import ChangedFilesPanel from './chat/ChangedFilesPanel.svelte';
  import CheckpointRevertDialog from './chat/CheckpointRevertDialog.svelte';
  import ConversationHistoryPopover from './chat/ConversationHistoryPopover.svelte';
  import ShimmerText from './ShimmerText.svelte';
  import Button from './ui/Button.svelte';
  import IconButton from './ui/IconButton.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';

  let { task, docked = false }: { task: Task | null; docked?: boolean } = $props();

  let resizingPane = $state(false);

  // Responsive docking: keep Workspace >= 500px; auto-switch to overlay on narrow windows
  let winW = $state(typeof window === 'undefined' ? 1440 : window.innerWidth);
  const narrowWindow = $derived(winW < 1080);
  const dockedPaneWidth = $derived.by(() => {
    const sidebarW = ui.sidebarCollapsed ? 56 : ui.sidebarWidth;
    return Math.min(ui.agentPaneWidth, Math.max(360, winW - sidebarW - 500));
  });

  function startPaneResize(e: PointerEvent): void {
    e.preventDefault();
    resizingPane = true;
    const startX = e.clientX;
    const startW = ui.agentPaneWidth;
    let rafId = 0;
    let latestW = startW;
    function onMove(ev: PointerEvent): void {
      latestW = startW + (startX - ev.clientX);
      if (rafId) return;
      rafId = requestAnimationFrame(() => {
        rafId = 0;
        ui.setAgentPaneWidth(latestW, false);
      });
    }
    function onUp(): void {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      ui.setAgentPaneWidth(latestW, true);
      resizingPane = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  }

  let logEl = $state<HTMLDivElement | null>(null);
  let textareaEl = $state<HTMLTextAreaElement | null>(null);
  let stick = $state(true);
  let followup = $state('');
  let composerMode = $state<RunMode>('accept-edits');
  let viewMode = $state<'chat' | 'diff'>('chat');
  let expandedFull = $state(false);
  let historyOpen = $state(false);
  let statsOpen = $state(false);
  let changedFilesCount = $state(0);
  let diffRefreshTick = $state(0);
  let copiedRunId = $state<string | null>(null);
  let slashMenuOpen = $state(false);
  let mentionOpen = $state(false);
  let mentionQuery = $state('');
  let mentionResults = $state<string[]>([]);
  let mentionIndex = $state(0);
  let mentionStart = $state(-1);
  let attachedImages = $state<PromptImageAttachment[]>([]);
  let attachedContextLabel = $state('');
  let pendingDirectChat = $state(true);
  let showAllHistory = $state(false);
  let creatingQuickTask = $state(false);
  let lastDispatchSeq = 0;
  let revertRunTarget = $state<Run | null>(null);
  let canUndoRevert = $state(false);
  let undoingRevert = $state(false);
  let answeringPerm = $state(false);
  /** Queued steer messages typed while Antigravity is still running (LearnHarness composer steering). */
  let queuedPrompts = $state<
    { id: string; text: string; mode: RunMode; images: { mimeType: string; base64: string }[]; directChat: boolean }[]
  >([]);

  const running = $derived(task?.status === 'running');
  const allRuns = $derived(task?.runs ?? []);
  const sessionStartIdx = $derived(Math.max(0, Math.min(task?.chatSessionStartIdx ?? 0, allRuns.length)));
  const runs = $derived(showAllHistory ? allRuns : allRuns.slice(sessionStartIdx));
  const hiddenHistoryCount = $derived(showAllHistory ? 0 : sessionStartIdx);
  const latest = $derived(runs.length > 0 ? runs[runs.length - 1] : undefined);
  const live = $derived(task ? agent.buffers[task.id] : undefined);
  const activeTool = $derived(task ? (agent.activeTool[task.id] ?? '') : '');
  const toolSteps = $derived(task ? (agent.toolSteps[task.id] ?? []) : []);
  const pendingIntro = $derived(task ? Boolean(agent.pendingIntro[task.id]) : false);

  const liveThoughts = $derived(task ? (agent.thoughts[task.id] ?? '') : '');
  const liveAcpTools = $derived<AcpToolCall[]>(task ? (agent.acpTools[task.id] ?? []) : []);
  const livePlan = $derived<AcpPlanEntry[]>(task ? (agent.acpPlan[task.id] ?? []) : []);
  const contextUsage = $derived(task ? agent.acpUsage[task.id] : undefined);
  const tierLabel = $derived(task ? (agent.acpTier[task.id] ?? '') : '');
  const pendingPerm = $derived(task ? agent.pendingPermissions[task.id] : undefined);
  const acpConfigOptions = $derived(task ? (agent.acpConfigOptions[task.id] ?? []) : []);
  const agyCaps = $derived(agent.capabilities);
  const isAcpActive = $derived(
    latest?.transport === 'acp' ||
      Boolean(agyCaps?.installed && agyCaps?.acpSupported && agyCaps?.transport !== 'headless'),
  );

  const rawText = $derived(live !== undefined ? live : latest?.responseText || '');
  const deniedCount = $derived(latest?.deniedActions?.length ?? 0);
  const runError = $derived(!running ? (latest?.error ?? '') : '');
  const isPermDenied = $derived(!running && (latest?.status === 'PERMISSION_DENIED' || deniedCount > 0));
  const canSend = $derived(followup.trim().length > 0 || attachedImages.length > 0);

  const contextUsageLabel = $derived.by(() => {
    if (!contextUsage || !contextUsage.size) return '';
    const usedK = contextUsage.used >= 1000 ? `${(contextUsage.used / 1000).toFixed(1)}k` : `${contextUsage.used}`;
    const sizeM =
      contextUsage.size >= 1_000_000
        ? `${(contextUsage.size / 1_000_000).toFixed(1)}M`
        : `${Math.round(contextUsage.size / 1000)}k`;
    return `${usedK} / ${sizeM}`;
  });

  const slashCommands = $derived.by<AcpSlashCommand[]>(() => {
    const liveCmds = task ? (agent.acpCommands[task.id] ?? []) : [];
    if (liveCmds.length > 0) return liveCmds;
    return [
      { name: 'goal', description: 'Chạy tự động đến khi đạt mục tiêu và kiểm chứng xong' },
      { name: 'compact', description: 'Tóm tắt ngữ cảnh phiên hội thoại để giải phóng token' },
      { name: 'boost', description: 'Tư duy sâu đa góc nhìn cho bài toán phức tạp' },
      { name: 'grill-me', description: 'Phỏng vấn làm rõ thiết kế trước khi code' },
      { name: 'learn', description: 'Lưu quy tắc vừa chỉnh sửa thành rule/skill bền vững' },
    ];
  });

  const filteredSlashCommands = $derived.by<AcpSlashCommand[]>(() => {
    const trimmed = followup.trimStart();
    if (!trimmed.startsWith('/')) return slashCommands.slice(0, 8);
    const token = trimmed.slice(1).split(/\s/)[0].toLowerCase();
    return slashCommands
      .filter((c) => !token || c.name.toLowerCase().includes(token))
      .slice(0, 8);
  });

  const modelOptions = $derived.by<SelectOption[]>(() => {
    const out: SelectOption[] = [{ value: '', label: 'Model mặc định' }];
    const liveModelOpt = acpConfigOptions.find((o) => o.id === 'model');
    if (liveModelOpt?.options && liveModelOpt.options.length > 0) {
      for (const opt of liveModelOpt.options) {
        out.push({ value: opt.value, label: opt.name });
      }
    } else if ((agyCaps?.baseModels?.length ?? 0) > 0) {
      for (const bm of agyCaps?.baseModels ?? []) {
        out.push({ value: bm.id, label: bm.name });
      }
    }
    const cur = (task?.model ?? '').trim();
    if (cur && !out.some((o) => o.value === cur)) {
      out.push({ value: cur, label: cur });
    }
    return out;
  });

  const EFFORT_SELECT_OPTIONS: SelectOption[] = [
    { value: 'low', label: 'Low' },
    { value: 'medium', label: 'Medium' },
    { value: 'high', label: 'High' },
    { value: 'xhigh', label: 'Extra' },
  ];

  const MODE_PILLS: { id: RunMode; label: string; title: string }[] = [
    { id: 'plan', label: 'Plan', title: 'Lập kế hoạch trước, chưa sửa file' },
    { id: 'accept-edits', label: 'Code', title: 'Tự duyệt sửa file trong repo, hỏi khi chạy lệnh' },
    { id: 'auto', label: 'Auto', title: 'Tự duyệt sửa file & lệnh an toàn, hỏi khi rủi ro' },
    { id: 'default', label: 'Hỏi', title: 'Luôn hỏi duyệt trực tiếp trong Kounter' },
  ];

  interface QuickPromptItem {
    label: string;
    mode: RunMode;
    text: string;
    directChat?: boolean;
  }

  const TAB_QUICK_PROMPTS: Record<string, QuickPromptItem[]> = {
    inputs: [
      {
        label: 'Lập Plan từ Figma',
        mode: 'plan',
        directChat: false,
        text: 'Hãy đọc kỹ màn hình Figma & tài liệu đính kèm rồi lập kế hoạch dựng giao diện chuẩn 100% (chưa sửa file).',
      },
      {
        label: 'Code theo Figma',
        mode: 'accept-edits',
        directChat: false,
        text: 'Dựng giao diện chuẩn 100% theo thiết kế Figma và dùng đúng assets đã xuất trong repo.',
      },
      {
        label: 'Soát CSS & i18n',
        mode: 'accept-edits',
        directChat: true,
        text: 'Kiểm tra lại toàn bộ spacing, màu sắc, bo góc, trạng thái responsive và đưa toàn bộ text hiển thị vào src/assets/i18n/vi.json.',
      },
      {
        label: 'Audit UI/UX',
        mode: 'plan',
        directChat: true,
        text: 'Hãy rà soát WCAG contrast, focus keyboard, layout và đề xuất nâng cấp UI/UX cho tính năng hiện tại (vẫn giữ nguyên token thiết kế).',
      },
    ],
    live: [
      {
        label: 'Phân tích lệch Live CSS',
        mode: 'plan',
        directChat: true,
        text: 'Phân tích các điểm sai lệch giao diện giữa bản chạy thật và Figma, chỉ rõ file SCSS/HTML cần chỉnh và ưu tiên sửa.',
      },
      {
        label: 'Chuẩn hóa spacing & token',
        mode: 'accept-edits',
        directChat: true,
        text: 'Rà soát spacing, font-size, màu sắc và bo góc trong component hiện tại để khớp thiết kế Figma.',
      },
      {
        label: 'Kiểm tra responsive',
        mode: 'plan',
        directChat: true,
        text: 'Kiểm tra các breakpoint responsive, trạng thái overflow và ellipsis của màn hình hiện tại.',
      },
    ],
    bugfix: [
      {
        label: 'Tìm nguyên nhân gốc',
        mode: 'plan',
        directChat: true,
        text: 'Hãy khoanh vùng nguyên nhân gốc (root cause) của bug đang mở và chỉ rõ các file liên quan trong repo.',
      },
      {
        label: 'Đề xuất bản vá an toàn',
        mode: 'plan',
        directChat: true,
        text: 'Đề xuất phương án fix ít rủi ro nhất, tránh regression sang các màn hình dùng chung.',
      },
      {
        label: 'Soát edge-case & i18n',
        mode: 'plan',
        directChat: true,
        text: 'Kiểm tra các edge-case (danh sách rỗng, null, loading, error) và key i18n liên quan đến bug hiện tại.',
      },
    ],
    code: [
      {
        label: 'Review Git diff hiện tại',
        mode: 'plan',
        directChat: true,
        text: 'Hãy đọc git diff hiện tại trong repo, review logic, kiểu dữ liệu, hiệu năng và chỉ ra các điểm cần chỉnh trước khi commit.',
      },
      {
        label: 'Tìm rủi ro & edge-case',
        mode: 'plan',
        directChat: true,
        text: 'Kiểm tra các thay đổi chưa commit xem có lỗi null/empty-list, rò rỉ subscription hoặc vi phạm convention nào không.',
      },
      {
        label: 'Gợi ý commit message',
        mode: 'plan',
        directChat: true,
        text: 'Đọc git diff hiện tại và gợi ý commit message ngắn gọn, rõ ý theo chuẩn Conventional Commits.',
      },
    ],
    vdi: [
      {
        label: 'Review commit sắp đóng gói VDI',
        mode: 'plan',
        directChat: true,
        text: 'Kiểm tra các commit & file thay đổi hiện tại trước khi đóng gói VDI: có file rác, debug log hoặc thay đổi ngoài phạm vi không?',
      },
      {
        label: 'Kiểm tra rủi ro conflict VDI',
        mode: 'plan',
        directChat: true,
        text: 'Rà soát các file dùng chung (i18n, routes, shared components) trong thay đổi hiện tại để cảnh báo nguy cơ đè code trên VDI.',
      },
      {
        label: 'Tóm tắt thay đổi gửi team',
        mode: 'plan',
        directChat: true,
        text: 'Tóm tắt ngắn gọn các thay đổi trong nhánh hiện tại (tính năng, file chính, lưu ý test) để gửi kèm gói VDI.',
      },
    ],
    tlgp: [
      {
        label: 'Kiểm tra quy tắc ≤ 20 mục',
        mode: 'plan',
        directChat: true,
        text: 'Rà soát danh sách thành phần màn hình cho Tài liệu Giải pháp (TLGP) theo quy tắc ≤ 20 mục/màn hình và phân cấp hợp lý.',
      },
      {
        label: 'Tổng hợp API & Delta code',
        mode: 'plan',
        directChat: true,
        text: 'Liệt kê các API thêm mới/sửa đổi và thay đổi component chính trong nhánh hiện tại để điền chính xác vào bảng TLGP.',
      },
      {
        label: 'Chuẩn hóa bảng 7 cột',
        mode: 'plan',
        directChat: true,
        text: 'Kiểm tra mô tả nghiệp vụ, kiểu dữ liệu, ràng buộc và xử lý sự kiện theo chuẩn bảng 7 cột TLGP.',
      },
    ],
    bizflow: [
      {
        label: 'Rà soát Gap TLNV ↔ Code',
        mode: 'plan',
        directChat: true,
        text: 'Phân tích các điểm lệch (Gap) giữa Tài liệu Nghiệp vụ và code thực tế, sắp xếp theo mức độ ưu tiên cần xử lý.',
      },
      {
        label: 'Kiểm tra API & mã lỗi',
        mode: 'plan',
        directChat: true,
        text: 'Đối chiếu danh sách API, payload và thông báo lỗi trong code với đặc tả nghiệp vụ.',
      },
      {
        label: 'Tóm tắt luồng Use Case',
        mode: 'plan',
        directChat: true,
        text: 'Tóm tắt ngắn gọn các bước luồng chính, nhánh ngoại lệ và điều kiện nghiệp vụ của tính năng này.',
      },
    ],
  };

  const TAB_BADGE_LABELS: Record<string, string> = {
    inputs: 'Figma → Code',
    live: 'Soi Live CSS',
    bugfix: 'Fix Bug',
    code: 'Code Workbench',
    vdi: 'Đóng gói VDI',
    tlgp: 'Tài liệu TLGP',
    bizflow: 'Hiểu nghiệp vụ',
  };

  const quickPrompts = $derived<QuickPromptItem[]>(
    TAB_QUICK_PROMPTS[ui.activeTab] ?? TAB_QUICK_PROMPTS.inputs,
  );
  const activeTabBadge = $derived(TAB_BADGE_LABELS[ui.activeTab] ?? 'Feature');

  function resizeComposer(): void {
    if (!textareaEl) return;
    const minH = 38;
    const maxH = 192;
    textareaEl.style.height = 'auto';
    const sh = textareaEl.scrollHeight;
    const nextH = Math.min(maxH, Math.max(minH, sh));
    textareaEl.style.height = `${nextH}px`;
    textareaEl.style.overflowY = sh > maxH ? 'auto' : 'hidden';
  }

  $effect(() => {
    const el = textareaEl;
    if (!el) return;
    resizeComposer();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => resizeComposer());
    ro.observe(el);
    return () => ro.disconnect();
  });

  function insertSlashCommand(name: string): void {
    const trimmed = followup.trimStart();
    if (trimmed.startsWith('/')) {
      const rest = trimmed.replace(/^\/\S*\s*/, '');
      followup = rest ? `/${name} ${rest}` : `/${name} `;
    } else {
      followup = `/${name} ${followup}`.trimEnd() + ' ';
    }
    slashMenuOpen = false;
    void tick().then(() => {
      resizeComposer();
      textareaEl?.focus();
    });
  }

  let mentionTimer: ReturnType<typeof setTimeout> | null = null;
  let mentionSeq = 0;

  async function fetchMentionFiles(q: string): Promise<void> {
    if (!task) return;
    const seq = ++mentionSeq;
    try {
      const res = await api<{ ok: boolean; files: string[] }>(
        `/api/tasks/${encodeURIComponent(task.id)}/repo-files?q=${encodeURIComponent(q)}&limit=14`,
      );
      if (seq !== mentionSeq) return;
      mentionResults = res.files ?? [];
      mentionIndex = 0;
    } catch {
      if (seq === mentionSeq) mentionResults = [];
    }
  }

  function insertMentionFile(relPath: string): void {
    const pos = textareaEl?.selectionStart ?? followup.length;
    const start = mentionStart >= 0 ? mentionStart : followup.lastIndexOf('@', pos);
    if (start >= 0) {
      const before = followup.slice(0, start);
      const after = followup.slice(pos);
      followup = `${before}@${relPath} ${after.replace(/^\s+/, '')}`;
    } else {
      followup = `${followup.trimEnd()} @${relPath} `.trimStart();
    }
    mentionOpen = false;
    mentionQuery = '';
    mentionStart = -1;
    void tick().then(() => {
      resizeComposer();
      textareaEl?.focus();
    });
  }

  function triggerMentionButton(): void {
    if (mentionOpen) {
      mentionOpen = false;
      return;
    }
    if (!followup.endsWith('@')) {
      const sep = followup.length > 0 && !/\s$/.test(followup) ? ' ' : '';
      followup = `${followup}${sep}@`;
    }
    mentionStart = followup.lastIndexOf('@');
    mentionQuery = '';
    mentionOpen = true;
    slashMenuOpen = false;
    void fetchMentionFiles('');
    void tick().then(() => {
      resizeComposer();
      textareaEl?.focus();
    });
  }

  let badgeRefreshTimer: ReturnType<typeof setTimeout> | null = null;
  let badgeRefreshSeq = 0;

  async function refreshChangedFilesBadge(): Promise<void> {
    if (!task || !ui.agentDrawerOpen) return;
    const tid = task.id;
    const seq = ++badgeRefreshSeq;
    try {
      // Lightweight `?summary=1` reads directly from Rust RepoIndexCache (0 git diff subprocesses)
      const res = await api<{ ok: boolean; count?: number; files?: unknown[] }>(
        `/api/tasks/${encodeURIComponent(tid)}/changed-files-diff?summary=1`,
      );
      if (seq !== badgeRefreshSeq || task?.id !== tid) return;
      changedFilesCount = typeof res.count === 'number' ? res.count : (res.files ?? []).length;
    } catch {
      // ignore if repo not set
    }
  }

  function scheduleBadgeRefresh(): void {
    if (badgeRefreshTimer) clearTimeout(badgeRefreshTimer);
    badgeRefreshTimer = setTimeout(() => {
      badgeRefreshTimer = null;
      void refreshChangedFilesBadge();
    }, 350);
  }

  function modeBadgeLabel(mode: RunMode): string {
    if (mode === 'plan') return 'Plan';
    if (mode === 'auto') return 'Auto';
    if (mode === 'default') return 'Hỏi quyền';
    return 'Code';
  }

  function permOptionLabel(opt: AcpPermissionOption): string {
    if (opt.kind === 'allow_once') return 'Cho phép lần này';
    if (opt.kind === 'allow_always') return 'Luôn cho phép';
    if (opt.kind === 'reject_once') return 'Từ chối';
    if (opt.kind === 'reject_always') return 'Luôn từ chối';
    return opt.name || opt.optionId;
  }

  function permOptionVariant(opt: AcpPermissionOption): 'primary' | 'secondary' | 'danger' | 'ghost' {
    if (opt.kind === 'allow_once') return 'primary';
    if (opt.kind === 'allow_always') return 'secondary';
    if (opt.kind === 'reject_once' || opt.kind === 'reject_always') return 'danger';
    return 'secondary';
  }

  function userBubbleText(r: Run): string {
    if (r.userMessage?.trim()) return r.userMessage.trim();
    const raw = (r.promptPreview ?? '').trim();
    if (!raw) {
      return r.mode === 'plan' ? 'Lập Plan triển khai Feature' : 'Thực thi code theo thiết kế Figma';
    }
    const firstLine = raw.split('\n').find((l) => l.trim().length > 0)?.trim() ?? '';
    if (raw.includes('TLGP') || raw.includes('TAI LIEU GIAI PHAP') || raw.includes('tlgp')) {
      return 'Tạo & cập nhật Tài liệu Giải pháp (TLGP)';
    }
    if (raw.startsWith('Ban la ') || raw.startsWith('Bạn là ') || raw.includes('THIET KE FIGMA') || raw.length > 420) {
      const hintIdx = raw.indexOf('\n\nLuu y');
      if (hintIdx > 0 && hintIdx < 420) return raw.slice(0, hintIdx).trim();
      return firstLine.length > 160 ? `${firstLine.slice(0, 158)}…` : firstLine;
    }
    const hintIdx = raw.indexOf('\n\nLuu y');
    return hintIdx > 0 ? raw.slice(0, hintIdx).trim() : raw;
  }

  function assistantBubbleText(r: Run, isLast: boolean): string {
    if (isLast && running && live !== undefined) {
      return pendingIntro ? '' : live;
    }
    return r.responseText || '';
  }

  function turnThoughts(r: Run, isLast: boolean): string {
    if (isLast && running) return liveThoughts;
    return r.thinkingText || '';
  }

  function turnToolCalls(r: Run, isLast: boolean): AcpToolCall[] {
    if (isLast && running && liveAcpTools.length > 0) return liveAcpTools;
    return r.toolCalls ?? [];
  }

  function turnPlanEntries(r: Run, isLast: boolean): AcpPlanEntry[] {
    if (isLast && running && livePlan.length > 0) return livePlan;
    return r.planEntries ?? [];
  }

  function onScroll(): void {
    if (!logEl) return;
    stick = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 64;
  }

  function scrollToBottom(): void {
    if (!logEl) return;
    logEl.scrollTo({ top: logEl.scrollHeight, behavior: 'smooth' });
    stick = true;
  }

  function openRepoPath(path: string): void {
    if (!path) return;
    const [rawPath, rawLine] = path.split(':');
    const lineNum = rawLine ? Number.parseInt(rawLine, 10) : undefined;
    const repo = (task?.repoPath || '').replace(/\/+$/, '');
    const norm = rawPath.replace(/\\/g, '/');
    if (repo && norm.startsWith(`${repo}/`)) {
      ui.openCodeFile(norm.slice(repo.length + 1), Number.isFinite(lineNum) ? lineNum : undefined);
      return;
    }
    if (!norm.startsWith('/') && repo) {
      ui.openCodeFile(norm, Number.isFinite(lineNum) ? lineNum : undefined);
      return;
    }
    void tasks.openPath(rawPath, true);
  }

  function quotaBarColor(pct: number): string {
    if (pct <= 15) return 'bg-danger';
    if (pct <= 40) return 'bg-warning';
    return 'bg-success';
  }

  // Stick to bottom on streaming updates
  $effect(() => {
    void live;
    void runs.length;
    void activeTool;
    void liveThoughts;
    void liveAcpTools.length;
    void pendingPerm?.requestId;
    if (!ui.agentDrawerOpen || !stick) return;
    void tick().then(() => {
      if (logEl) logEl.scrollTop = logEl.scrollHeight;
    });
  });

  // Drain queued steer prompt cleanly as soon as the active turn finishes (single-flight lock)
  let drainingQueue = false;
  $effect(() => {
    if (!running && task && queuedPrompts.length > 0 && !drainingQueue) {
      drainingQueue = true;
      const [next, ...rest] = queuedPrompts;
      queuedPrompts = rest;
      composerMode = next.mode;
      void tasks.followUp(next.text, next.mode, next.images, next.directChat).finally(() => {
        drainingQueue = false;
      });
    }
  });

  // Sync mode & reset draft attachments on task change
  $effect(() => {
    const tid = task?.id;
    const mode = task?.mode;
    if (mode === 'plan' || mode === 'auto' || mode === 'default' || mode === 'accept-edits') {
      composerMode = mode;
    } else {
      composerMode = 'accept-edits';
    }
    stick = true;
    showAllHistory = false;
    attachedImages = [];
    attachedContextLabel = '';
    pendingDirectChat = true;
    queuedPrompts = [];
    statsOpen = false;
    historyOpen = false;
    mentionOpen = false;
    revertRunTarget = null;
    canUndoRevert = false;
    if (mentionTimer) {
      clearTimeout(mentionTimer);
      mentionTimer = null;
    }
    if (badgeRefreshTimer) {
      clearTimeout(badgeRefreshTimer);
      badgeRefreshTimer = null;
    }
    if (tid && ui.agentDrawerOpen) {
      void agent.loadCapabilities(false);
      void refreshChangedFilesBadge();
    }
  });

  onDestroy(() => {
    if (mentionTimer) clearTimeout(mentionTimer);
    if (badgeRefreshTimer) clearTimeout(badgeRefreshTimer);
  });

  // Auto-refresh Changed Files badge when Antigravity finishes or git updates (debounced & lightweight)
  $effect(() => {
    void ui.lastAgyDone?.seq;
    void ui.gitTick;
    if (ui.agentDrawerOpen && task) {
      if (viewMode === 'diff') {
        diffRefreshTick += 1;
      }
      scheduleBadgeRefresh();
    }
  });

  $effect(() => {
    if (ui.agentDrawerOpen && ui.agentDraftPrompt.trim()) {
      followup = ui.agentDraftPrompt;
      ui.agentDraftPrompt = '';
      pendingDirectChat = true;
      viewMode = 'chat';
      void tick().then(() => {
        resizeComposer();
        textareaEl?.focus();
      });
    }
  });

  // Unified cross-feature context bridge (`ui.sendToAgentChat`)
  $effect(() => {
    const req = ui.agentChatDispatch;
    if (!req || req.seq === lastDispatchSeq || !ui.agentDrawerOpen) return;
    lastDispatchSeq = req.seq;
    viewMode = 'chat';
    const applyDispatch = async (): Promise<void> => {
      if (!task) {
        await createQuickChatTask();
        await tick();
      }
      if (req.newChat && !running) {
        showAllHistory = false;
        await tasks.resetConversation();
      }
      if (req.mode) composerMode = req.mode;
      attachedContextLabel = req.contextLabel ?? '';
      pendingDirectChat = req.directChat ?? true;
      if (req.images && req.images.length > 0) {
        attachedImages = req.images;
      }
      followup = req.prompt;
      await tick();
      resizeComposer();
      if (req.autoSend && !running) {
        await submitOrStop();
      } else {
        textareaEl?.focus();
        textareaEl?.setSelectionRange(followup.length, followup.length);
      }
    };
    void applyDispatch();
  });

  $effect(() => {
    if (ui.agentDrawerOpen && !agent.capabilities) {
      void agent.loadCapabilities(false);
    }
  });

  async function createQuickChatTask(): Promise<void> {
    if (creatingQuickTask) return;
    creatingQuickTask = true;
    try {
      await tasks.create('Chat nhanh');
      showAllHistory = false;
      viewMode = 'chat';
      pendingDirectChat = true;
      await tick();
      resizeComposer();
      textareaEl?.focus();
    } finally {
      creatingQuickTask = false;
    }
  }

  async function startNewChat(): Promise<void> {
    if (running) return;
    if (!task) {
      await createQuickChatTask();
      return;
    }
    showAllHistory = false;
    historyOpen = false;
    statsOpen = false;
    viewMode = 'chat';
    followup = '';
    attachedImages = [];
    attachedContextLabel = '';
    queuedPrompts = [];
    pendingDirectChat = true;
    await tasks.resetConversation();
    await tick();
    resizeComposer();
    textareaEl?.focus();
  }

  function onKeydown(e: KeyboardEvent): void {
    if (ui.agentDrawerOpen && (e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === 'l') {
      e.preventDefault();
      void startNewChat();
      return;
    }
    if (ui.agentDrawerOpen && e.key === 'Escape') {
      if (mentionOpen) {
        e.preventDefault();
        mentionOpen = false;
      } else if (slashMenuOpen) {
        e.preventDefault();
        slashMenuOpen = false;
      } else if (historyOpen) {
        e.preventDefault();
        historyOpen = false;
      } else if (statsOpen) {
        e.preventDefault();
        statsOpen = false;
      } else if (!(docked && ui.agentDocked && !expandedFull && !narrowWindow)) {
        e.preventDefault();
        ui.closeAgentDrawer();
      }
    }
  }

  async function changeModel(val: string): Promise<void> {
    if (!task) return;
    await tasks.savePatch({ model: val });
    if (val && isAcpActive) {
      try {
        await api(`/api/tasks/${task.id}/acp-config`, {
          method: 'POST',
          body: { configId: 'model', value: val },
        });
      } catch {
        // applied on next turn if no warm session yet
      }
    }
  }

  async function changeEffort(val: string): Promise<void> {
    if (!task) return;
    await tasks.savePatch({ effort: val });
    if (val && isAcpActive) {
      try {
        await api(`/api/tasks/${task.id}/acp-config`, {
          method: 'POST',
          body: { configId: 'thought_level', value: val },
        });
      } catch {
        // applied on next turn if no warm session yet
      }
    }
  }

  async function attachImageFiles(files: File[]): Promise<void> {
    const imgs = files.filter((f) => f.type.startsWith('image/'));
    if (imgs.length === 0) return;
    const room = Math.max(0, 6 - attachedImages.length);
    if (room === 0) {
      toasts.error('Tối đa 6 ảnh đính kèm cho mỗi lượt gửi.');
      return;
    }
    const maxBytes = 5 * 1024 * 1024;
    let skippedOversize = 0;
    let failedRead = 0;
    for (const file of imgs.slice(0, room)) {
      if (file.size > maxBytes) {
        skippedOversize += 1;
        continue;
      }
      try {
        const base64 = await readFileAsBase64(file);
        const mimeType = file.type || 'image/png';
        attachedImages = [
          ...attachedImages,
          {
            name: file.name || `image-${attachedImages.length + 1}.png`,
            mimeType,
            base64,
            previewUrl: `data:${mimeType};base64,${base64}`,
          },
        ];
      } catch {
        failedRead += 1;
      }
    }
    if (imgs.length > room) {
      toasts.error(`Chỉ đính kèm tối đa 6 ảnh (đã bỏ qua ${imgs.length - room} ảnh thừa).`);
    } else if (skippedOversize > 0) {
      toasts.error(`Đã bỏ qua ${skippedOversize} ảnh vượt quá giới hạn 5MB.`);
    } else if (failedRead > 0) {
      toasts.error(`Không đọc được ${failedRead} tệp ảnh.`);
    }
  }

  async function pickImages(): Promise<void> {
    const chosen = await chooseBrowserFiles('image/png,image/jpeg,image/webp', true);
    if (chosen.length > 0) await attachImageFiles(chosen);
  }

  function removeAttachedImage(idx: number): void {
    attachedImages = attachedImages.filter((_, i) => i !== idx);
  }

  function removeQueuedPrompt(id: string): void {
    queuedPrompts = queuedPrompts.filter((q) => q.id !== id);
  }

  function onComposerPaste(e: ClipboardEvent): void {
    const items = Array.from(e.clipboardData?.items ?? []);
    const files: File[] = [];
    for (const item of items) {
      if (item.type.startsWith('image/')) {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      void attachImageFiles(files);
    }
  }

  async function answerPermission(
    opt?: AcpPermissionOption,
    cancelled = false,
    forceAutoApprove = false,
  ): Promise<void> {
    if (!task || !pendingPerm || answeringPerm) return;
    const shouldPersistAuto = !cancelled && (forceAutoApprove || opt?.kind === 'allow_always');
    answeringPerm = true;
    try {
      const ok = await agent.respondPermission(
        task.id,
        pendingPerm.requestId,
        opt?.optionId,
        cancelled,
        shouldPersistAuto,
      );
      if (ok && shouldPersistAuto && !task.autoApprove) {
        await tasks.savePatch({ autoApprove: true });
        toasts.success('Đã bật Tự động duyệt quyền cho Feature này.', { category: 'antigravity' });
      }
    } finally {
      answeringPerm = false;
    }
  }

  async function submitOrStop(): Promise<void> {
    if (!task) return;
    // LearnHarness enterAction grammar: busy + empty = stop; busy + text = queue next turn!
    if (running && !canSend) {
      queuedPrompts = [];
      await tasks.stop();
      return;
    }
    if (!canSend) return;

    const value = followup.trim() || 'Hãy phân tích ảnh đính kèm.';
    const imgs = attachedImages.map((img) => ({ mimeType: img.mimeType, base64: img.base64 }));
    const useDirectChat = pendingDirectChat;
    slashMenuOpen = false;

    if (running) {
      queuedPrompts = [
        ...queuedPrompts,
        {
          id: `q-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          text: value,
          mode: composerMode,
          images: imgs,
          directChat: useDirectChat,
        },
      ];
      followup = '';
      attachedImages = [];
      attachedContextLabel = '';
      pendingDirectChat = true;
      void tick().then(resizeComposer);
      return;
    }

    stick = true;
    const ok = await tasks.followUp(value, composerMode, imgs, useDirectChat);
    if (ok) {
      followup = '';
      attachedImages = [];
      attachedContextLabel = '';
      pendingDirectChat = true;
      void tick().then(resizeComposer);
    }
  }

  async function sendQuick(prompt: QuickPromptItem): Promise<void> {
    if (running || !task) return;
    composerMode = prompt.mode;
    stick = true;
    await tasks.followUp(prompt.text, prompt.mode, undefined, prompt.directChat ?? true);
  }

  async function handleUndoRevert(): Promise<void> {
    if (!task || running || undoingRevert) return;
    undoingRevert = true;
    try {
      const res = await api<{ ok: boolean; totalApplied: number }>(
        `/api/tasks/${encodeURIComponent(task.id)}/checkpoints/undo`,
        { method: 'POST' },
      );
      canUndoRevert = false;
      await gitStore.refresh(undefined, task.id, true);
      toasts.success(`Đã hoàn tác Revert (${res.totalApplied} file trở lại như trước khi revert).`, {
        title: 'Hoàn tác Revert',
      });
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Hoàn tác Revert thất bại' });
    } finally {
      undoingRevert = false;
    }
  }

  async function enableAutoApprove(): Promise<void> {
    await tasks.savePatch({ autoApprove: true });
    toasts.success('Đã bật Auto-approve — bạn có thể chạy lại ngay.', { category: 'antigravity' });
  }

  async function toggleAutoApprove(): Promise<void> {
    if (!task) return;
    const next = !task.autoApprove;
    if (next && composerMode === 'default') {
      composerMode = 'auto';
      await tasks.savePatch({ autoApprove: true, mode: 'auto' });
    } else if (!next && composerMode === 'auto') {
      composerMode = 'default';
      await tasks.savePatch({ autoApprove: false, mode: 'default' });
    } else {
      await tasks.savePatch({ autoApprove: next });
    }
    toasts.show(
      next ? 'Đã bật Auto duyệt quyền cho Feature này.' : 'Đã chuyển về chế độ Hỏi quyền thủ công.',
      'neutral',
      2600,
      { category: 'antigravity' },
    );
  }

  async function selectComposerMode(nextMode: RunMode): Promise<void> {
    composerMode = nextMode;
    if (!task) return;
    if (nextMode === 'auto') {
      await tasks.savePatch({ mode: 'auto', autoApprove: true });
    } else if (nextMode === 'default') {
      await tasks.savePatch({ mode: 'default', autoApprove: false });
    } else {
      await tasks.savePatch({ mode: nextMode });
    }
  }

  function onComposerKey(e: KeyboardEvent): void {
    if (mentionOpen && mentionResults.length > 0) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        mentionIndex = (mentionIndex + 1) % mentionResults.length;
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        mentionIndex = (mentionIndex - 1 + mentionResults.length) % mentionResults.length;
        return;
      }
      if ((e.key === 'Enter' || e.key === 'Tab') && !isImeComposing(e)) {
        e.preventDefault();
        insertMentionFile(mentionResults[mentionIndex] ?? mentionResults[0]);
        return;
      }
    }
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey || !e.shiftKey) && !isImeComposing(e)) {
      e.preventDefault();
      void submitOrStop();
    }
  }

  function onComposerInput(): void {
    resizeComposer();
    const trimmed = followup.trimStart();
    if (trimmed.startsWith('/') && !trimmed.includes(' ')) {
      slashMenuOpen = true;
      mentionOpen = false;
      return;
    }
    if (slashMenuOpen && !trimmed.startsWith('/')) {
      slashMenuOpen = false;
    }

    // Detect `@file` token right before cursor
    const pos = textareaEl?.selectionStart ?? followup.length;
    const before = followup.slice(0, pos);
    const m = /(?:^|\s)@([^\s@]*)$/.exec(before);
    if (m && task) {
      const q = m[1] ?? '';
      mentionStart = pos - q.length - 1;
      mentionQuery = q;
      mentionOpen = true;
      if (mentionTimer) clearTimeout(mentionTimer);
      mentionTimer = setTimeout(() => {
        void fetchMentionFiles(q);
      }, 25);
    } else {
      mentionOpen = false;
      mentionStart = -1;
    }
  }

  async function copyMessage(content: string, runId: string): Promise<void> {
    if (!content) return;
    await copyText(content);
    copiedRunId = runId;
    setTimeout(() => {
      if (copiedRunId === runId) copiedRunId = null;
    }, 1500);
  }
</script>

<svelte:window onkeydown={onKeydown} bind:innerWidth={winW} />

{#if ui.agentDrawerOpen}
  {@const isInlineDocked = docked && ui.agentDocked && !expandedFull && !narrowWindow}
  {#if isInlineDocked}
    <!-- Docked Right Split Pane (side-by-side with Workspace, zero overlay!) -->
    <div
      style={`width: ${dockedPaneWidth}px;`}
      class="@container relative z-20 flex h-full shrink-0 border-l border-line bg-bg"
      role="complementary"
      aria-label={`${ui.agentLabel} Chat`}
    >
      <!-- Left Drag-Resize Handle -->
      <button
        type="button"
        aria-label="Kéo thay đổi chiều rộng khung Chat"
        onpointerdown={startPaneResize}
        class={cx(
          'absolute top-0 bottom-0 -left-1 z-30 w-2 cursor-col-resize bg-transparent transition-colors hover:bg-fg/25',
          resizingPane && 'bg-fg/35',
        )}
      ></button>

      <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-bg">
        {@render drawerContent()}
      </div>
    </div>
  {:else if !docked || !ui.agentDocked || expandedFull || narrowWindow}
    <div class="fixed inset-0 z-50 flex justify-end animate-fade-in">
      <!-- Backdrop -->
      <button
        type="button"
        aria-label={`Đóng ${ui.agentLabel} Chat`}
        onclick={() => ui.closeAgentDrawer()}
        class="absolute inset-0 bg-overlay/70"
      ></button>

      <!-- LearnHarness Full-Bleed Matte Editorial Chat Shell -->
      <div
        use:focusTrap={ui.agentDrawerOpen}
        role="dialog"
        aria-modal="true"
        aria-label={`${ui.agentLabel} Chat`}
        tabindex="-1"
        class={cx(
          '@container relative z-10 flex h-full max-w-full animate-drawer-in flex-col overflow-hidden border-l border-line bg-bg',
          expandedFull ? 'w-full' : 'w-[840px]',
        )}
      >
        {@render drawerContent()}
      </div>
    </div>
  {/if}
{/if}

{#snippet drawerContent()}
      <!-- LearnHarness Quiet TopBar -->
      <header class="flex h-12 shrink-0 items-center justify-between gap-2 border-b border-line/70 bg-bg px-3 @min-[520px]:gap-3 @min-[520px]:px-5">
        <div class="flex min-w-0 items-center gap-2.5">
          {#if running}
            <BrailleSpinner label={`${ui.agentLabel} đang xử lý`} />
          {/if}
          <h3 class="font-title truncate text-[16px] text-fg-strong">
            {ui.agentLabel}
          </h3>
          {#if task?.title}
            <span class="hidden truncate text-[12px] text-muted @min-[560px]:inline">/ {task.title}</span>
          {/if}
          {#if pendingPerm}
            <span class="rounded-[4px] border border-warning/50 bg-warning-soft px-1.5 py-0 font-mono text-[10.5px] text-warning">
              Chờ duyệt quyền
            </span>
          {/if}
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          <!-- Quiet Chat / Files / Raw Switch -->
          <div class="inline-flex rounded-[6px] border border-line bg-surface p-0.5 font-mono text-[11px]">
            <button
              type="button"
              onclick={() => (viewMode = 'chat')}
              class={cx(
                'inline-flex h-6 items-center gap-1 rounded-[4px] px-2 transition-colors',
                viewMode === 'chat' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
              )}
            >
              <MessageSquare size={11} /> <span class="hidden @min-[480px]:inline">Chat</span>
            </button>
            {#if task}
              <button
                type="button"
                onclick={() => {
                  viewMode = 'diff';
                  diffRefreshTick += 1;
                }}
                class={cx(
                  'inline-flex h-6 items-center gap-1 rounded-[4px] px-2 transition-colors',
                  viewMode === 'diff' ? 'bg-surface-2 text-fg-strong' : 'text-muted hover:text-fg-strong',
                )}
              >
                <FileDiff size={11} />
                <span class="hidden @min-[480px]:inline">Files</span>
                {#if changedFilesCount > 0}
                  <span class="text-[10px] text-warning">({changedFilesCount})</span>
                {/if}
              </button>
            {/if}
          </div>

          <Button
            size="xs"
            variant="secondary"
            icon={MessageSquarePlus}
            disabled={running}
            loading={creatingQuickTask}
            title="Mở đoạn chat hoàn toàn mới (⌘⇧L)"
            onclick={() => void startNewChat()}
          >
            <span class="hidden @min-[440px]:inline">Chat mới</span>
          </Button>

          {#if task}
            <button
              type="button"
              onclick={() => void toggleAutoApprove()}
              title={task.autoApprove
                ? 'Đang bật Tự động duyệt quyền — bấm để chuyển sang Hỏi quyền'
                : 'Đang ở chế độ Hỏi quyền — bấm để bật Tự động duyệt quyền'}
              class={cx(
                'inline-flex h-7 items-center gap-1 rounded-md border px-2 text-[11px] font-medium transition-colors',
                task.autoApprove
                  ? 'border-success/40 bg-success-soft/65 text-success hover:bg-success-soft'
                  : 'border-warning/40 bg-warning-soft/65 text-warning hover:bg-warning-soft',
              )}
            >
              <ShieldCheck size={11.5} aria-hidden="true" />
              <span>{task.autoApprove ? 'Auto' : 'Hỏi quyền'}</span>
            </button>
          {/if}

          {#if task}
            <IconButton
              icon={History}
              label="Lịch sử phiên Antigravity (Resume / Compact / Dọn phiên)"
              onclick={() => (historyOpen = !historyOpen)}
            />
          {/if}
          <IconButton
            icon={PanelRight}
            label={ui.agentDocked ? 'Chuyển sang dạng Drawer trượt' : 'Ghim song song bên phải (Split View)'}
            onclick={() => {
              expandedFull = false;
              ui.toggleAgentDocked();
            }}
          />
          <IconButton
            icon={expandedFull ? Minimize2 : Maximize2}
            label={expandedFull ? 'Thu gọn khung Chat' : 'Mở rộng toàn màn hình'}
            onclick={() => (expandedFull = !expandedFull)}
          />
          <IconButton icon={X} label="Đóng (Esc)" onclick={() => ui.closeAgentDrawer()} />
        </div>
      </header>

      {#if ui.aiMode === 'ide-mcp' && !running}
        <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/70 px-4 py-2 text-[11px] text-muted">
          <span class="min-w-0">
            Đang ở chế độ <strong class="font-medium text-fg-strong">IDE (MCP)</strong>: các nút AI tự chuyển sang Antigravity IDE để đạt chất lượng cao nhất.
          </span>
          <button
            type="button"
            onclick={() => ui.setAiMode('builtin')}
            class="shrink-0 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-[10.5px] font-medium text-fg-strong hover:border-line-strong"
          >
            Chạy trong app
          </button>
        </div>
      {/if}

      {#if canUndoRevert && !running && task}
        <div class="flex shrink-0 items-center justify-between gap-2 border-b border-info/40 bg-info-soft/55 px-4 py-1.5 font-mono text-[11px] text-fg-strong">
          <span class="flex min-w-0 items-center gap-1.5 truncate">
            <Undo2 size={12.5} class="shrink-0 text-info" />
            <span class="truncate">Đã revert code về mốc prompt. Bấm nếu muốn hoàn tác lại.</span>
          </span>
          <div class="flex shrink-0 items-center gap-1.5">
            <Button size="xs" variant="secondary" icon={Undo2} loading={undoingRevert} onclick={() => void handleUndoRevert()}>
              Hoàn tác Revert
            </Button>
            <button
              type="button"
              onclick={() => (canUndoRevert = false)}
              aria-label="Ẩn thanh hoàn tác Revert"
              class="flex size-5 items-center justify-center rounded text-muted hover:text-fg-strong"
            >
              <X size={11} />
            </button>
          </div>
        </div>
      {/if}

      {#if isPermDenied || runError}
        <div
          role="alert"
          class={cx(
            'flex shrink-0 items-center justify-between gap-3 border-b px-5 py-2 text-[12px]',
            isPermDenied
              ? 'border-warning/40 bg-warning-soft/70 text-warning'
              : 'border-danger/40 bg-danger-soft/70 text-danger',
          )}
        >
          <div class="flex min-w-0 items-center gap-2">
            <AlertTriangle size={14} class="shrink-0" />
            <span class="truncate">{runError || `Có ${deniedCount} hành động bị từ chối quyền thực thi.`}</span>
          </div>
          {#if isPermDenied && task && !task.autoApprove}
            <Button size="xs" variant="secondary" icon={ShieldCheck} onclick={enableAutoApprove}>
              Bật Auto-approve
            </Button>
          {/if}
        </div>
      {/if}

      <!-- Scrollable Document Transcript + Floating Gradient Dock Overlay -->
      <div class="relative min-h-0 flex-1 overflow-hidden">
        {#if task}
          <ConversationHistoryPopover
            open={historyOpen}
            {task}
            disabled={running}
            onClose={() => (historyOpen = false)}
            onNewChat={() => void startNewChat()}
            onResumed={() => {
              showAllHistory = false;
              viewMode = 'chat';
              void tick().then(() => textareaEl?.focus());
            }}
          />
        {/if}

        {#if viewMode === 'diff' && task}
          <ChangedFilesPanel
            taskId={task.id}
            repoPath={task.repoPath}
            refreshSignal={diffRefreshTick}
            onCountChange={(n) => (changedFilesCount = n)}
          />
        {:else}
        <div
          bind:this={logEl}
          onscroll={onScroll}
          class="absolute inset-0 overflow-y-auto"
          role="log"
          aria-live="polite"
          aria-label={`Hội thoại ${ui.agentLabel}`}
        >
          {#if runs.length === 0 && !running}
            <!-- Minimal LearnHarness Empty State -->
            <div class="mx-auto flex h-full max-w-[44rem] flex-col items-center justify-center gap-5 px-3 pb-36 text-center @min-[480px]:px-6">
              <div class="flex flex-col items-center gap-2">
                <h4 class="font-title text-[24px] leading-tight text-fg-strong">
                  {ui.agentLabel}
                </h4>
                {#if task?.conversationId}
                  <div class="inline-flex flex-wrap items-center justify-center gap-2 rounded-lg border border-line bg-surface px-3 py-1.5 font-mono text-[11px] text-fg">
                    <span>Đang nối tiếp phiên <strong class="text-fg-strong">{task.conversationId.slice(0, 8)}</strong></span>
                    <span class="text-line" aria-hidden="true">·</span>
                    <button
                      type="button"
                      onclick={() => void startNewChat()}
                      class="text-muted underline-offset-2 hover:text-fg-strong hover:underline"
                    >
                      Đổi sang chat mới
                    </button>
                  </div>
                {:else}
                  <p class="lh-chat-prose max-w-md text-muted">
                    Đoạn chat mới gắn trực tiếp vào <span class="text-fg-strong">{activeTabBadge}</span>. Gõ <code class="lh-inline-code rounded px-1 py-0 font-mono text-[12px]">@</code> để gắn file, <code class="lh-inline-code rounded px-1 py-0 font-mono text-[12px]">⌘V</code> dán ảnh hoặc <code class="lh-inline-code rounded px-1 py-0 font-mono text-[12px]">/</code> dùng slash commands.
                  </p>
                {/if}
              </div>
              {#if task}
                <div class="flex flex-wrap justify-center gap-2">
                  {#each quickPrompts as qp (qp.label)}
                    <button
                      type="button"
                      onclick={() => void sendQuick(qp)}
                      class="rounded-[8px] border border-line bg-surface px-3.5 py-1.5 font-mono text-[11.5px] text-fg transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong"
                    >
                      {qp.label}
                    </button>
                  {/each}
                </div>
                {#if hiddenHistoryCount > 0}
                  <button
                    type="button"
                    onclick={() => (showAllHistory = true)}
                    class="font-mono text-[11px] text-muted transition-colors hover:text-fg-strong"
                  >
                    Đang ẩn {hiddenHistoryCount} lượt trước của Feature · Xem lại lịch sử
                  </button>
                {/if}
              {:else}
                <Button
                  size="sm"
                  variant="primary"
                  icon={MessageSquarePlus}
                  loading={creatingQuickTask}
                  onclick={() => void createQuickChatTask()}
                >
                  Tạo Feature & bắt đầu Chat
                </Button>
              {/if}
            </div>
          {:else}
            <!-- LearnHarness Document-Style Transcript Column (NO chat bubbles, NO outer prose box) -->
            <div class="mx-auto flex w-full max-w-[48rem] flex-col gap-6 px-3 pt-5 pb-44 @min-[480px]:px-6">
              {#if hiddenHistoryCount > 0}
                <div class="flex items-center justify-center">
                  <button
                    type="button"
                    onclick={() => (showAllHistory = true)}
                    class="rounded-md border border-line bg-surface px-3 py-1 font-mono text-[11px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                  >
                    Xem {hiddenHistoryCount} lượt trước đó của Feature
                  </button>
                </div>
              {:else if showAllHistory && sessionStartIdx > 0}
                <div class="flex items-center justify-center">
                  <button
                    type="button"
                    onclick={() => (showAllHistory = false)}
                    class="rounded-md border border-line bg-surface px-3 py-1 font-mono text-[11px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                  >
                    Đang hiển thị toàn bộ lịch sử · Thu gọn về phiên mới
                  </button>
                </div>
              {/if}
              {#each runs as r, idx (r.runId || idx)}
                {@const isLast = idx === runs.length - 1}
                {@const isTurnStreaming = isLast && running}
                {@const answer = assistantBubbleText(r, isLast)}
                {@const thoughts = turnThoughts(r, isLast)}
                {@const calls = turnToolCalls(r, isLast)}
                {@const plan = turnPlanEntries(r, isLast)}
                {@const turnMeta = runMetaText(r)}

                <!-- User Document Band (exact LearnHarness full-width card band with subtle left rail) -->
                <div
                  data-testid="user-message"
                  class={`lh-card-enter w-full border-l-[3px] border-muted/35 bg-surface py-2 pr-4 pl-3.5 ${isLast ? "" : "cv-auto"}`}
                >
                  <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-muted">
                    <span class="font-medium">You</span>
                    <span class="flex flex-wrap items-center gap-2 text-[10.5px] opacity-85">
                      <span>{modeBadgeLabel(r.mode)}</span>
                      {#if r.startedAt}
                        <span>· {formatDateTime(r.startedAt)}</span>
                      {/if}
                      {#if r.checkpoint?.preTree}
                        {#if (r.checkpoint.filesChanged ?? 0) > 0}
                          <span
                            class="rounded-[3px] border border-line bg-bg px-1.5 py-0 text-[9.5px] tabular-nums"
                            title={(r.checkpoint.changedFiles ?? []).join('\n')}
                          >
                            {r.checkpoint.filesChanged}f
                            <span class="text-success">+{r.checkpoint.additions ?? 0}</span>
                            <span class="text-danger">-{r.checkpoint.deletions ?? 0}</span>
                          </span>
                        {/if}
                        <button
                          type="button"
                          disabled={running}
                          onclick={() => (revertRunTarget = r)}
                          title="Revert mã nguồn về đúng thời điểm trước prompt này (có Preview Diff & Undo)"
                          class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-1.5 py-0 text-[10px] text-fg transition-colors hover:border-line-strong hover:bg-surface-2 hover:text-fg-strong disabled:opacity-40"
                        >
                          <RotateCcw size={10} aria-hidden="true" />
                          <span>Revert</span>
                        </button>
                      {/if}
                    </span>
                  </div>
                  <div class="lh-chat-prose whitespace-pre-wrap text-fg-strong" data-selectable>
                    {userBubbleText(r)}
                  </div>
                </div>

                <!-- Assistant Editorial Response (transparent full-bleed prose directly on canvas) -->
                <div class="group/msg flex w-full flex-col gap-3">
                  <!-- 1. Agent's Thinking Row (LearnHarness Reasoning grammar: BrailleSpinner + Shimmer while streaming; quiet mono text + chevron when settled) -->
                  {#if thoughts}
                    <details class="group/think">
                      <summary class="flex cursor-pointer list-none items-center gap-2 font-mono text-[11px] font-medium text-muted select-none transition-colors hover:text-fg-strong">
                        {#if isTurnStreaming && !answer}
                          <BrailleSpinner label="Thinking" />
                          <ShimmerText text="Thinking…" />
                        {:else}
                          <span>Agent’s thinking</span>
                        {/if}
                        <ChevronDown size={13} class="transition-transform group-open/think:rotate-180" />
                      </summary>
                      <div class="mt-2.5 border-l border-line pl-3.5">
                        <ChatMarkdown content={thoughts} compact />
                      </div>
                    </details>
                  {/if}

                  <!-- 2. Structured Tool Calls Disclosure (same whisper-quiet LearnHarness disclosure grammar) -->
                  {#if calls.length > 0}
                    <details class="group/tools" open={isTurnStreaming && !answer}>
                      <summary class="flex cursor-pointer list-none items-center gap-2 font-mono text-[11px] font-medium text-muted select-none transition-colors hover:text-fg-strong">
                        {#if isTurnStreaming && activeTool}
                          <BrailleSpinner label={activeTool} />
                          <ShimmerText text={activeTool} />
                          <span class="text-[10.5px] opacity-75">({calls.length})</span>
                        {:else}
                          <span>Used {calls.length} {calls.length === 1 ? 'tool' : 'tools'}</span>
                        {/if}
                        <ChevronDown size={13} class="transition-transform group-open/tools:rotate-180" />
                      </summary>
                      <div class="mt-2 flex flex-col gap-1.5 border-l border-line pl-3.5">
                        {#each calls as tc (tc.id)}
                          <div class="flex flex-col gap-0.5 py-0.5 font-mono text-[11px]">
                            <div class="flex items-center justify-between gap-2">
                              <span class="flex min-w-0 items-center gap-1.5 text-fg">
                                {#if tc.status === 'completed'}
                                  <CheckCircle2 size={11.5} class="shrink-0 text-success" />
                                {:else if tc.status === 'failed'}
                                  <XCircle size={11.5} class="shrink-0 text-danger" />
                                {:else}
                                  <BrailleSpinner label={tc.title} class="h-2.5" />
                                {/if}
                                <span class="truncate">{tc.title}</span>
                              </span>
                              {#if tc.kind}
                                <span class="shrink-0 text-[10px] text-muted">{tc.kind}</span>
                              {/if}
                            </div>
                            {#if tc.inputPreview}
                              <div class="truncate pl-4 text-[10.5px] text-muted" title={tc.inputPreview}>
                                {tc.inputPreview}
                              </div>
                            {/if}
                            {#if tc.locations && tc.locations.length > 0}
                              <div class="mt-0.5 flex flex-wrap gap-1 pl-4">
                                {#each tc.locations as loc (loc)}
                                  <button
                                    type="button"
                                    onclick={() => openRepoPath(loc)}
                                    title={loc}
                                    class="lh-inline-code rounded px-1.5 py-0 text-[10px] text-muted transition-colors hover:border-line-strong hover:text-fg-strong"
                                  >
                                    {loc.split('/').slice(-2).join('/')}
                                  </button>
                                {/each}
                              </div>
                            {/if}
                            {#if tc.outputPreview}
                              <pre class="lh-code-block mt-1 ml-4 max-h-28 overflow-y-auto px-2.5 py-1.5 text-[10.5px] whitespace-pre-wrap text-muted">{tc.outputPreview}</pre>
                            {/if}
                          </div>
                        {/each}
                      </div>
                    </details>
                  {:else if isTurnStreaming && toolSteps.length > 0}
                    <div class="flex items-center gap-2 font-mono text-[11px] font-medium text-muted">
                      <BrailleSpinner label={activeTool || 'Running tool'} />
                      <ShimmerText text={activeTool || toolSteps[toolSteps.length - 1]} />
                    </div>
                  {/if}

                  <!-- 3. Live Agent Plan Checklist -->
                  {#if plan.length > 0}
                    <div class="border-l border-line pl-3.5 font-mono text-[11.5px]">
                      <div class="mb-1.5 text-[11px] font-medium text-muted">
                        Plan · {plan.filter((p) => p.status === 'completed').length}/{plan.length}
                      </div>
                      <ul class="space-y-1">
                        {#each plan as entry, pi (pi)}
                          <li class="flex items-start gap-2 text-[11.5px]">
                            {#if entry.status === 'completed'}
                              <CheckCircle2 size={12} class="mt-0.5 shrink-0 text-success" />
                            {:else if entry.status === 'in_progress'}
                              <BrailleSpinner label="In progress" class="mt-0.5 h-3" />
                            {:else}
                              <Circle size={11} class="mt-0.5 shrink-0 text-muted" />
                            {/if}
                            <span class={entry.status === 'completed' ? 'text-muted line-through' : 'text-fg'}>
                              {entry.content}
                            </span>
                          </li>
                        {/each}
                      </ul>
                    </div>
                  {/if}

                  <!-- 4. Interactive ACP Permission Approval Card -->
                  {#if isLast && pendingPerm}
                    <div class="lh-card-enter flex flex-col gap-2.5 rounded-xl border border-warning/60 bg-surface p-3.5">
                      <div class="flex items-start gap-2.5">
                        <ShieldAlert size={16} class="mt-0.5 shrink-0 text-warning" />
                        <div class="min-w-0 flex-1">
                          <div class="text-[13px] font-semibold text-fg-strong">
                            Yêu cầu duyệt quyền: {pendingPerm.toolTitle}
                          </div>
                          {#if pendingPerm.inputPreview}
                            <pre class="lh-code-block mt-1.5 overflow-x-auto px-2.5 py-1.5 font-mono text-[11px] whitespace-pre-wrap text-fg">{pendingPerm.inputPreview}</pre>
                          {/if}
                          {#if pendingPerm.locations && pendingPerm.locations.length > 0}
                            <div class="mt-1.5 flex flex-wrap gap-1">
                              {#each pendingPerm.locations as loc (loc)}
                                <span class="lh-inline-code rounded px-1.5 py-0.5 font-mono text-[10.5px] text-muted">
                                  {loc}
                                </span>
                              {/each}
                            </div>
                          {/if}
                        </div>
                      </div>
                      <div class="flex flex-wrap items-center gap-1.5 pl-6">
                        {#each pendingPerm.options as opt (opt.optionId)}
                          <Button
                            size="xs"
                            variant={permOptionVariant(opt)}
                            disabled={answeringPerm}
                            onclick={() => void answerPermission(opt, false, false)}
                          >
                            {permOptionLabel(opt)}
                          </Button>
                        {/each}
                        {#if !pendingPerm.options.some((o) => o.kind === 'allow_always')}
                          {@const allowOnceOpt =
                            pendingPerm.options.find((o) => o.kind === 'allow_once') ??
                            pendingPerm.options.find((o) => !String(o.kind || '').startsWith('reject'))}
                          {#if allowOnceOpt}
                            <Button
                              size="xs"
                              variant="secondary"
                              icon={ShieldCheck}
                              disabled={answeringPerm}
                              onclick={() => void answerPermission(allowOnceOpt, false, true)}
                            >
                              Luôn tự duyệt (Bật Auto)
                            </Button>
                          {/if}
                        {/if}
                        <Button
                          size="xs"
                          variant="ghost"
                          disabled={answeringPerm}
                          onclick={() => void answerPermission(undefined, true, false)}
                        >
                          Hủy
                        </Button>
                      </div>
                    </div>
                  {/if}

                  <!-- 5. Editorial Prose Response (direct on #141414 canvas, zero outer box!) -->
                  {#if answer}
                    <ChatMarkdown content={answer} streaming={isTurnStreaming} />
                  {:else if isTurnStreaming && !thoughts && !pendingPerm}
                    <div class="flex items-center gap-2 py-1 font-mono text-[11.5px] font-medium text-muted">
                      <BrailleSpinner label="Thinking" />
                      <ShimmerText text={activeTool ? activeTool : 'Thinking…'} />
                    </div>
                  {:else if r.error && !isTurnStreaming}
                    <div role="alert" class="rounded-lg border border-danger/45 bg-danger-soft/60 px-3.5 py-2.5 text-[13px] text-danger">
                      {r.error}
                    </div>
                  {:else if !isTurnStreaming && calls.length === 0}
                    <p class="font-mono text-[11.5px] text-muted">(Không có nội dung văn bản trả về)</p>
                  {/if}

                  {#if r.stderr && !isTurnStreaming}
                    {@const isErrRun = r.status === 'error' || r.status === 'failed' || r.status === 'permission-denied'}
                    <details class="mt-1">
                      <summary
                        class={cx(
                          'cursor-pointer font-mono text-[11px] select-none',
                          isErrRun ? 'text-danger' : 'text-muted hover:text-fg-strong',
                        )}
                      >
                        {isErrRun ? 'Xem chi tiết lỗi (stderr)' : 'Nhật ký hệ thống (stderr)'}
                      </summary>
                      <pre class="lh-code-block mt-1.5 overflow-x-auto px-3 py-2 font-mono text-[11px] whitespace-pre-wrap text-muted">{r.stderr}</pre>
                    </details>
                  {/if}

                  <!-- Quiet Hover-Revealed Turn Footer (Copy + Meta) -->
                  {#if answer && !isTurnStreaming}
                    <div class="flex items-center gap-3 pt-0.5 font-mono text-[11px] text-muted/75 opacity-75 transition-opacity group-hover/msg:opacity-100">
                      <button
                        type="button"
                        onclick={() => void copyMessage(answer, r.runId || String(idx))}
                        class="inline-flex items-center gap-1 rounded-[4px] px-1.5 py-0.5 transition-colors hover:bg-surface-2 hover:text-fg-strong"
                      >
                        {#if copiedRunId === (r.runId || String(idx))}
                          <Check size={11.5} class="text-success" />
                          <span class="text-success">Copied</span>
                        {:else}
                          <Copy size={11.5} />
                          <span>Copy</span>
                        {/if}
                      </button>
                      {#if turnMeta}
                        <span>{turnMeta}</span>
                      {/if}
                    </div>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </div>
        {/if}

        <!-- LearnHarness Floating Gradient Bottom Dock Overlay -->
        {#if task}
          <div class="pointer-events-none absolute inset-x-0 bottom-0 z-20">
            <!-- Smooth gradient fade matching LearnHarness h-16 band -->
            <div class="h-14 bg-gradient-to-t from-bg via-bg/85 to-transparent"></div>

            <div class="relative bg-bg pb-3 @min-[480px]:pb-4">
              <div class="relative mx-auto w-full max-w-[46rem] px-2.5 @min-[480px]:px-4">
                <!-- Floating Scroll-to-Bottom Disc anchored right above dock -->
                {#if !stick && (runs.length > 0 || rawText)}
                  <div class="pointer-events-none absolute right-2.5 bottom-full mb-2 flex justify-end @min-[480px]:right-4">
                    <button
                      type="button"
                      onclick={scrollToBottom}
                      aria-label="Cuộn xuống tin mới nhất"
                      class="pointer-events-auto flex size-8 items-center justify-center rounded-full border border-line-strong bg-surface text-fg-strong shadow-md transition-colors hover:bg-surface-2"
                    >
                      <ArrowDown size={14} />
                    </button>
                  </div>
                {/if}

                <!-- Queued Steers (exact LearnHarness quiet right-aligned one-liners above shell) -->
                {#if queuedPrompts.length > 0}
                  <div class="pointer-events-auto mb-1.5 flex flex-col items-end gap-1 pr-3">
                    {#each queuedPrompts as q (q.id)}
                      <div class="flex max-w-full items-center gap-1.5 font-mono text-[11px] text-muted">
                        <span class="shrink-0 text-[10px] opacity-75">Queued:</span>
                        <span class="truncate text-fg">{q.text}</span>
                        <button
                          type="button"
                          onclick={() => removeQueuedPrompt(q.id)}
                          aria-label="Hủy tin nhắn đang xếp hàng"
                          class="shrink-0 text-muted hover:text-danger"
                        >
                          <X size={11} />
                        </button>
                      </div>
                    {/each}
                  </div>
                {/if}

                <!-- @file Mention Autocomplete Popover -->
                {#if mentionOpen && mentionResults.length > 0}
                  <div class="pointer-events-auto mb-2 flex flex-col divide-y divide-line overflow-hidden rounded-xl border border-line-strong bg-surface shadow-lg">
                    <div class="flex items-center justify-between px-3 py-1.5 font-mono text-[10.5px] text-muted">
                      <span>Gắn file trong repo ({mentionQuery ? `@${mentionQuery}` : '@file'}) · ↑↓ Enter</span>
                      <button
                        type="button"
                        onclick={() => (mentionOpen = false)}
                        aria-label="Đóng danh sách gợi ý file"
                        class="hover:text-fg-strong"
                      >
                        <X size={12} />
                      </button>
                    </div>
                    <div class="max-h-44 overflow-y-auto">
                      {#each mentionResults as rel, ri (rel)}
                        <button
                          type="button"
                          onclick={() => insertMentionFile(rel)}
                          class={cx(
                            'flex w-full items-center gap-2 px-3 py-1.5 text-left font-mono text-[11px] transition-colors',
                            ri === mentionIndex ? 'bg-surface-2 text-fg-strong' : 'text-fg hover:bg-surface-2/60',
                          )}
                        >
                          <FileCode2 size={12} class="shrink-0 text-muted" />
                          <span class="truncate">{rel}</span>
                        </button>
                      {/each}
                    </div>
                  </div>
                {/if}

                <!-- Slash Commands Popover -->
                {#if slashMenuOpen && filteredSlashCommands.length > 0}
                  <div class="pointer-events-auto mb-2 flex flex-col divide-y divide-line overflow-hidden rounded-xl border border-line-strong bg-surface shadow-lg">
                    <div class="flex items-center justify-between px-3 py-1.5 font-mono text-[10.5px] text-muted">
                      <span>Slash commands</span>
                      <button
                        type="button"
                        onclick={() => (slashMenuOpen = false)}
                        aria-label="Đóng danh sách slash command"
                        class="hover:text-fg-strong"
                      >
                        <X size={12} />
                      </button>
                    </div>
                    <div class="max-h-40 overflow-y-auto">
                      {#each filteredSlashCommands as cmd (cmd.name)}
                        <button
                          type="button"
                          onclick={() => insertSlashCommand(cmd.name)}
                          class="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left font-mono text-[11.5px] hover:bg-surface-2"
                        >
                          <span class="font-medium text-fg-strong">/{cmd.name}</span>
                          {#if cmd.description}
                            <span class="truncate text-muted">{cmd.description}</span>
                          {/if}
                        </button>
                      {/each}
                    </div>
                  </div>
                {/if}

                <!-- Context Chip from any Kounter Feature -->
                {#if attachedContextLabel}
                  <div class="pointer-events-auto mb-2 flex items-center justify-between gap-2 rounded-lg border border-line bg-surface px-2.5 py-1 font-mono text-[11px] text-muted">
                    <span class="truncate">
                      Ngữ cảnh: <span class="text-fg-strong">{attachedContextLabel}</span>
                    </span>
                    <button
                      type="button"
                      onclick={() => {
                        attachedContextLabel = '';
                        pendingDirectChat = true;
                      }}
                      aria-label="Gỡ ngữ cảnh đang gắn"
                      class="shrink-0 text-muted hover:text-fg-strong"
                    >
                      <X size={11} />
                    </button>
                  </div>
                {/if}

                <!-- Attached Multimodal Images -->
                {#if attachedImages.length > 0}
                  <div class="pointer-events-auto mb-2 flex flex-wrap items-center gap-1.5">
                    {#each attachedImages as img, ii (ii)}
                      <div class="relative flex items-center gap-1.5 rounded-lg border border-line bg-surface p-1 pr-6">
                        {#if img.previewUrl}
                          <img src={img.previewUrl} alt={img.name || 'Ảnh đính kèm'} class="size-7 rounded-[4px] object-cover" />
                        {/if}
                        <span class="max-w-[120px] truncate font-mono text-[10.5px] text-fg">{img.name || 'image.png'}</span>
                        <button
                          type="button"
                          onclick={() => removeAttachedImage(ii)}
                          aria-label="Gỡ ảnh đính kèm"
                          class="absolute top-1 right-1 rounded p-0.5 text-muted hover:bg-danger-soft hover:text-danger"
                        >
                          <X size={10} />
                        </button>
                      </div>
                    {/each}
                  </div>
                {/if}

                <!-- THE LEARNHARNESS COMPOSER SHELL: rounded-2xl border bg-surface shadow-lg, responsive stack below @min-[540px] -->
                <div class="pointer-events-auto overflow-hidden rounded-2xl border border-line bg-surface shadow-lg focus-within:border-line-strong">
                  <form
                    class="flex flex-col gap-1 p-1.5 @min-[540px]:flex-row @min-[540px]:items-end @min-[540px]:gap-1.5"
                    onsubmit={(e) => {
                      e.preventDefault();
                      void submitOrStop();
                    }}
                  >
                    <textarea
                      bind:this={textareaEl}
                      bind:value={followup}
                      onkeydown={onComposerKey}
                      oninput={onComposerInput}
                      onpaste={onComposerPaste}
                      data-autofocus
                      rows="1"
                      spellcheck="false"
                      aria-label={`Nhắn cho ${ui.agentLabel}`}
                      placeholder={running
                        ? 'Gõ để xếp hàng tin kế tiếp, hoặc bấm ■ để dừng…'
                        : `Nhắn cho ${ui.agentLabel} (/ lệnh, @ file, ⌘V ảnh)…`}
                      class="lh-input max-h-48 min-h-9 w-full min-w-0 resize-none overflow-y-hidden bg-transparent px-2.5 py-2 text-fg-strong placeholder:text-muted @min-[540px]:min-h-10 @min-[540px]:flex-1"
                    ></textarea>

                    <!-- Quiet inline @file, attach, slash & submit controls -->
                    <div class="flex items-center justify-between gap-1 @min-[540px]:shrink-0 @min-[540px]:justify-end">
                      <div class="flex items-center gap-0.5 @min-[540px]:gap-1">
                        <button
                          type="button"
                          onclick={triggerMentionButton}
                          title="Gắn file trong repo (@file)"
                          aria-label="Gắn file trong repo"
                          class={cx(
                            'flex size-8 shrink-0 items-center justify-center rounded-[10px] transition-colors @min-[540px]:size-9',
                            mentionOpen
                              ? 'bg-surface-2 text-fg-strong'
                              : 'text-muted hover:bg-surface-2 hover:text-fg-strong',
                          )}
                        >
                          <AtSign size={15} />
                        </button>

                        <button
                          type="button"
                          onclick={pickImages}
                          title="Đính kèm ảnh (ACP multimodal)"
                          aria-label="Đính kèm ảnh"
                          class="flex size-8 shrink-0 items-center justify-center rounded-[10px] text-muted transition-colors hover:bg-surface-2 hover:text-fg-strong @min-[540px]:size-9"
                        >
                          <ImagePlus size={16} />
                        </button>

                        <button
                          type="button"
                          onclick={() => (slashMenuOpen = !slashMenuOpen)}
                          title="Chèn Slash Command"
                          aria-label="Chèn Slash Command"
                          class={cx(
                            'flex size-8 shrink-0 items-center justify-center rounded-[10px] font-mono text-[14px] font-medium transition-colors @min-[540px]:size-9',
                            slashMenuOpen
                              ? 'bg-surface-2 text-fg-strong'
                              : 'text-muted hover:bg-surface-2 hover:text-fg-strong',
                          )}
                        >
                          /
                        </button>
                      </div>

                      <!-- LearnHarness Concentric rounded-[10px] Send (↵) / Stop (■) Button -->
                      <button
                        type="submit"
                        aria-label={running && !canSend ? 'Dừng' : 'Gửi'}
                        disabled={!running && !canSend}
                        class={cx(
                          'flex size-8 shrink-0 items-center justify-center rounded-[10px] transition-colors @min-[540px]:size-10',
                          running && !canSend
                            ? 'bg-surface-2 text-fg-strong hover:bg-surface-3'
                            : 'bg-fg-strong text-bg hover:opacity-90 disabled:opacity-35',
                        )}
                      >
                        {#if running && !canSend}
                          <Square size={14} />
                        {:else}
                          <CornerDownLeft size={16} />
                        {/if}
                      </button>
                    </div>
                  </form>
                </div>

                <!-- LearnHarness Below-Composer Quiet StatsBar (Left: Context & Quota Popover · Right: Mode + Model + Effort) -->
                <div class="pointer-events-auto relative flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5 px-1.5 pt-1.5 font-mono text-[11px] text-muted @min-[480px]:px-3 @min-[480px]:pt-2">
                  <!-- Left: Clickable Session Stats & Quota Trigger -->
                  <div class="relative">
                    <button
                      type="button"
                      onclick={() => (statsOpen = !statsOpen)}
                      aria-expanded={statsOpen}
                      class="flex items-center gap-1.5 tabular-nums transition-colors hover:text-fg-strong"
                    >
                      <span>{contextUsageLabel || (isAcpActive ? `ACP${agyCaps?.version ? ` v${agyCaps.version}` : ''}` : 'CLI')}</span>
                      {#if contextUsageLabel && isAcpActive}
                        <span aria-hidden="true">·</span>
                        <span>ACP</span>
                      {/if}
                      {#if tierLabel}
                        <span aria-hidden="true">·</span>
                        <span class="hidden sm:inline">{tierLabel}</span>
                      {/if}
                    </button>

                    {#if statsOpen}
                      <div class="absolute bottom-full left-0 z-30 mb-2 w-72 max-w-[calc(100cqi-1.5rem)] rounded-xl border border-line bg-surface p-3.5 text-[11px] shadow-xl">
                        <div class="mb-2 flex items-center justify-between font-mono text-[11px] font-medium text-muted">
                          <span>Session & Quota</span>
                          <button
                            type="button"
                            onclick={() => (statsOpen = false)}
                            aria-label="Đóng bảng thông số phiên"
                            class="text-muted hover:text-fg-strong"
                          >
                            <X size={12} />
                          </button>
                        </div>

                        <div class="flex flex-col gap-1.5 text-muted">
                          <div class="flex justify-between gap-2">
                            <span>Transport</span>
                            <span class="text-fg-strong">{isAcpActive ? `agy acp v${agyCaps?.version || '1'}` : 'Headless CLI'}</span>
                          </div>
                          {#if contextUsageLabel}
                            <div class="flex justify-between gap-2">
                              <span>Context window</span>
                              <span class="tabular-nums text-fg-strong">{contextUsageLabel}</span>
                            </div>
                          {/if}
                          {#if tierLabel}
                            <div class="flex justify-between gap-2">
                              <span>Tier</span>
                              <span class="text-fg-strong">{tierLabel}</span>
                            </div>
                          {/if}
                          <div class="flex justify-between gap-2">
                            <span>Turns</span>
                            <span class="tabular-nums text-fg-strong">{runs.length}</span>
                          </div>
                        </div>

                        {#if (agyCaps?.quota?.length ?? 0) > 0}
                          <div class="mt-2.5 flex flex-col gap-2 border-t border-line pt-2.5">
                            <span class="text-[10.5px] text-muted">Quota tài khoản Antigravity</span>
                            {#each agyCaps?.quota ?? [] as q (`${q.group}-${q.window}`)}
                              <div class="flex flex-col gap-1">
                                <div class="flex items-center justify-between gap-2 text-[10.5px]">
                                  <span class="truncate text-fg">{q.group} ({q.windowLabel})</span>
                                  <span class="shrink-0 tabular-nums text-fg-strong">{q.remainingPct}%</span>
                                </div>
                                <div class="h-1 w-full overflow-hidden rounded-full bg-bg">
                                  <div
                                    class={cx('h-full rounded-full', quotaBarColor(q.remainingPct))}
                                    style={`width: ${Math.max(0, Math.min(100, q.remainingPct))}%;`}
                                  ></div>
                                </div>
                              </div>
                            {/each}
                          </div>
                        {/if}
                      </div>
                    {/if}
                  </div>

                  <!-- Right: Quiet Mode Switch + Model & Effort Pickers -->
                  <div class="flex flex-wrap items-center gap-2">
                    <div class="inline-flex items-center gap-0.5" role="group" aria-label="Chế độ thực thi">
                      {#each MODE_PILLS as mp (mp.id)}
                        <button
                          type="button"
                          title={mp.title}
                          onclick={() => void selectComposerMode(mp.id)}
                          class={cx(
                            'rounded-[4px] px-1.5 py-0.5 text-[11px] transition-colors',
                            composerMode === mp.id
                              ? 'bg-surface-2 font-medium text-fg-strong'
                              : 'text-muted hover:text-fg-strong',
                          )}
                        >
                          {mp.label}
                        </button>
                      {/each}
                    </div>

                    <span class="hidden text-line @min-[440px]:inline" aria-hidden="true">|</span>

                    {#if modelOptions.length > 1}
                      <Select
                        inputSize="xs"
                        class="min-w-0 max-w-[120px] border-transparent bg-transparent hover:border-line @min-[480px]:max-w-[165px]"
                        minMenuWidth={210}
                        ariaLabel="Chọn Model Antigravity"
                        options={modelOptions}
                        value={task.model || ''}
                        onvaluechange={(val) => void changeModel(val)}
                      />
                    {/if}

                    <Select
                      inputSize="xs"
                      class="w-[68px] border-transparent bg-transparent hover:border-line @min-[480px]:w-[74px]"
                      minMenuWidth={96}
                      ariaLabel="Chọn mức suy luận"
                      options={EFFORT_SELECT_OPTIONS}
                      value={task.effort === 'max' ? 'xhigh' : (task.effort || 'high')}
                      onvaluechange={(val) => void changeEffort(val)}
                    />
                  </div>
                </div>
              </div>
            </div>
          </div>
        {/if}
      </div>

      {#if task}
        <CheckpointRevertDialog
          open={revertRunTarget !== null}
          taskId={task.id}
          run={revertRunTarget}
          promptPreview={revertRunTarget ? userBubbleText(revertRunTarget) : ''}
          onClose={() => (revertRunTarget = null)}
          onReverted={({ rewindChat, promptText, canUndo }) => {
            canUndoRevert = canUndo;
            diffRefreshTick += 1;
            scheduleBadgeRefresh();
            if (rewindChat) {
              followup = promptText;
              void tick().then(() => {
                resizeComposer();
                textareaEl?.focus();
              });
            }
          }}
        />
      {/if}
{/snippet}
