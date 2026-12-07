<script lang="ts">
  import {
    AlertTriangle,
    ArrowLeft,
    ArrowRight,
    Check,
    CheckCircle2,
    CodeXml,
    Copy,
    Download,
    Folder,
    FolderGit2,
    Image as ImageIcon,
    LayoutGrid,
    List,
    Monitor,
    RefreshCw,
    RotateCcw,
    Save,
    Search,
    SlidersHorizontal,
    Trash2,
    Wand,
  } from '@lucide/svelte';
  import { api, fetchTaskText, taskFileUrl } from '../api';
  import { copyText } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type {
    ExportedAssetRecord,
    InspectAssetsResponse,
    InspectedAssetItem,
    RepoSvgItem,
    RepoSvgsResponse,
    Task,
  } from '../types';
  import { cx, errMessage, formatKb } from '../utils';
  import Button from './ui/Button.svelte';
  import CodeViewer from './ui/CodeViewer.svelte';
  import ErrorBanner from './ui/ErrorBanner.svelte';
  import Input from './ui/Input.svelte';
  import Select, { type SelectOption } from './ui/Select.svelte';

  interface Props {
    task: Task;
    onback?: () => void;
    onnext?: () => void;
  }

  let { task, onback, onnext }: Props = $props();

  type SourceTab = 'figma' | 'repo';
  type ViewMode = 'grid' | 'list';
  type PreviewBg = 'auto' | 'light' | 'dark' | 'checker';
  type FigmaFilter = 'valid' | 'new' | 'repo-dup' | 'multi-frame' | 'html-css' | 'issue';
  type RepoFilter = 'all' | 'dup';

  let sourceTab = $state<SourceTab>('figma');
  let viewMode = $state<ViewMode>('grid');
  let previewBg = $state<PreviewBg>('auto');

  // Figma mode state
  let loading = $state(false);
  let exporting = $state(false);
  let inspectError = $state<string | null>(null);
  let inspection = $state<InspectAssetsResponse | null>(null);
  let figmaFilter = $state<FigmaFilter>('valid');
  let screenFilter = $state<string>('__all__');
  let searchQuery = $state('');
  let selectedSha = $state<string | null>(null);
  let showSvgCode = $state(false);
  let svgCodeText = $state('');
  let svgCodeLoading = $state(false);
  let showExportConfig = $state(false);

  // Export settings
  let iconDir = $state('src/assets/icon');
  let imageDir = $state('src/assets/images');
  let useFeatureFolder = $state(false);
  let featureSlug = $state('');
  let addPrefix = $state(true);
  let reuseRepoAssets = $state(true);
  let currentColor = $state(false);
  let skippedHashes = $state<Record<string, boolean>>({});
  let renameMap = $state<Record<string, string>>({});
  let lastSaved = $state<ExportedAssetRecord[]>([]);
  let initializedTaskId = $state('');

  // Repo mode state
  let repoLoading = $state(false);
  let repoError = $state<string | null>(null);
  let repoData = $state<RepoSvgsResponse | null>(null);
  let repoFilter = $state<RepoFilter>('all');
  let repoDirFilter = $state<string>('__all__');
  let repoSearch = $state('');
  let selectedRepoPath = $state<string | null>(null);
  let repoRenameDraft = $state('');
  let repoRenaming = $state(false);
  let repoDeleting = $state(false);
  let showRepoCode = $state(false);

  const hasRepoPath = $derived(Boolean((task.repoPath || ui.appInfo.defaultRepoPath)?.trim()));

  function draftStorageKey(tid: string): string {
    return `kounter:svg-draft:${tid}`;
  }

  function loadLocalDraft(tid: string): void {
    try {
      const raw = localStorage.getItem(draftStorageKey(tid));
      if (!raw) {
        renameMap = {};
        skippedHashes = {};
        return;
      }
      const parsed = JSON.parse(raw) as {
        renameMap?: Record<string, string>;
        skippedHashes?: Record<string, boolean>;
      };
      renameMap = parsed.renameMap ?? {};
      skippedHashes = parsed.skippedHashes ?? {};
    } catch {
      renameMap = {};
      skippedHashes = {};
    }
  }

  function persistLocalDraft(): void {
    if (!task.id) return;
    try {
      localStorage.setItem(
        draftStorageKey(task.id),
        JSON.stringify({ renameMap, skippedHashes }),
      );
    } catch {
      // ignore quota errors
    }
  }

  function slugifySegment(raw: string): string {
    return raw
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/đ/gi, 'd')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
  }

  function slugifySnake(raw: string): string {
    return raw
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/đ/gi, 'd')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '_')
      .replace(/^_+|_+$/g, '');
  }

  function inferFeatureSlugFromTask(t: Task): { slug: string; highConfidence: boolean } {
    const targetDir = (t.targetFeatureDir ?? '').trim().replace(/\\/g, '/').replace(/\/+$/, '');
    if (targetDir) {
      const leaf = targetDir.split('/').filter(Boolean).pop() ?? '';
      const cleaned = slugifySegment(leaf);
      if (cleaned && cleaned !== 'features' && cleaned !== 'app' && cleaned !== 'src') {
        return { slug: cleaned, highConfidence: true };
      }
    }
    const title = (t.title ?? '').trim();
    const lowTitle = title.toLowerCase();
    if (
      title &&
      !lowTitle.includes('team library') &&
      !lowTitle.includes('untitled') &&
      !lowTitle.includes('draft')
    ) {
      const cleaned = slugifySegment(title);
      if (cleaned.length >= 2 && cleaned.length <= 42) {
        return { slug: cleaned, highConfidence: false };
      }
    }
    return { slug: '', highConfidence: false };
  }

  function joinSubdir(base: string, sub: string): string {
    const b = base.replace(/\/+$/, '');
    const s = sub.trim().replace(/^\/+|\/+$/g, '');
    return s ? `${b}/${s}` : b;
  }

  const baseIconDir = $derived(
    (inspection?.detectedDirs?.iconDir ?? 'src/assets/icon').replace(/\/+$/, ''),
  );
  const baseImageDir = $derived(
    (inspection?.detectedDirs?.imageDir ?? 'src/assets/images').replace(/\/+$/, ''),
  );
  const iconSubdirs = $derived(inspection?.detectedDirs?.iconSubdirs ?? []);
  const imageSubdirs = $derived(inspection?.detectedDirs?.imageSubdirs ?? []);

  const iconSubdirOptions = $derived<SelectOption[]>([
    { value: '', label: `/ (${baseIconDir})` },
    ...iconSubdirs.map((s) => ({ value: s, label: `${s}/` })),
  ]);
  const imageSubdirOptions = $derived<SelectOption[]>([
    { value: '', label: `/ (${baseImageDir})` },
    ...imageSubdirs.map((s) => ({ value: s, label: `${s}/` })),
  ]);

  function currentSubdirOf(fullDir: string, baseDir: string): string {
    const cleanFull = fullDir.replace(/\/+$/, '');
    if (cleanFull === baseDir) return '';
    if (cleanFull.startsWith(`${baseDir}/`)) return cleanFull.slice(baseDir.length + 1);
    return '';
  }

  function applyFeatureFolderMode(enabled: boolean, slugValue: string): void {
    useFeatureFolder = enabled;
    const clean = slugifySegment(slugValue);
    if (enabled && clean) {
      iconDir = joinSubdir(baseIconDir, clean);
      imageDir = joinSubdir(baseImageDir, clean);
    } else if (!enabled) {
      iconDir = baseIconDir;
      imageDir = baseImageDir;
    }
  }

  function itemGroups(it: InspectedAssetItem): string[] {
    if (it.screenGroups && it.screenGroups.length > 0) return it.screenGroups;
    return it.screenNames ?? [];
  }

  function extOf(fileName: string): string {
    const dot = fileName.lastIndexOf('.');
    return dot > 0 ? fileName.slice(dot) : '.svg';
  }

  function effectiveName(it: InspectedAssetItem): string {
    const custom = (renameMap[it.sha256] ?? '').trim();
    if (!custom) return it.fileName;
    const ext = extOf(it.fileName);
    if (!custom.toLowerCase().endsWith(ext.toLowerCase())) {
      return `${custom}${ext}`;
    }
    return custom;
  }

  function targetDirFor(it: InspectedAssetItem): string {
    return (it.category === 'icon' ? iconDir : imageDir).trim().replace(/\/+$/, '');
  }

  function targetRelPathFor(it: InspectedAssetItem): string {
    if (it.reusedRepoRelPath && reuseRepoAssets) return it.reusedRepoRelPath;
    return `${targetDirFor(it)}/${effectiveName(it)}`;
  }

  const items = $derived<InspectedAssetItem[]>(inspection?.items ?? []);

  function isItemSkipped(it: InspectedAssetItem): boolean {
    if (Object.prototype.hasOwnProperty.call(skippedHashes, it.sha256)) {
      return Boolean(skippedHashes[it.sha256]);
    }
    return Boolean(it.suggestedHtmlCss);
  }

  function htmlCssShortTag(kind: string | null | undefined): string {
    if (kind === 'css-divider') return 'CSS Divider';
    if (kind === 'chart-line') return 'Biểu đồ';
    if (kind === 'css-dot') return 'CSS Dot';
    if (kind === 'css-caret') return 'CSS Mũi tên';
    if (kind === 'css-box') return 'CSS Box';
    if (kind === 'html-text') return 'HTML Text';
    return 'HTML/CSS';
  }

  // Track already-exported SHA-256 hashes from task.screens[].exportedAssets
  const exportedShaSet = $derived.by<Set<string>>(() => {
    const set = new Set<string>();
    for (const s of task.screens ?? []) {
      for (const ex of s.exportedAssets ?? []) {
        if (ex.sha256) set.add(ex.sha256);
      }
    }
    return set;
  });

  // Real-time duplicate-name collision map across active Figma items (different SHA-256, same target dir + filename)
  const batchCollisionSet = $derived.by<Set<string>>(() => {
    const byTarget = new Map<string, string[]>();
    for (const it of items) {
      if (isItemSkipped(it)) continue;
      if (it.reusedRepoRelPath && reuseRepoAssets) continue;
      const key = `${targetDirFor(it).toLowerCase()}::${effectiveName(it).toLowerCase()}`;
      const list = byTarget.get(key) ?? [];
      list.push(it.sha256);
      byTarget.set(key, list);
    }
    const collided = new Set<string>();
    for (const list of byTarget.values()) {
      if (list.length > 1) {
        for (const sha of list) collided.add(sha);
      }
    }
    return collided;
  });

  // Real-time filename collision against DIFFERENT-content files already in target Repo folder
  const repoNameConflictMap = $derived.by<Map<string, string>>(() => {
    const existing = inspection?.existingRepoFiles ?? [];
    const lookup = new Map<string, { relPath: string; sha256: string }>();
    for (const ef of existing) {
      lookup.set(`${ef.dir.toLowerCase()}::${ef.fileName.toLowerCase()}`, {
        relPath: ef.relPath,
        sha256: ef.sha256,
      });
    }
    const conflicts = new Map<string, string>();
    for (const it of items) {
      if (isItemSkipped(it)) continue;
      if (it.reusedRepoRelPath && reuseRepoAssets) continue;
      const key = `${targetDirFor(it).toLowerCase()}::${effectiveName(it).toLowerCase()}`;
      const hit = lookup.get(key);
      if (hit && hit.sha256 !== it.sha256) {
        conflicts.set(it.sha256, hit.relPath);
      }
    }
    return conflicts;
  });

  function hasItemIssue(it: InspectedAssetItem): boolean {
    return (
      batchCollisionSet.has(it.sha256) ||
      repoNameConflictMap.has(it.sha256) ||
      it.warnings.length > 0
    );
  }

  const validItems = $derived(items.filter((it) => !it.suggestedHtmlCss));
  const htmlCssItems = $derived(items.filter((it) => Boolean(it.suggestedHtmlCss)));
  const colorDupGroupsCount = $derived(inspection?.colorDuplicateGroupsCount ?? 0);
  const hasCustomOverrides = $derived(
    Object.keys(renameMap).length > 0 || Object.keys(skippedHashes).length > 0,
  );
  const selectedItems = $derived(items.filter((it) => !isItemSkipped(it)));
  const reusedCount = $derived(
    validItems.filter((it) => Boolean(it.reusedRepoRelPath && reuseRepoAssets)).length,
  );
  const newWriteCount = $derived(
    validItems.filter((it) => !(it.reusedRepoRelPath && reuseRepoAssets)).length,
  );
  const multiFrameCount = $derived(validItems.filter((it) => it.occurrences > 1).length);
  const issueCount = $derived(validItems.filter((it) => hasItemIssue(it)).length);

  const screenOptions = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const it of items) {
      for (const g of itemGroups(it)) {
        counts.set(g, (counts.get(g) ?? 0) + 1);
      }
    }
    return [...counts.entries()].map(([name, count]) => ({ name, count }));
  });

  const sharedAcrossScreensCount = $derived(
    items.filter((it) => itemGroups(it).length > 1).length,
  );

  const screenFilterSelectOptions = $derived<SelectOption[]>([
    { value: '__all__', label: `Tất cả màn hình (${items.length})` },
    ...(sharedAcrossScreensCount > 0
      ? [{ value: '__shared__', label: `Dùng chung ≥ 2 màn (${sharedAcrossScreensCount})` }]
      : []),
    ...screenOptions.map((o) => ({ value: o.name, label: `${o.name} (${o.count})` })),
  ]);

  const visibleFigmaItems = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    return items.filter((it) => {
      const groups = itemGroups(it);
      if (screenFilter === '__shared__' && groups.length < 2) return false;
      if (screenFilter !== '__all__' && screenFilter !== '__shared__' && !groups.includes(screenFilter)) {
        return false;
      }
      if (figmaFilter === 'html-css') {
        if (!it.suggestedHtmlCss) return false;
      } else {
        if (it.suggestedHtmlCss) return false;
        if (figmaFilter === 'new' && Boolean(it.reusedRepoRelPath && reuseRepoAssets)) return false;
        if (figmaFilter === 'repo-dup' && !(it.reusedRepoRelPath && reuseRepoAssets)) return false;
        if (figmaFilter === 'multi-frame' && it.occurrences <= 1) return false;
        if (figmaFilter === 'issue' && !hasItemIssue(it)) return false;
      }
      if (q) {
        const eff = effectiveName(it).toLowerCase();
        const orig = it.fileName.toLowerCase();
        const rp = (it.reusedRepoRelPath ?? '').toLowerCase();
        const inGroups = groups.some((g) => g.toLowerCase().includes(q));
        if (!eff.includes(q) && !orig.includes(q) && !rp.includes(q) && !inGroups) return false;
      }
      return true;
    });
  });

  const selectedFigmaItem = $derived<InspectedAssetItem | null>(
    selectedSha
      ? (visibleFigmaItems.find((it) => it.sha256 === selectedSha) ?? visibleFigmaItems[0] ?? null)
      : (visibleFigmaItems[0] ?? null),
  );

  // Repo tab derived values
  const repoItems = $derived<RepoSvgItem[]>(repoData?.items ?? []);
  const repoDirOptions = $derived<SelectOption[]>([
    { value: '__all__', label: `Tất cả thư mục (${repoItems.length})` },
    ...(repoData?.dirs ?? []).map((d) => ({
      value: d,
      label: d,
      hint: `${repoItems.filter((it) => it.dir === d).length}`,
    })),
  ]);

  const visibleRepoItems = $derived.by(() => {
    const q = repoSearch.trim().toLowerCase();
    return repoItems.filter((it) => {
      if (repoFilter === 'dup' && it.duplicatePaths.length === 0) return false;
      if (repoDirFilter !== '__all__' && it.dir !== repoDirFilter) return false;
      if (q) {
        if (!it.fileName.toLowerCase().includes(q) && !it.relPath.toLowerCase().includes(q)) return false;
      }
      return true;
    });
  });

  const selectedRepoItem = $derived<RepoSvgItem | null>(
    selectedRepoPath
      ? (repoItems.find((it) => it.relPath === selectedRepoPath) ?? visibleRepoItems[0] ?? null)
      : (visibleRepoItems[0] ?? null),
  );

  // Keep repo rename draft in sync with selected repo SVG
  $effect(() => {
    repoRenameDraft = selectedRepoItem?.fileName ?? '';
    showRepoCode = false;
  });

  // Load SVG source lazily when user toggles "Xem mã <svg>" on a Figma SVG
  $effect(() => {
    if (!showSvgCode || !selectedFigmaItem || !selectedFigmaItem.isSvg) {
      svgCodeText = '';
      return;
    }
    const target = selectedFigmaItem;
    let cancelled = false;
    svgCodeLoading = true;
    fetchTaskText(task.id, `screens/${target.sampleScreenId}/assets/${target.sampleFileName}`)
      .then((txt) => {
        if (!cancelled) svgCodeText = txt;
      })
      .catch(() => {
        if (!cancelled) svgCodeText = '// Không đọc được mã nguồn SVG.';
      })
      .finally(() => {
        if (!cancelled) svgCodeLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  async function runInspect(): Promise<void> {
    if (!task.id) return;
    loading = true;
    inspectError = null;
    try {
      const res = await api<InspectAssetsResponse>(`/api/tasks/${task.id}/inspect-assets`, {
        method: 'POST',
        body: {
          screenId: 'all',
          iconDir: iconDir.trim(),
          imageDir: imageDir.trim(),
          addPrefix,
          currentColor,
        },
      });
      inspection = res;
      const detIcon = (res.detectedDirs?.iconDir ?? 'src/assets/icon').replace(/\/+$/, '');
      const detImg = (res.detectedDirs?.imageDir ?? 'src/assets/images').replace(/\/+$/, '');
      if (initializedTaskId !== task.id) {
        initializedTaskId = task.id;
        loadLocalDraft(task.id);
        const inferred = inferFeatureSlugFromTask(task);
        featureSlug = inferred.slug;
        const matchedExisting =
          Boolean(inferred.slug) &&
          ((res.detectedDirs?.iconSubdirs ?? []).includes(inferred.slug) ||
            (res.detectedDirs?.imageSubdirs ?? []).includes(inferred.slug));
        if (inferred.slug && (inferred.highConfidence || matchedExisting)) {
          useFeatureFolder = true;
          iconDir = joinSubdir(detIcon, inferred.slug);
          imageDir = joinSubdir(detImg, inferred.slug);
        } else {
          useFeatureFolder = false;
          iconDir = detIcon;
          imageDir = detImg;
        }
        const dirChanged =
          iconDir.trim() !== detIcon ||
          imageDir.trim() !== detImg;
        if (dirChanged) {
          const refreshed = await api<InspectAssetsResponse>(`/api/tasks/${task.id}/inspect-assets`, {
            method: 'POST',
            body: {
              screenId: 'all',
              iconDir: iconDir.trim(),
              imageDir: imageDir.trim(),
              addPrefix,
              currentColor,
            },
          });
          inspection = refreshed;
        }
      }
      const allItems = res.items ?? [];
      const firstValid = allItems.find((it) => !it.suggestedHtmlCss);
      if (!firstValid && allItems.length > 0 && figmaFilter === 'valid') {
        figmaFilter = 'html-css';
      }
      if (!selectedSha && allItems.length > 0) {
        selectedSha = (firstValid ?? allItems[0]).sha256;
      }
    } catch (err) {
      inspectError = errMessage(err);
      inspection = null;
    } finally {
      loading = false;
    }
  }

  async function loadRepoSvgs(): Promise<void> {
    if (!task.id || !hasRepoPath) return;
    repoLoading = true;
    repoError = null;
    try {
      repoData = await api<RepoSvgsResponse>(`/api/tasks/${task.id}/repo-svgs`, { method: 'POST' });
      if (!selectedRepoPath && (repoData.items?.length ?? 0) > 0) {
        selectedRepoPath = repoData.items[0].relPath;
      }
    } catch (err) {
      repoError = errMessage(err);
      repoData = null;
    } finally {
      repoLoading = false;
    }
  }

  $effect(() => {
    if (task.id && initializedTaskId !== task.id) {
      lastSaved = [];
      selectedSha = null;
      selectedRepoPath = null;
      repoData = null;
      void runInspect();
    }
  });

  function switchSourceTab(next: SourceTab): void {
    sourceTab = next;
    if (next === 'repo' && !repoData && hasRepoPath && !repoLoading) {
      void loadRepoSvgs();
    }
  }

  function toggleSkip(it: InspectedAssetItem): void {
    const currentlySkipped = isItemSkipped(it);
    skippedHashes = { ...skippedHashes, [it.sha256]: !currentlySkipped };
    persistLocalDraft();
  }

  function resetAllOverrides(): void {
    renameMap = {};
    skippedHashes = {};
    persistLocalDraft();
    toasts.success('Đã đặt lại tên gốc và danh sách lọc mặc định.', { category: 'figma' });
  }

  function enableCurrentColorDedup(): void {
    if (currentColor) return;
    currentColor = true;
    void runInspect();
  }

  function setRename(sha: string, value: string): void {
    renameMap = { ...renameMap, [sha]: value };
    persistLocalDraft();
  }

  function resetOneRename(sha: string): void {
    const next = { ...renameMap };
    delete next[sha];
    renameMap = next;
    persistLocalDraft();
  }

  function normalizeAllNames(): void {
    const next = { ...renameMap };
    let changed = 0;
    for (const it of items) {
      if (it.reusedRepoRelPath && reuseRepoAssets) continue;
      const cur = effectiveName(it);
      const ext = extOf(it.fileName);
      const stemRaw = cur.toLowerCase().endsWith(ext.toLowerCase())
        ? cur.slice(0, cur.length - ext.length)
        : cur;
      let clean = slugifySnake(stemRaw);
      if (!clean) clean = it.category === 'icon' ? 'icon' : 'image';
      if (addPrefix) {
        if (it.category === 'icon' && !clean.startsWith('ic_')) clean = `ic_${clean}`;
        if (it.category !== 'icon' && !clean.startsWith('img_')) clean = `img_${clean}`;
      }
      const nextName = `${clean}${ext}`;
      if (nextName !== cur) {
        next[it.sha256] = nextName;
        changed++;
      }
    }
    renameMap = next;
    persistLocalDraft();
    toasts.success(
      changed > 0 ? `Đã chuẩn hoá tên ${changed} file SVG/Asset.` : 'Tất cả tên file đã đúng chuẩn.',
      { category: 'figma' },
    );
  }

  function autoResolveCollisions(): void {
    const used = new Set<string>();
    for (const ef of inspection?.existingRepoFiles ?? []) {
      used.add(`${ef.dir.toLowerCase()}::${ef.fileName.toLowerCase()}`);
    }
    const next = { ...renameMap };
    let fixed = 0;
    for (const it of items) {
      if (isItemSkipped(it)) continue;
      if (it.reusedRepoRelPath && reuseRepoAssets) continue;
      const dir = targetDirFor(it).toLowerCase();
      let name = effectiveName(it);
      const ext = extOf(it.fileName);
      const stem = name.toLowerCase().endsWith(ext.toLowerCase())
        ? name.slice(0, name.length - ext.length)
        : name;

      // Allow keeping name if the only match on repo has the exact same SHA-256
      const repoSameHash = (inspection?.existingRepoFiles ?? []).some(
        (ef) =>
          ef.dir.toLowerCase() === dir &&
          ef.fileName.toLowerCase() === name.toLowerCase() &&
          ef.sha256 === it.sha256,
      );
      let key = `${dir}::${name.toLowerCase()}`;
      if (used.has(key) && !repoSameHash) {
        let n = 2;
        while (used.has(`${dir}::${stem}_${n}${ext}`.toLowerCase())) {
          n++;
        }
        name = `${stem}_${n}${ext}`;
        next[it.sha256] = name;
        key = `${dir}::${name.toLowerCase()}`;
        fixed++;
      }
      used.add(key);
    }
    renameMap = next;
    persistLocalDraft();
    toasts.success(fixed > 0 ? `Đã tự xử lý trùng tên cho ${fixed} file.` : 'Không còn file nào bị trùng tên.', {
      category: 'figma',
    });
  }

  async function runExport(): Promise<void> {
    if (exporting || selectedItems.length === 0) return;
    if (batchCollisionSet.size > 0) {
      toasts.error('Có file bị trùng tên trong danh sách xuất. Hãy đổi tên hoặc bấm "Tự sửa trùng tên".', {
        category: 'figma',
        title: 'Trùng tên SVG',
      });
      return;
    }
    let overwriteExisting = false;
    if (repoNameConflictMap.size > 0) {
      const sampleList = Array.from(repoNameConflictMap.values()).slice(0, 4).join(', ');
      const ok = await ui.confirm({
        title: `Ghi đè ${repoNameConflictMap.size} file có sẵn?`,
        message: `Thư mục đích đã có file khác nội dung cùng tên (${sampleList}${repoNameConflictMap.size > 4 ? ', …' : ''}). Chọn Xác nhận để ghi đè, hoặc Hủy để đổi tên.`,
        confirmLabel: 'Ghi đè',
        danger: true,
      });
      if (!ok) return;
      overwriteExisting = true;
    }
    exporting = true;
    try {
      const skipList = items.filter((it) => isItemSkipped(it)).map((it) => it.sha256);
      const cleanRenames: Record<string, string> = {};
      for (const it of selectedItems) {
        const custom = (renameMap[it.sha256] ?? '').trim();
        if (custom) cleanRenames[it.sha256] = effectiveName(it);
      }
      const res = await api<{
        ok: boolean;
        writtenCount: number;
        dedupedCount: number;
        reusedRepoCount: number;
        saved: ExportedAssetRecord[];
        task?: Task;
      }>(`/api/tasks/${task.id}/export-screen-assets`, {
        method: 'POST',
        body: {
          screenId: 'all',
          iconDir: iconDir.trim(),
          imageDir: imageDir.trim(),
          addPrefix,
          reuseRepoAssets,
          overwriteExisting,
          currentColor,
          skipHashes: skipList,
          renameMap: cleanRenames,
        },
      });
      if (res.task) tasks.upsert(res.task);
      lastSaved = res.saved ?? [];
      const parts = [
        `ghi mới ${res.writtenCount}`,
        res.dedupedCount > 0 ? `gộp trùng ${res.dedupedCount} bản lặp` : '',
        res.reusedRepoCount > 0 ? `tái sử dụng ${res.reusedRepoCount} file Repo` : '',
      ].filter(Boolean);
      toasts.success(`Đã xuất SVG/Assets: ${parts.join(' · ')}`, {
        category: 'figma',
        title: 'Quản lý SVG',
      });
      await runInspect();
      if (repoData) void loadRepoSvgs();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Xuất SVG vào Repo' });
    } finally {
      exporting = false;
    }
  }

  async function renameSelectedRepoSvg(): Promise<void> {
    if (!selectedRepoItem || repoRenaming) return;
    const nextName = repoRenameDraft.trim();
    if (!nextName || nextName === selectedRepoItem.fileName) return;
    repoRenaming = true;
    try {
      const res = await api<{ ok: boolean; newRelPath: string; fileName: string }>(
        `/api/tasks/${task.id}/repo-svg-rename`,
        {
          method: 'POST',
          body: { relPath: selectedRepoItem.relPath, newFileName: nextName },
        },
      );
      selectedRepoPath = res.newRelPath;
      toasts.success(`Đã đổi tên thành ${res.fileName}`, { category: 'figma' });
      await loadRepoSvgs();
      void runInspect();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Đổi tên SVG trong Repo' });
    } finally {
      repoRenaming = false;
    }
  }

  async function deleteSelectedRepoSvg(): Promise<void> {
    if (!selectedRepoItem || repoDeleting) return;
    const target = selectedRepoItem;
    const ok = await ui.confirm({
      title: `Xoá file "${target.fileName}"?`,
      message: `File ${target.relPath} sẽ bị xoá khỏi ổ đĩa. Hãy đảm bảo code không còn import đường dẫn này.`,
      confirmLabel: 'Xoá file SVG',
      danger: true,
    });
    if (!ok) return;
    repoDeleting = true;
    try {
      await api(`/api/tasks/${task.id}/repo-svg-delete`, {
        method: 'POST',
        body: { relPath: target.relPath },
      });
      selectedRepoPath = null;
      toasts.success(`Đã xoá ${target.fileName}`, { category: 'figma' });
      await loadRepoSvgs();
      void runInspect();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma', title: 'Xoá SVG trong Repo' });
    } finally {
      repoDeleting = false;
    }
  }

  function svgDataUrl(svg: string | null | undefined): string {
    if (!svg) return '';
    return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  }

  function previewBoxBgCls(bg: PreviewBg): string {
    if (bg === 'light') return 'bg-[#f6f6f6]';
    if (bg === 'dark') return 'bg-[#141414]';
    if (bg === 'checker') return 'svg-checker-bg';
    return 'bg-bg';
  }

  function figmaFilterBtnCls(active: boolean, tone: string): string {
    if (active) return 'border-fg-strong bg-fg-strong text-bg';
    if (tone === 'success') return 'border-success/40 bg-success-soft/50 text-success hover:border-success';
    if (tone === 'warn') return 'border-warning/50 bg-warning-soft/50 text-warning hover:border-warning';
    return 'border-line bg-surface text-muted hover:border-line-strong hover:text-fg-strong';
  }

  function repoDupBtnCls(active: boolean, hasDups: boolean): string {
    if (active) return 'border-fg-strong bg-fg-strong text-bg';
    if (hasDups) return 'border-warning/50 bg-warning-soft/50 text-warning hover:border-warning';
    return 'border-line bg-surface text-muted hover:text-fg-strong';
  }

  function figmaCardCls(isSel: boolean, hasBatchDup: boolean): string {
    if (hasBatchDup) return 'border-danger/70 bg-danger-soft/20';
    if (isSel) return 'border-fg-strong bg-surface-2/60';
    return 'border-line bg-surface/60 hover:border-line-strong hover:bg-surface';
  }

  function repoCardCls(isSel: boolean, hasDup: boolean): string {
    if (isSel) return 'border-fg-strong bg-surface-2/60';
    if (hasDup) return 'border-warning/50 bg-surface/60 hover:border-warning';
    return 'border-line bg-surface/60 hover:border-line-strong hover:bg-surface';
  }
</script>

<div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[860px]:grid-cols-[minmax(0,1fr)_345px] @min-[860px]:divide-x @min-[860px]:divide-y-0">
  <!-- LEFT: SVG Library Grid / Bulk Rename List -->
  <section class="flex min-h-0 flex-col overflow-hidden bg-bg">
    <!-- Top 1-Line Toolbar -->
    <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-3.5">
      <div class="flex min-w-0 items-center gap-2">
        <!-- Source Mode Switcher: Từ Figma | Trong Repo -->
        <div class="inline-flex h-7 rounded-md border border-line bg-bg p-0.5 text-[11px]" role="tablist" aria-label="Nguồn SVG">
          <button
            type="button"
            role="tab"
            aria-selected={sourceTab === 'figma'}
            onclick={() => switchSourceTab('figma')}
            class={cx(
              'inline-flex items-center gap-1 rounded-[4px] px-2 font-medium transition-colors',
              sourceTab === 'figma' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            Từ Figma
            {#if items.length > 0}
              <span class="font-mono text-[10px] opacity-80">{validItems.length}</span>
            {/if}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={sourceTab === 'repo'}
            onclick={() => switchSourceTab('repo')}
            class={cx(
              'inline-flex items-center gap-1 rounded-[4px] px-2 font-medium transition-colors',
              sourceTab === 'repo' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            Trong Repo
            {#if repoData}
              <span class="font-mono text-[10px] opacity-80">{repoData.totalCount}</span>
            {/if}
          </button>
        </div>

        <!-- Search Input -->
        <div class="relative hidden w-[190px] sm:block lg:w-[230px]">
          <Search size={12} aria-hidden="true" class="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-muted" />
          {#if sourceTab === 'figma'}
            <input
              type="search"
              bind:value={searchQuery}
              placeholder="Tìm tên SVG, màn hình…"
              aria-label="Tìm SVG từ Figma"
              class="ctl h-7 w-full pr-2 pl-7 text-[11px]"
            />
          {:else}
            <input
              type="search"
              bind:value={repoSearch}
              placeholder="Tìm tên SVG trong Repo…"
              aria-label="Tìm SVG trong Repo"
              class="ctl h-7 w-full pr-2 pl-7 text-[11px]"
            />
          {/if}
        </div>

        {#if sourceTab === 'figma' && screenOptions.length > 0}
          <Select
            inputSize="sm"
            class="max-w-[200px]"
            minMenuWidth={220}
            ariaLabel="Lọc theo màn hình"
            options={screenFilterSelectOptions}
            bind:value={screenFilter}
          />
        {:else if sourceTab === 'repo' && (repoData?.dirs?.length ?? 0) > 1}
          <Select
            inputSize="sm"
            class="max-w-[210px]"
            minMenuWidth={230}
            ariaLabel="Lọc theo thư mục Repo"
            options={repoDirOptions}
            bind:value={repoDirFilter}
          />
        {/if}
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <!-- Preview Background Swatch (for viewing white/black/transparent SVGs clearly) -->
        <div class="hidden items-center gap-0.5 rounded-[5px] border border-line bg-bg p-0.5 md:inline-flex" role="group" aria-label="Nền xem thử SVG">
          {#each [
            { id: 'auto' as PreviewBg, title: 'Nền theo giao diện', cls: 'bg-surface-2' },
            { id: 'light' as PreviewBg, title: 'Nền sáng (dễ soi icon tối)', cls: 'bg-[#f6f6f6]' },
            { id: 'dark' as PreviewBg, title: 'Nền tối (dễ soi icon trắng)', cls: 'bg-[#141414]' },
            { id: 'checker' as PreviewBg, title: 'Nền caro trong suốt', cls: 'svg-checker-bg' },
          ] as sw (sw.id)}
            <button
              type="button"
              title={sw.title}
              aria-label={sw.title}
              onclick={() => (previewBg = sw.id)}
              class={cx(
                'size-5 rounded-[3px] border transition-colors',
                sw.cls,
                previewBg === sw.id ? 'border-fg-strong ring-1 ring-fg-strong/40' : 'border-line',
              )}
            ></button>
          {/each}
        </div>

        <!-- View Mode: Grid vs List -->
        <div class="inline-flex rounded-[5px] border border-line bg-bg p-0.5" role="group" aria-label="Kiểu hiển thị">
          <button
            type="button"
            onclick={() => (viewMode = 'grid')}
            title="Hiển thị dạng lưới"
            aria-label="Hiển thị dạng lưới"
            class={cx(
              'flex size-6 items-center justify-center rounded-[4px] transition-colors',
              viewMode === 'grid' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            <LayoutGrid size={12} />
          </button>
          <button
            type="button"
            onclick={() => (viewMode = 'list')}
            title="Hiển thị dạng danh sách (đặt tên nhanh)"
            aria-label="Hiển thị dạng danh sách"
            class={cx(
              'flex size-6 items-center justify-center rounded-[4px] transition-colors',
              viewMode === 'list' ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            <List size={12} />
          </button>
        </div>

        <button
          type="button"
          onclick={() => (sourceTab === 'figma' ? void runInspect() : void loadRepoSvgs())}
          disabled={loading || repoLoading}
          title="Quét lại SHA-256 & Check trùng"
          aria-label="Quét lại SHA-256"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-bg text-muted transition-colors hover:border-line-strong hover:text-fg-strong disabled:opacity-45"
        >
          <RefreshCw size={12} class={cx((loading || repoLoading) && 'animate-spin')} />
        </button>
      </div>
    </div>

    <!-- Filter & Dedup Summary Strip -->
    <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line bg-bg px-3.5 py-2">
      {#if sourceTab === 'figma'}
        <div class="flex flex-wrap items-center gap-1">
          {#each [
            { id: 'valid' as FigmaFilter, label: `SVG chuẩn (${validItems.length})`, tone: '' },
            { id: 'new' as FigmaFilter, label: `Ghi mới (${newWriteCount})`, tone: '' },
            { id: 'repo-dup' as FigmaFilter, label: `Trùng Repo (${reusedCount})`, tone: reusedCount > 0 ? 'success' : '' },
            { id: 'multi-frame' as FigmaFilter, label: `Lặp nhiều frame (${multiFrameCount})`, tone: '' },
            ...(htmlCssItems.length > 0
              ? [{ id: 'html-css' as FigmaFilter, label: `Nên code HTML/CSS (${htmlCssItems.length})`, tone: 'warn' }]
              : []),
            { id: 'issue' as FigmaFilter, label: `Trùng tên / Cảnh báo (${issueCount})`, tone: issueCount > 0 ? 'warn' : '' },
          ] as tab (tab.id)}
            <button
              type="button"
              onclick={() => (figmaFilter = tab.id)}
              class={cx(
                'rounded-[4px] border px-2 py-0.5 text-[11px] font-medium transition-colors',
                figmaFilterBtnCls(figmaFilter === tab.id, tab.tone),
              )}
            >
              {tab.label}
            </button>
          {/each}
        </div>

        <div class="flex items-center gap-2 text-[10.5px] text-muted">
          {#if inspection && inspection.dedupSavedCount > 0}
            <span class="font-mono text-fg">Đã gộp -{inspection.dedupSavedCount} bản trùng</span>
          {/if}
          {#if batchCollisionSet.size > 0 || repoNameConflictMap.size > 0}
            <Button size="xs" variant="soft" icon={Wand} onclick={autoResolveCollisions}>
              Tự sửa trùng tên
            </Button>
          {/if}
          {#if validItems.length > 0}
            <button
              type="button"
              onclick={normalizeAllNames}
              class="text-[11px] font-medium text-fg underline-offset-2 hover:underline"
              title="Chuẩn hoá tên tất cả SVG về dạng snake_case gọn sạch"
            >
              Chuẩn hoá tên
            </button>
          {/if}
          {#if hasCustomOverrides}
            <button
              type="button"
              onclick={resetAllOverrides}
              class="inline-flex items-center gap-1 text-[11px] text-muted underline-offset-2 hover:text-fg-strong hover:underline"
              title="Đặt lại toàn bộ tên đã sửa và tuỳ chọn bỏ qua về mặc định"
            >
              <RotateCcw size={10.5} aria-hidden="true" /> Đặt lại
            </button>
          {/if}
        </div>
      {:else}
        <div class="flex flex-wrap items-center gap-1">
          <button
            type="button"
            onclick={() => (repoFilter = 'all')}
            class={cx(
              'rounded-[4px] border px-2 py-0.5 text-[11px] font-medium transition-colors',
              repoFilter === 'all'
                ? 'border-fg-strong bg-fg-strong text-bg'
                : 'border-line bg-surface text-muted hover:text-fg-strong',
            )}
          >
            Tất cả ({repoItems.length})
          </button>
          <button
            type="button"
            onclick={() => (repoFilter = 'dup')}
            class={cx(
              'rounded-[4px] border px-2 py-0.5 text-[11px] font-medium transition-colors',
              repoDupBtnCls(repoFilter === 'dup', (repoData?.duplicateFilesCount ?? 0) > 0),
            )}
          >
            Trùng nội dung ({repoData?.duplicateFilesCount ?? 0})
          </button>
        </div>

        {#if repoData}
          <span class="font-mono text-[10.5px] text-muted">
            {repoData.duplicateGroupsCount > 0
              ? `${repoData.duplicateGroupsCount} nhóm SVG trùng SHA-256 trong Repo`
              : 'Không phát hiện SVG trùng nhau trong Repo'}
          </span>
        {/if}
      {/if}
    </div>

    <!-- Smart Context Banner (HTML/CSS Filter or Monochrome Color Dedup Hint) -->
    {#if sourceTab === 'figma' && figmaFilter === 'html-css' && htmlCssItems.length > 0}
      <div class="flex shrink-0 items-center justify-between gap-2 border-b border-warning/35 bg-warning-soft/40 px-3.5 py-2 text-[11px] text-fg">
        <span class="inline-flex items-center gap-1.5">
          <AlertTriangle size={12.5} class="shrink-0 text-warning" aria-hidden="true" />
          Đã tự bỏ chọn <strong>{htmlCssItems.length}</strong> phần tử dạng đường kẻ CSS, chấm tròn, mũi tên hoặc nét vẽ biểu đồ động — nên để AI dựng bằng HTML/CSS hoặc thư viện Chart thay vì xuất file SVG. Bạn vẫn có thể tích chọn lại nếu cần.
        </span>
      </div>
    {:else if sourceTab === 'figma' && !currentColor && colorDupGroupsCount > 0}
      <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/50 px-3.5 py-1.5 text-[11px] text-fg">
        <span class="text-muted">
          Phát hiện <strong class="text-fg-strong">{colorDupGroupsCount} nhóm icon</strong> giống hệt hình dạng, chỉ khác màu sắc.
        </span>
        <Button size="xs" variant="soft" onclick={enableCurrentColorDedup}>
          Bật currentColor để gộp chung
        </Button>
      </div>
    {/if}

    <!-- Main Scrollable Content -->
    <div class="min-h-0 flex-1 overflow-y-auto p-3.5">
      {#if sourceTab === 'figma'}
        {#if inspectError}
          <ErrorBanner error={inspectError} area="Kiểm tra SVG từ Figma" onretry={() => void runInspect()} />
        {:else if loading && !inspection}
          <div class="py-16 text-center text-[12px] text-muted">
            Đang quét SVG, tính SHA-256 và check trùng toàn bộ Repo…
          </div>
        {:else if items.length === 0}
          <div class="flex flex-col items-center justify-center gap-2 py-16 text-center text-[12px] text-muted">
            <ImageIcon size={24} strokeWidth={1.5} class="opacity-60" />
            <p class="font-medium text-fg-strong">Chưa có file SVG / Asset nào từ Figma</p>
            <p class="max-w-sm text-[11.5px]">
              Khi xuất Frame có icon hoặc ảnh từ Figma Plugin, Kounter tự động gom vào đây để check trùng và đặt tên.
            </p>
          </div>
        {:else if visibleFigmaItems.length === 0}
          <div class="flex flex-col items-center justify-center gap-2 py-14 text-center text-[12px] text-muted">
            <span>Không có SVG nào khớp bộ lọc hiện tại.</span>
            <Button
              size="xs"
              variant="secondary"
              onclick={() => {
                figmaFilter = 'valid';
                screenFilter = '__all__';
                searchQuery = '';
              }}
            >
              Xóa bộ lọc
            </Button>
          </div>
        {:else if viewMode === 'grid'}
          <div class="grid grid-cols-[repeat(auto-fill,minmax(164px,1fr))] gap-2.5">
            {#each visibleFigmaItems as it (it.sha256)}
              {@const skipped = isItemSkipped(it)}
              {@const isSel = selectedFigmaItem?.sha256 === it.sha256}
              {@const reused = Boolean(it.reusedRepoRelPath && reuseRepoAssets)}
              {@const hasBatchDup = batchCollisionSet.has(it.sha256)}
              {@const hasRepoConflict = repoNameConflictMap.has(it.sha256)}
              {@const exported = exportedShaSet.has(it.sha256)}
              {@const previewUrl = taskFileUrl(task.id, `screens/${it.sampleScreenId}/assets/${it.sampleFileName}`)}
              <div
                role="button"
                tabindex="0"
                onclick={() => (selectedSha = it.sha256)}
                onkeydown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    selectedSha = it.sha256;
                  }
                }}
                class={cx(
                  'group flex cursor-pointer flex-col gap-2 rounded-[6px] border p-2.5 text-left transition-colors',
                  skipped && 'opacity-55',
                  figmaCardCls(isSel, hasBatchDup),
                )}
              >
                <div class="flex items-center justify-between gap-1">
                  <input
                    type="checkbox"
                    checked={!skipped}
                    onclick={(e) => e.stopPropagation()}
                    onchange={() => toggleSkip(it)}
                    aria-label={`Chọn xuất ${effectiveName(it)}`}
                    class="size-3.5 cursor-pointer accent-fg-strong"
                  />

                  <div class="flex items-center gap-1">
                    {#if it.suggestedHtmlCss}
                      <span class="rounded-[3px] border border-warning/50 bg-warning-soft px-1 font-mono text-[9px] text-warning">
                        {htmlCssShortTag(it.htmlCssKind)}
                      </span>
                    {:else if hasBatchDup}
                      <span class="rounded-[3px] border border-danger/50 bg-danger-soft px-1 font-mono text-[9px] text-danger">
                        Trùng tên
                      </span>
                    {:else if hasRepoConflict}
                      <span class="rounded-[3px] border border-warning/50 bg-warning-soft px-1 font-mono text-[9px] text-warning">
                        Trùng Repo
                      </span>
                    {:else if reused}
                      <span class="rounded-[3px] border border-success/40 bg-success-soft px-1 font-mono text-[9px] text-success">
                        Có sẵn Repo
                      </span>
                    {:else if exported}
                      <span class="rounded-[3px] border border-line-strong bg-bg px-1 font-mono text-[9px] text-fg">
                        Đã xuất
                      </span>
                    {:else if !currentColor && (it.colorDuplicateCount ?? 0) > 1}
                      <span class="rounded-[3px] border border-line-strong bg-surface-2 px-1 font-mono text-[9px] text-fg" title="Trùng hình dạng với icon khác màu — bật currentColor để gộp chung">
                        Khác màu ×{it.colorDuplicateCount}
                      </span>
                    {:else if it.occurrences > 1}
                      <span class="rounded-[3px] border border-line bg-bg px-1 font-mono text-[9px] text-muted">
                        ×{it.occurrences}
                      </span>
                    {/if}
                  </div>
                </div>

                <div
                  class={cx(
                    'flex h-16 w-full items-center justify-center rounded-[4px] border border-line p-2',
                    previewBoxBgCls(previewBg),
                  )}
                >
                  <img src={previewUrl} alt={effectiveName(it)} loading="lazy" class="max-h-full max-w-full object-contain" />
                </div>

                <div class="min-w-0 space-y-0.5">
                  <p class="truncate font-mono text-[11px] font-medium text-fg-strong" title={effectiveName(it)}>
                    {effectiveName(it)}
                  </p>
                  <div class="flex items-center justify-between gap-1 font-mono text-[9.5px] text-muted">
                    <span>
                      {#if it.width && it.height}
                        {Math.round(it.width)}×{Math.round(it.height)}
                      {:else}
                        {it.kind}
                      {/if}
                    </span>
                    <span>{formatKb(it.sizeBytes)}</span>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <!-- Bulk Rename List View -->
          <div class="flex flex-col divide-y divide-line rounded-[6px] border border-line bg-surface/40">
            {#each visibleFigmaItems as it (it.sha256)}
              {@const skipped = isItemSkipped(it)}
              {@const isSel = selectedFigmaItem?.sha256 === it.sha256}
              {@const reused = Boolean(it.reusedRepoRelPath && reuseRepoAssets)}
              {@const hasBatchDup = batchCollisionSet.has(it.sha256)}
              {@const hasRepoConflict = repoNameConflictMap.has(it.sha256)}
              {@const previewUrl = taskFileUrl(task.id, `screens/${it.sampleScreenId}/assets/${it.sampleFileName}`)}
              <div
                role="button"
                tabindex="0"
                onclick={() => (selectedSha = it.sha256)}
                onkeydown={(e) => {
                  if (e.key === 'Enter') selectedSha = it.sha256;
                }}
                class={cx(
                  'flex items-center gap-2.5 px-3 py-2 transition-colors',
                  skipped && 'opacity-55',
                  isSel ? 'bg-surface-2/70' : 'hover:bg-surface',
                )}
              >
                <input
                  type="checkbox"
                  checked={!skipped}
                  onclick={(e) => e.stopPropagation()}
                  onchange={() => toggleSkip(it)}
                  aria-label={`Chọn xuất ${effectiveName(it)}`}
                  class="size-3.5 shrink-0 cursor-pointer accent-fg-strong"
                />

                <div
                  class={cx(
                    'flex size-9 shrink-0 items-center justify-center rounded-[4px] border border-line p-1',
                    previewBoxBgCls(previewBg),
                  )}
                >
                  <img src={previewUrl} alt={effectiveName(it)} loading="lazy" class="max-h-full max-w-full object-contain" />
                </div>

                <div class="min-w-0 flex-1">
                  {#if reused}
                    <div class="truncate font-mono text-[11.5px] font-medium text-success" title={it.reusedRepoRelPath ?? ''}>
                      {it.reusedRepoRelPath}
                    </div>
                  {:else}
                    <input
                      type="text"
                      value={renameMap[it.sha256] ?? it.fileName}
                      onclick={(e) => e.stopPropagation()}
                      onfocus={() => (selectedSha = it.sha256)}
                      oninput={(e) => setRename(it.sha256, e.currentTarget.value)}
                      disabled={skipped}
                      aria-label={`Đặt tên file ${it.fileName}`}
                      class={cx(
                        'ctl h-7 w-full px-2 font-mono text-[11.5px]',
                        hasBatchDup && 'border-danger text-danger',
                        !hasBatchDup && hasRepoConflict && 'border-warning',
                      )}
                    />
                  {/if}
                </div>

                <div class="hidden shrink-0 items-center gap-1.5 font-mono text-[10px] text-muted md:flex">
                  {#if it.suggestedHtmlCss}
                    <span class="rounded-[3px] border border-warning/50 bg-warning-soft px-1.5 py-0.5 text-warning">{htmlCssShortTag(it.htmlCssKind)}</span>
                  {:else if hasBatchDup}
                    <span class="rounded-[3px] border border-danger/50 bg-danger-soft px-1.5 py-0.5 text-danger">Trùng tên</span>
                  {:else if hasRepoConflict}
                    <span class="rounded-[3px] border border-warning/50 bg-warning-soft px-1.5 py-0.5 text-warning">Trùng file Repo</span>
                  {:else if reused}
                    <span class="rounded-[3px] border border-success/40 bg-success-soft px-1.5 py-0.5 text-success">Tái sử dụng</span>
                  {:else if it.occurrences > 1}
                    <span class="rounded-[3px] border border-line bg-bg px-1.5 py-0.5">×{it.occurrences} frame</span>
                  {/if}
                  <span class="w-12 text-right">{formatKb(it.sizeBytes)}</span>
                </div>

                {#if renameMap[it.sha256] && !reused}
                  <button
                    type="button"
                    onclick={(e) => {
                      e.stopPropagation();
                      resetOneRename(it.sha256);
                    }}
                    title="Khôi phục tên gốc"
                    aria-label="Khôi phục tên gốc"
                    class="rounded-[4px] p-1 text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <RotateCcw size={11.5} />
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        <!-- REPO SVG LIBRARY TAB -->
        {#if !hasRepoPath}
          <div class="flex flex-col items-center justify-center gap-2.5 py-16 text-center text-[12px] text-muted">
            <FolderGit2 size={24} strokeWidth={1.5} class="opacity-60" />
            <p class="font-medium text-fg-strong">Chưa cấu hình thư mục Repo đích</p>
            <Button size="xs" variant="primary" onclick={() => ui.openSettings('workspace')}>
              Mở Cài đặt chọn Repo
            </Button>
          </div>
        {:else if repoError}
          <ErrorBanner error={repoError} area="Quét SVG trong Repo" onretry={() => void loadRepoSvgs()} />
        {:else if repoLoading && !repoData}
          <div class="py-16 text-center text-[12px] text-muted">
            Đang quét toàn bộ file .svg trong Repo và tính SHA-256 check trùng…
          </div>
        {:else if visibleRepoItems.length === 0}
          <div class="py-14 text-center text-[12px] text-muted">
            {repoItems.length === 0 ? 'Không tìm thấy file .svg nào trong thư mục assets của Repo.' : 'Không có SVG nào khớp bộ lọc.'}
          </div>
        {:else if viewMode === 'grid'}
          <div class="grid grid-cols-[repeat(auto-fill,minmax(164px,1fr))] gap-2.5">
            {#each visibleRepoItems as it (it.relPath)}
              {@const isSel = selectedRepoItem?.relPath === it.relPath}
              {@const hasDup = it.duplicatePaths.length > 0}
              <button
                type="button"
                onclick={() => (selectedRepoPath = it.relPath)}
                class={cx(
                  'flex flex-col gap-2 rounded-[6px] border p-2.5 text-left transition-colors',
                  repoCardCls(isSel, hasDup),
                )}
              >
                <div class="flex items-center justify-between gap-1">
                  <span class="truncate font-mono text-[9.5px] text-muted">{it.dir.split('/').pop()}</span>
                  {#if hasDup}
                    <span class="shrink-0 rounded-[3px] border border-warning/50 bg-warning-soft px-1 font-mono text-[9px] text-warning">
                      Trùng ×{it.duplicatePaths.length + 1}
                    </span>
                  {/if}
                </div>

                <div
                  class={cx(
                    'flex h-16 w-full items-center justify-center rounded-[4px] border border-line p-2',
                    previewBoxBgCls(previewBg),
                  )}
                >
                  {#if it.svgContent}
                    <img src={svgDataUrl(it.svgContent)} alt={it.fileName} loading="lazy" class="max-h-full max-w-full object-contain" />
                  {:else}
                    <ImageIcon size={16} class="text-muted opacity-55" />
                  {/if}
                </div>

                <div class="min-w-0 space-y-0.5">
                  <p class="truncate font-mono text-[11px] font-medium text-fg-strong" title={it.relPath}>
                    {it.fileName}
                  </p>
                  <div class="flex items-center justify-between font-mono text-[9.5px] text-muted">
                    <span>
                      {#if it.width && it.height}
                        {Math.round(it.width)}×{Math.round(it.height)}
                      {:else}
                        svg
                      {/if}
                    </span>
                    <span>{formatKb(it.sizeBytes)}</span>
                  </div>
                </div>
              </button>
            {/each}
          </div>
        {:else}
          <div class="flex flex-col divide-y divide-line rounded-[6px] border border-line bg-surface/40">
            {#each visibleRepoItems as it (it.relPath)}
              {@const isSel = selectedRepoItem?.relPath === it.relPath}
              <button
                type="button"
                onclick={() => (selectedRepoPath = it.relPath)}
                class={cx(
                  'flex w-full items-center gap-2.5 px-3 py-2 text-left transition-colors',
                  isSel ? 'bg-surface-2/70' : 'hover:bg-surface',
                )}
              >
                <div
                  class={cx(
                    'flex size-8 shrink-0 items-center justify-center rounded-[4px] border border-line p-1',
                    previewBoxBgCls(previewBg),
                  )}
                >
                  {#if it.svgContent}
                    <img src={svgDataUrl(it.svgContent)} alt={it.fileName} loading="lazy" class="max-h-full max-w-full object-contain" />
                  {:else}
                    <ImageIcon size={13} class="text-muted" />
                  {/if}
                </div>
                <div class="min-w-0 flex-1">
                  <div class="truncate font-mono text-[11.5px] font-medium text-fg-strong">{it.fileName}</div>
                  <div class="truncate font-mono text-[10px] text-muted">{it.relPath}</div>
                </div>
                {#if it.duplicatePaths.length > 0}
                  <span class="shrink-0 rounded-[3px] border border-warning/50 bg-warning-soft px-1.5 py-0.5 font-mono text-[9.5px] text-warning">
                    Trùng ×{it.duplicatePaths.length + 1}
                  </span>
                {/if}
                <span class="shrink-0 font-mono text-[10px] text-muted">{formatKb(it.sizeBytes)}</span>
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    </div>
  </section>

  <!-- RIGHT: Selected SVG Inspector + Export Config Sidebar -->
  <aside class="flex min-h-0 flex-col overflow-hidden bg-bg">
    <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line bg-surface/35 px-3.5">
      <span class="text-[11.5px] font-medium text-fg-strong">
        {sourceTab === 'figma' ? 'Chi tiết & Xuất SVG' : 'Chi tiết SVG trong Repo'}
      </span>
      {#if sourceTab === 'figma'}
        <button
          type="button"
          onclick={() => (showExportConfig = !showExportConfig)}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[4px] border px-2 text-[10.5px] font-medium transition-colors',
            showExportConfig
              ? 'border-fg-strong bg-fg-strong text-bg'
              : 'border-line bg-bg text-muted hover:text-fg-strong',
          )}
        >
          <SlidersHorizontal size={10.5} /> Thư mục
        </button>
      {/if}
    </div>

    <div class="min-h-0 flex-1 divide-y divide-line overflow-y-auto">
      {#if sourceTab === 'figma'}
        <!-- Collapsible Export Folder & Naming Options -->
        {#if showExportConfig}
          <div class="flex flex-col gap-2.5 bg-surface/35 p-3.5 text-[11.5px]">
            <div class="flex items-center justify-between gap-2">
              <button
                type="button"
                onclick={() => applyFeatureFolderMode(!useFeatureFolder, featureSlug)}
                class={cx(
                  'inline-flex items-center gap-1.5 rounded-[4px] border px-2 py-1 text-[11px] font-medium transition-colors',
                  useFeatureFolder
                    ? 'border-fg-strong bg-fg-strong text-bg'
                    : 'border-line bg-bg text-muted hover:text-fg-strong',
                )}
              >
                <Folder size={11.5} /> Thư mục theo Feature: {useFeatureFolder ? 'Bật' : 'Tắt'}
              </button>
            </div>

            {#if useFeatureFolder}
              <Input
                mono
                inputSize="sm"
                value={featureSlug}
                placeholder="VD: subscription-package"
                aria-label="Tên thư mục con theo feature"
                oninput={(e) => {
                  featureSlug = e.currentTarget.value;
                  applyFeatureFolderMode(true, featureSlug);
                }}
              />
            {/if}

            <div class="flex flex-col gap-1">
              <span class="label">Thư mục Icon (SVG ≤ 64px)</span>
              <Input mono inputSize="sm" bind:value={iconDir} placeholder="src/assets/icon" />
              {#if iconSubdirs.length > 0}
                <Select
                  inputSize="sm"
                  ariaLabel="Chọn thư mục con Icon"
                  options={iconSubdirOptions}
                  value={currentSubdirOf(iconDir, baseIconDir)}
                  onvaluechange={(sub) => (iconDir = joinSubdir(baseIconDir, sub))}
                />
              {/if}
            </div>

            <div class="flex flex-col gap-1">
              <span class="label">Thư mục Ảnh / SVG lớn</span>
              <Input mono inputSize="sm" bind:value={imageDir} placeholder="src/assets/images" />
              {#if imageSubdirs.length > 0}
                <Select
                  inputSize="sm"
                  ariaLabel="Chọn thư mục con Ảnh"
                  options={imageSubdirOptions}
                  value={currentSubdirOf(imageDir, baseImageDir)}
                  onvaluechange={(sub) => (imageDir = joinSubdir(baseImageDir, sub))}
                />
              {/if}
            </div>

            <details class="rounded-[4px] border border-line bg-bg/50 px-2.5 py-1.5 text-[11px]">
              <summary class="cursor-pointer select-none font-medium text-muted hover:text-fg-strong">
                Tùy chỉnh SVG nâng cao
              </summary>
              <div class="flex flex-col gap-1.5 pt-2">
                <label class="flex cursor-pointer items-center gap-2 text-fg">
                  <input type="checkbox" bind:checked={reuseRepoAssets} class="size-3.5 accent-fg-strong" />
                  <span>Tái sử dụng file trùng SHA-256 trong Repo</span>
                </label>
                <label class="flex cursor-pointer items-center gap-2 text-fg">
                  <input
                    type="checkbox"
                    bind:checked={addPrefix}
                    onchange={() => void runInspect()}
                    class="size-3.5 accent-fg-strong"
                  />
                  <span>Tự thêm tiền tố <code class="font-mono">ic_</code> / <code class="font-mono">img_</code></span>
                </label>
                <label class="flex cursor-pointer items-center gap-2 text-fg">
                  <input
                    type="checkbox"
                    bind:checked={currentColor}
                    onchange={() => void runInspect()}
                    class="size-3.5 accent-fg-strong"
                  />
                  <span>Đổi màu đơn sắc sang <code class="font-mono">currentColor</code></span>
                </label>
              </div>
            </details>
          </div>
        {/if}

        <!-- Selected Figma SVG Detail & Rename Panel -->
        {#if selectedFigmaItem}
          {@const it = selectedFigmaItem}
          {@const skipped = isItemSkipped(it)}
          {@const reused = Boolean(it.reusedRepoRelPath && reuseRepoAssets)}
          {@const hasBatchDup = batchCollisionSet.has(it.sha256)}
          {@const repoConflictPath = repoNameConflictMap.get(it.sha256) ?? ''}
          {@const previewUrl = taskFileUrl(task.id, `screens/${it.sampleScreenId}/assets/${it.sampleFileName}`)}
          {@const groups = itemGroups(it)}
          <div class="flex flex-col gap-3 p-3.5">
            <!-- Large Preview -->
            <div
              class={cx(
                'flex h-28 w-full items-center justify-center rounded-[6px] border border-line p-3',
                previewBoxBgCls(previewBg),
              )}
            >
              <img src={previewUrl} alt={effectiveName(it)} class="max-h-full max-w-full object-contain" />
            </div>

            <!-- HTML/CSS Classification Notice -->
            {#if it.suggestedHtmlCss}
              <div class="rounded-[5px] border border-warning/45 bg-warning-soft/50 p-2.5 text-[11px]">
                <div class="flex items-center gap-1.5 font-medium text-warning">
                  <AlertTriangle size={12} class="shrink-0" />
                  Nên code HTML/CSS ({htmlCssShortTag(it.htmlCssKind)})
                </div>
                {#if it.htmlCssReason}
                  <p class="mt-1 leading-relaxed text-fg">{it.htmlCssReason}</p>
                {/if}
                <p class="mt-1 text-[10.5px] text-muted">
                  Đã tự động bỏ chọn khi xuất SVG. Bấm “Bật xuất lại” bên dưới nếu bạn vẫn muốn tải file này.
                </p>
              </div>
            {/if}

            <!-- Metadata row -->
            <div class="flex flex-wrap items-center justify-between gap-2 font-mono text-[10.5px] text-muted">
              <span>
                {it.category === 'icon' ? 'Icon' : 'Image'} · {it.kind}
                {#if it.width && it.height}
                  · {Math.round(it.width)}×{Math.round(it.height)}px
                {/if}
              </span>
              <span>{formatKb(it.sizeBytes)} · #{it.sha256.slice(0, 8)}</span>
            </div>

            <!-- Rename Box -->
            <div class="flex flex-col gap-1.5">
              <div class="flex items-center justify-between gap-2">
                <label for="svg-detail-rename" class="label">Đặt lại tên file</label>
                {#if renameMap[it.sha256] && !reused}
                  <button
                    type="button"
                    onclick={() => resetOneRename(it.sha256)}
                    class="inline-flex items-center gap-1 text-[10.5px] text-muted hover:text-fg-strong"
                  >
                    <RotateCcw size={10} /> Tên gốc
                  </button>
                {/if}
              </div>

              {#if reused}
                <div class="rounded-[5px] border border-success/40 bg-success-soft/50 px-2.5 py-2 text-[11px]">
                  <div class="flex items-center gap-1.5 font-medium text-success">
                    <FolderGit2 size={12} /> Trùng nội dung 100% với Repo
                  </div>
                  <p class="mt-1 break-all font-mono text-[10.5px] text-fg-strong">{it.reusedRepoRelPath}</p>
                  <p class="mt-1 text-[10.5px] text-muted">
                    Kounter sẽ tái sử dụng file sẵn có này và không ghi trùng file mới.
                  </p>
                </div>
              {:else}
                <Input
                  id="svg-detail-rename"
                  mono
                  inputSize="sm"
                  disabled={skipped}
                  value={renameMap[it.sha256] ?? it.fileName}
                  oninput={(e) => setRename(it.sha256, e.currentTarget.value)}
                  placeholder={it.fileName}
                />

                {#if hasBatchDup}
                  <p class="flex items-center gap-1 text-[11px] text-danger">
                    <AlertTriangle size={11.5} class="shrink-0" />
                    Trùng tên với SVG khác trong danh sách xuất.
                  </p>
                {:else if repoConflictPath}
                  <p class="flex items-center gap-1 text-[11px] text-warning">
                    <AlertTriangle size={11.5} class="shrink-0" />
                    Trùng tên file khác nội dung tại <code class="font-mono">{repoConflictPath}</code>.
                  </p>
                {:else}
                  <p class="truncate font-mono text-[10px] text-muted" title={targetRelPathFor(it)}>
                    Đích: {targetRelPathFor(it)}
                  </p>
                {/if}
              {/if}
            </div>

            <!-- Include toggle & quick copy actions -->
            <div class="flex flex-wrap items-center gap-1.5">
              <Button
                size="xs"
                variant={skipped ? 'secondary' : 'soft'}
                onclick={() => toggleSkip(it)}
              >
                {skipped ? 'Bật xuất lại' : 'Bỏ qua file này'}
              </Button>
              <Button
                size="xs"
                variant="ghost"
                icon={Copy}
                onclick={() => {
                  void copyText(targetRelPathFor(it));
                  toasts.success(`Đã copy ${targetRelPathFor(it)}`);
                }}
              >
                Copy path
              </Button>
              {#if it.isSvg}
                <Button
                  size="xs"
                  variant={showSvgCode ? 'primary' : 'ghost'}
                  icon={CodeXml}
                  onclick={() => (showSvgCode = !showSvgCode)}
                >
                  Mã SVG
                </Button>
              {/if}
            </div>

            {#if showSvgCode && it.isSvg}
              <CodeViewer
                class="h-[150px]"
                title={effectiveName(it)}
                content={svgCodeLoading ? 'Đang tải mã SVG…' : svgCodeText}
                copyLabel="Copy SVG"
              />
            {/if}

            <!-- Warnings -->
            {#if it.warnings.length > 0}
              <div class="rounded-[5px] border border-warning/40 bg-warning-soft/50 p-2.5 text-[11px] text-warning">
                {#each it.warnings as w (w)}
                  <div class="flex items-start gap-1.5">
                    <AlertTriangle size={11.5} class="mt-0.5 shrink-0" />
                    <span>{w}</span>
                  </div>
                {/each}
              </div>
            {/if}

            <!-- Cross-screen duplicate usage -->
            {#if groups.length > 0}
              <div class="flex flex-col gap-1.5">
                <span class="label">
                  Xuất hiện ở {it.occurrences} frame ({groups.length} màn hình)
                </span>
                <div class="flex flex-wrap gap-1">
                  {#each groups as grp (grp)}
                    <button
                      type="button"
                      onclick={() => (screenFilter = screenFilter === grp ? '__all__' : grp)}
                      class="inline-flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-surface px-2 py-0.5 text-[10.5px] text-fg hover:border-line-strong"
                    >
                      <Monitor size={10} class="shrink-0 text-muted" />
                      <span class="truncate">{grp}</span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          </div>
        {:else}
          <div class="p-4 text-[11.5px] text-muted">
            Chọn một file SVG bên trái để xem chi tiết, kiểm tra trùng và đặt lại tên.
          </div>
        {/if}

        <!-- Recently Exported Paths -->
        {#if lastSaved.length > 0}
          <div class="flex flex-col gap-1.5 bg-success-soft/20 p-3.5 text-[11px]">
            <span class="inline-flex items-center gap-1.5 font-medium text-success">
              <CheckCircle2 size={12.5} /> Đã xuất {lastSaved.length} đường dẫn (bấm để copy):
            </span>
            <div class="flex max-h-[100px] flex-wrap gap-1 overflow-y-auto">
              {#each lastSaved as ex (ex.relPath)}
                <button
                  type="button"
                  onclick={() => {
                    void copyText(ex.relPath);
                    toasts.success(`Đã copy ${ex.relPath}`);
                  }}
                  class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-mono text-[10px] text-fg hover:border-line-strong"
                >
                  {#if ex.reusedFromRepo}
                    <Check size={9.5} class="text-success" />
                  {/if}
                  <span class="max-w-[220px] truncate">{ex.relPath}</span>
                </button>
              {/each}
            </div>
          </div>
        {/if}
      {:else if selectedRepoItem}
        <!-- REPO SVG DETAIL PANEL -->
        {@const it = selectedRepoItem}
        <div class="flex flex-col gap-3 p-3.5">
          <div
            class={cx(
              'flex h-28 w-full items-center justify-center rounded-[6px] border border-line p-3',
              previewBoxBgCls(previewBg),
            )}
          >
            {#if it.svgContent}
              <img src={svgDataUrl(it.svgContent)} alt={it.fileName} class="max-h-full max-w-full object-contain" />
            {:else}
              <ImageIcon size={20} class="text-muted opacity-55" />
            {/if}
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2 font-mono text-[10.5px] text-muted">
            <span>
              {#if it.width && it.height}
                {Math.round(it.width)}×{Math.round(it.height)}px
              {:else}
                SVG
              {/if}
            </span>
            <span>{formatKb(it.sizeBytes)} · #{it.sha256.slice(0, 8)}</span>
          </div>

          <p class="break-all font-mono text-[10.5px] text-fg">{it.relPath}</p>

          <!-- Direct Rename File on Disk -->
          <div class="flex flex-col gap-1.5">
            <label for="repo-svg-rename" class="label">Đổi tên file trong Repo</label>
            <div class="flex gap-1.5">
              <Input
                id="repo-svg-rename"
                mono
                inputSize="sm"
                bind:value={repoRenameDraft}
                onkeydown={(e) => {
                  if (e.key === 'Enter') void renameSelectedRepoSvg();
                }}
              />
              <Button
                size="sm"
                variant="primary"
                icon={Save}
                loading={repoRenaming}
                disabled={!repoRenameDraft.trim() || repoRenameDraft.trim() === it.fileName}
                onclick={renameSelectedRepoSvg}
              >
                Lưu
              </Button>
            </div>
          </div>

          <!-- Duplicate SVGs Inside Repo -->
          {#if it.duplicatePaths.length > 0}
            <div class="flex flex-col gap-1.5 rounded-[5px] border border-warning/45 bg-warning-soft/45 p-2.5 text-[11px]">
              <span class="flex items-center gap-1.5 font-medium text-warning">
                <AlertTriangle size={12} /> Trùng nội dung với {it.duplicatePaths.length} file khác:
              </span>
              <div class="flex flex-col gap-1">
                {#each it.duplicatePaths as dp (dp)}
                  <button
                    type="button"
                    onclick={() => (selectedRepoPath = dp)}
                    class="truncate rounded-[4px] border border-line bg-bg px-2 py-1 text-left font-mono text-[10px] text-fg hover:border-line-strong"
                    title={dp}
                  >
                    {dp}
                  </button>
                {/each}
              </div>
            </div>
          {/if}

          <div class="flex flex-wrap items-center gap-1.5">
            <Button
              size="xs"
              variant="secondary"
              icon={Copy}
              onclick={() => {
                void copyText(it.relPath);
                toasts.success(`Đã copy ${it.relPath}`);
              }}
            >
              Copy path
            </Button>
            {#if it.svgContent}
              <Button
                size="xs"
                variant={showRepoCode ? 'primary' : 'ghost'}
                icon={CodeXml}
                onclick={() => (showRepoCode = !showRepoCode)}
              >
                Mã SVG
              </Button>
            {/if}
            <Button
              size="xs"
              variant="danger"
              icon={Trash2}
              loading={repoDeleting}
              onclick={deleteSelectedRepoSvg}
              class="ml-auto"
            >
              Xoá file
            </Button>
          </div>

          {#if showRepoCode && it.svgContent}
            <CodeViewer class="h-[160px]" title={it.fileName} content={it.svgContent} copyLabel="Copy SVG" />
          {/if}
        </div>
      {:else}
        <div class="p-4 text-[11.5px] text-muted">
          Chọn một file SVG trong Repo để xem chi tiết, check bản trùng hoặc đổi tên.
        </div>
      {/if}
    </div>

    <!-- Sticky Bottom Action Bar -->
    <div class="flex shrink-0 flex-col gap-2 border-t border-line bg-bg px-3.5 py-2.5">
      {#if sourceTab === 'figma'}
        {#if !hasRepoPath}
          <button
            type="button"
            onclick={() => ui.openSettings('workspace')}
            class="flex items-center justify-between gap-2 rounded-[4px] border border-warning/40 bg-warning-soft px-2.5 py-1.5 text-[11px] text-warning"
          >
            <span>Chưa chọn Repo đích để xuất SVG</span>
            <span class="font-medium underline">Cài đặt</span>
          </button>
        {/if}

        <div class="flex items-center gap-2">
          {#if onback}
            <Button size="sm" variant="ghost" icon={ArrowLeft} onclick={onback} title="Quay lại Sơ đồ Graph">
              Graph
            </Button>
          {/if}
          <Button
            size="sm"
            variant="primary"
            icon={Download}
            loading={exporting}
            disabled={!hasRepoPath || selectedItems.length === 0 || batchCollisionSet.size > 0}
            onclick={runExport}
            class="flex-1"
          >
            {exporting ? 'Đang xuất…' : `Xuất ${selectedItems.length} SVG/Asset`}
          </Button>
          {#if onnext}
            <Button size="sm" variant="secondary" onclick={onnext} title="Chuyển sang bước AI Code">
              AI Code
              <ArrowRight size={12.5} aria-hidden="true" />
            </Button>
          {/if}
        </div>
      {:else}
        <div class="flex items-center justify-between gap-2">
          {#if onback}
            <Button size="sm" variant="ghost" icon={ArrowLeft} onclick={onback}>
              Quay lại Graph
            </Button>
          {/if}
          {#if onnext}
            <Button size="sm" variant="primary" onclick={onnext} class="flex-1">
              Tiếp tục sang AI Code
              <ArrowRight size={12.5} aria-hidden="true" />
            </Button>
          {/if}
        </div>
      {/if}
    </div>
  </aside>
</div>

<style>
  .svg-checker-bg {
    background-color: #d8d8d8;
    background-image:
      linear-gradient(45deg, #b8b8b8 25%, transparent 25%),
      linear-gradient(-45deg, #b8b8b8 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, #b8b8b8 75%),
      linear-gradient(-45deg, transparent 75%, #b8b8b8 75%);
    background-size: 12px 12px;
    background-position: 0 0, 0 6px, 6px -6px, -6px 0;
  }
</style>
