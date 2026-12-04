<script lang="ts">
  import {
    AlertTriangle,
    Check,
    CheckCircle2,
    Copy,
    Download,
    Filter,
    Folder,
    FolderGit2,
    Image as ImageIcon,
    Layers,
    Monitor,
    RefreshCw,
    RotateCcw,
    Search,
    X,
  } from '@lucide/svelte';
  import { api, taskFileUrl } from '../api';
  import { copyText } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import type {
    ExportedAssetRecord,
    InspectAssetsResponse,
    InspectedAssetItem,
    Screen,
    Task,
  } from '../types';
  import { cx, errMessage, formatKb } from '../utils';
  import Button from './ui/Button.svelte';
  import Dialog from './ui/Dialog.svelte';
  import Field from './ui/Field.svelte';
  import Input from './ui/Input.svelte';
  import Toggle from './ui/Toggle.svelte';

  interface Props {
    open: boolean;
    task: Task;
    screen: Screen | null;
    onclose: () => void;
    onexported?: (saved: ExportedAssetRecord[]) => void;
  }

  let { open, task, screen, onclose, onexported }: Props = $props();

  let exportScope = $state<'all' | 'current'>('all');
  let iconDir = $state('src/assets/icon');
  let imageDir = $state('src/assets/images');
  let useFeatureFolder = $state(false);
  let featureSlug = $state('');
  let showAllIconSubdirs = $state(false);
  let showAllImageSubdirs = $state(false);
  let initializedTaskId = $state('');
  let addPrefix = $state(true);
  let reuseRepoAssets = $state(true);
  let currentColor = $state(false);

  function slugifySegment(raw: string): string {
    return raw
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/đ/gi, 'd')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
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

  let loading = $state(false);
  let exporting = $state(false);
  let inspectError = $state<string | null>(null);
  let inspection = $state<InspectAssetsResponse | null>(null);
  let skippedHashes = $state<Record<string, boolean>>({});
  let renameMap = $state<Record<string, string>>({});
  let lastSaved = $state<ExportedAssetRecord[]>([]);
  let screenFilter = $state<string>('__all__');
  let categoryFilter = $state<'all' | 'icon' | 'image' | 'warning'>('all');
  let searchQuery = $state('');

  const baseIconDir = $derived(
    (inspection?.detectedDirs?.iconDir ?? 'src/assets/icon').replace(/\/+$/, ''),
  );
  const baseImageDir = $derived(
    (inspection?.detectedDirs?.imageDir ?? 'src/assets/images').replace(/\/+$/, ''),
  );
  const iconSubdirs = $derived(inspection?.detectedDirs?.iconSubdirs ?? []);
  const imageSubdirs = $derived(inspection?.detectedDirs?.imageSubdirs ?? []);

  function joinSubdir(base: string, sub: string): string {
    const b = base.replace(/\/+$/, '');
    const s = sub.trim().replace(/^\/+|\/+$/g, '');
    return s ? `${b}/${s}` : b;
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

  function pickSubdir(kind: 'icon' | 'image', subdir: string): void {
    if (kind === 'icon') {
      iconDir = joinSubdir(baseIconDir, subdir);
    } else {
      imageDir = joinSubdir(baseImageDir, subdir);
    }
    if (subdir && !featureSlug.trim()) {
      featureSlug = subdir;
    }
  }

  function sortedSubdirs(list: string[], preferred: string): string[] {
    const pref = slugifySegment(preferred);
    if (!pref) return list;
    return [...list].sort((a, b) => {
      const aMatch = a.toLowerCase() === pref ? 0 : 1;
      const bMatch = b.toLowerCase() === pref ? 0 : 1;
      if (aMatch !== bMatch) return aMatch - bMatch;
      return a.localeCompare(b);
    });
  }

  const orderedIconSubs = $derived(sortedSubdirs(iconSubdirs, featureSlug));
  const orderedImageSubs = $derived(sortedSubdirs(imageSubdirs, featureSlug));
  const cleanSlug = $derived(slugifySegment(featureSlug));

  function itemGroups(it: InspectedAssetItem): string[] {
    if (it.screenGroups && it.screenGroups.length > 0) return it.screenGroups;
    return it.screenNames ?? [];
  }

  const items = $derived<InspectedAssetItem[]>(inspection?.items ?? []);
  const selectedItems = $derived(items.filter((it) => !skippedHashes[it.sha256]));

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

  const visibleItems = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    return items.filter((it) => {
      const groups = itemGroups(it);
      if (screenFilter === '__shared__') {
        if (groups.length < 2) return false;
      } else if (screenFilter !== '__all__') {
        if (!groups.includes(screenFilter)) return false;
      }
      if (categoryFilter === 'icon' && it.category !== 'icon') return false;
      if (categoryFilter === 'image' && it.category !== 'image') return false;
      if (categoryFilter === 'warning' && it.warnings.length === 0) return false;
      if (q) {
        const displayName = (renameMap[it.sha256] ?? it.fileName).toLowerCase();
        const repoPath = (it.reusedRepoRelPath ?? '').toLowerCase();
        const inName = displayName.includes(q) || repoPath.includes(q);
        const inGroups = groups.some((g) => g.toLowerCase().includes(q));
        const inFrames = (it.screenNames ?? []).some((n) => n.toLowerCase().includes(q));
        if (!inName && !inGroups && !inFrames) return false;
      }
      return true;
    });
  });

  const hasActiveFilter = $derived(
    screenFilter !== '__all__' || categoryFilter !== 'all' || searchQuery.trim().length > 0,
  );

  const totalRawAssets = $derived(
    (task.screens ?? [])
      .filter((s) => s.included !== false && s.frameRole !== 'reference')
      .reduce((sum, s) => sum + (s.assets?.length ?? 0), 0),
  );

  async function runInspect(): Promise<void> {
    if (!task.id) return;
    loading = true;
    inspectError = null;
    try {
      const res = await api<InspectAssetsResponse>(`/api/tasks/${task.id}/inspect-assets`, {
        method: 'POST',
        body: {
          screenId: exportScope === 'current' && screen ? screen.id : 'all',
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
      } else {
        if (res.detectedDirs?.iconDir && iconDir === 'src/assets/icon') {
          iconDir = useFeatureFolder && featureSlug.trim() ? joinSubdir(detIcon, slugifySegment(featureSlug)) : detIcon;
        }
        if (res.detectedDirs?.imageDir && imageDir === 'src/assets/images') {
          imageDir = useFeatureFolder && featureSlug.trim() ? joinSubdir(detImg, slugifySegment(featureSlug)) : detImg;
        }
      }
    } catch (err) {
      inspectError = errMessage(err);
      inspection = null;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (open) {
      lastSaved = [];
      screenFilter = '__all__';
      categoryFilter = 'all';
      searchQuery = '';
      void runInspect();
    }
  });

  function toggleScreenChip(groupName: string): void {
    screenFilter = screenFilter === groupName ? '__all__' : groupName;
  }

  function clearFilters(): void {
    screenFilter = '__all__';
    categoryFilter = 'all';
    searchQuery = '';
  }

  function toggleSkip(sha: string): void {
    skippedHashes = { ...skippedHashes, [sha]: !skippedHashes[sha] };
  }

  function setRename(sha: string, value: string): void {
    renameMap = { ...renameMap, [sha]: value };
  }

  async function runExport(): Promise<void> {
    if (exporting || selectedItems.length === 0) return;
    exporting = true;
    try {
      const skipList = Object.entries(skippedHashes)
        .filter(([, skipped]) => skipped)
        .map(([sha]) => sha);
      const cleanRenames: Record<string, string> = {};
      for (const [sha, name] of Object.entries(renameMap)) {
        if (name.trim()) cleanRenames[sha] = name.trim();
      }
      const res = await api<{
        ok: boolean;
        iconCount: number;
        imageCount: number;
        writtenCount: number;
        dedupedCount: number;
        reusedRepoCount: number;
        saved: ExportedAssetRecord[];
        task?: Task;
      }>(`/api/tasks/${task.id}/export-screen-assets`, {
        method: 'POST',
        body: {
          screenId: exportScope === 'current' && screen ? screen.id : 'all',
          iconDir: iconDir.trim(),
          imageDir: imageDir.trim(),
          addPrefix,
          reuseRepoAssets,
          currentColor,
          skipHashes: skipList,
          renameMap: cleanRenames,
        },
      });
      if (res.task) tasks.upsert(res.task);
      lastSaved = res.saved ?? [];
      onexported?.(lastSaved);
      const parts = [
        `ghi mới ${res.writtenCount}`,
        res.dedupedCount > 0 ? `gộp trùng ${res.dedupedCount} bản lặp` : '',
        res.reusedRepoCount > 0 ? `tái sử dụng ${res.reusedRepoCount} file sẵn trong Repo` : '',
      ].filter(Boolean);
      toasts.success(`Đã chuẩn hóa Assets: ${parts.join(' · ')}`, {
        category: 'figma',
        title: 'Xuất SVG/Assets chuẩn SHA-256',
      });
      await runInspect();
    } catch (err) {
      toasts.error(errMessage(err), { category: 'figma' });
    } finally {
      exporting = false;
    }
  }
  function itemRowTone(skipped: boolean, hasWarnings: boolean): string {
    if (skipped) return 'border-line/60 bg-surface/40 opacity-50';
    if (hasWarnings) return 'border-warning/40 bg-warning-soft/20';
    return 'border-line bg-surface-2/65';
  }
</script>

<Dialog
  {open}
  {onclose}
  label="Kiểm duyệt & Xuất SVG/Assets chuẩn vào Repo"
  class="flex max-h-[90vh] w-[840px] max-w-[95vw] flex-col overflow-hidden"
>
  <header class="flex shrink-0 items-center justify-between gap-3 border-b border-line px-5 py-3.5">
    <div class="flex min-w-0 items-center gap-2.5">
      <span class="flex size-8.5 shrink-0 items-center justify-center rounded-full border border-accent/45 bg-accent-soft text-orchid">
        <Layers size={15} aria-hidden="true" />
      </span>
      <div class="min-w-0">
        <h3 class="truncate text-[14px] font-semibold tracking-tight text-fg-strong">
          Kiểm duyệt &amp; Khử trùng SVG / Assets (SHA-256)
        </h3>
        <p class="truncate text-[11px] text-muted">
          Tự gộp icon trùng nhau giữa nhiều màn hình · Tự phát hiện &amp; tái sử dụng icon đã có trong Repo
        </p>
      </div>
    </div>
    <button
      type="button"
      aria-label="Đóng trình kiểm duyệt Assets"
      onclick={onclose}
      class="flex size-7.5 shrink-0 items-center justify-center rounded-full border border-line bg-surface-2/80 text-subtle transition-colors hover:text-fg-strong"
    >
      <X size={14} aria-hidden="true" />
    </button>
  </header>

  <div class="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto p-5">
    {#if !task.repoPath?.trim()}
      <div role="alert" class="flex items-center gap-2 rounded-[12px] border border-warning/40 bg-warning-soft px-3.5 py-2.5 text-[12px] text-warning">
        <AlertTriangle size={14} aria-hidden="true" class="shrink-0" />
        <span>Chưa chọn thư mục Repo đích. Hãy chọn Repo ở bước 3 trước khi ghi file vào dự án.</span>
      </div>
    {/if}

    <!-- Summary Strip -->
    {#if inspection}
      <div class="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <div class="clay-subcard px-3 py-2">
          <span class="block text-[10.5px] text-muted">Asset duy nhất</span>
          <span class="mt-0.5 block font-mono text-[16px] font-bold text-fg-strong tabular-nums">
            {inspection.uniqueCount}
            <span class="text-[11px] font-normal text-subtle">/ {inspection.totalRawCount} raw</span>
          </span>
        </div>
        <div class="clay-subcard px-3 py-2">
          <span class="block text-[10.5px] text-muted">Gộp trùng xuyên màn</span>
          <span class="mt-0.5 block font-mono text-[16px] font-bold text-orchid tabular-nums">
            -{inspection.dedupSavedCount}
          </span>
        </div>
        <div class="clay-subcard px-3 py-2">
          <span class="block text-[10.5px] text-muted">Trùng sẵn trong Repo</span>
          <span class="mt-0.5 block font-mono text-[16px] font-bold text-success tabular-nums">
            {inspection.reusedRepoCount}
          </span>
        </div>
        <div class="clay-subcard px-3 py-2">
          <span class="block text-[10.5px] text-muted">Cảnh báo SVG</span>
          <span class={cx('mt-0.5 block font-mono text-[16px] font-bold tabular-nums', inspection.warningCount > 0 ? 'text-warning' : 'text-fg-strong')}>
            {inspection.warningCount}
          </span>
        </div>
      </div>
    {/if}

    <!-- Scope & Target Folders -->
    <div class="clay-subcard flex flex-col gap-3 p-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="clay-well inline-flex rounded-full p-0.5 text-[11px]" role="group" aria-label="Phạm vi kiểm duyệt asset">
          <button
            type="button"
            onclick={() => {
              exportScope = 'all';
              screenFilter = '__all__';
              void runInspect();
            }}
            class={cx(
              'rounded-full px-3 py-1 font-medium whitespace-nowrap transition-colors',
              exportScope === 'all' ? 'glass-seg-active' : 'border border-transparent text-muted hover:text-fg-strong',
            )}
          >
            Tất cả màn bật ({totalRawAssets} raw)
          </button>
          {#if screen}
            <button
              type="button"
              onclick={() => {
                exportScope = 'current';
                screenFilter = '__all__';
                void runInspect();
              }}
              class={cx(
                'rounded-full px-3 py-1 font-medium whitespace-nowrap transition-colors',
                exportScope === 'current' ? 'glass-seg-active' : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              Màn đang xem ({screen.assets?.length ?? 0})
            </button>
          {/if}
        </div>

        <Button size="xs" variant="ghost" icon={RefreshCw} loading={loading} onclick={runInspect}>
          Quét lại SHA-256
        </Button>
      </div>

      <!-- Feature-Scoped Export Bar -->
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-[10px] border border-line/80 bg-surface/55 px-3 py-2">
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onclick={() => applyFeatureFolderMode(!useFeatureFolder, featureSlug)}
            class={cx(
              'inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors',
              useFeatureFolder
                ? 'border-accent/65 bg-accent-soft text-lavender'
                : 'border-line bg-surface-2/80 text-muted hover:text-fg-strong',
            )}
          >
            <Folder size={12} aria-hidden="true" />
            Chia theo thư mục Feature: {useFeatureFolder ? 'Bật' : 'Tắt (gộp gốc)'}
          </button>

          {#if useFeatureFolder}
            <div class="flex items-center gap-1.5">
              <span class="text-[10.5px] text-subtle">Tên thư mục:</span>
              <input
                type="text"
                value={featureSlug}
                oninput={(e) => {
                  featureSlug = e.currentTarget.value;
                  applyFeatureFolderMode(true, featureSlug);
                }}
                placeholder="VD: subscription-package"
                aria-label="Tên thư mục con theo feature"
                class="ctl h-7 w-[190px] px-2 font-mono text-[11px]"
              />
            </div>
          {/if}
        </div>

        <span class="text-[10px] text-subtle">
          {useFeatureFolder && slugifySegment(featureSlug)
            ? `File mới → .../${slugifySegment(featureSlug)}/ (vẫn tự tái sử dụng icon có sẵn toàn Repo)`
            : 'File mới ghi ở thư mục gốc (hoặc bấm chip thư mục con bên dưới)'}
        </span>
      </div>

      <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        <div class="flex flex-col gap-1.5">
          <Field label="Thư mục Icon (SVG ≤ 64px)">
            <Input mono inputSize="sm" bind:value={iconDir} placeholder="src/assets/icon" />
          </Field>
          <div class="flex flex-wrap items-center gap-1">
            <button
              type="button"
              onclick={() => pickSubdir('icon', '')}
              class={cx(
                'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                iconDir.replace(/\/+$/, '') === baseIconDir
                  ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                  : 'border-line bg-surface/80 text-muted hover:text-fg-strong',
              )}
            >
              / (gốc)
            </button>
            {#if cleanSlug && !orderedIconSubs.includes(cleanSlug)}
              <button
                type="button"
                onclick={() => pickSubdir('icon', cleanSlug)}
                class={cx(
                  'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                  iconDir.replace(/\/+$/, '') === joinSubdir(baseIconDir, cleanSlug)
                    ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                    : 'border-accent/35 bg-accent-soft/30 text-orchid hover:border-accent',
                )}
                title={`Tạo & xuất vào ${joinSubdir(baseIconDir, cleanSlug)}`}
              >
                + {cleanSlug}
              </button>
            {/if}
            {#each (showAllIconSubdirs ? orderedIconSubs : orderedIconSubs.slice(0, 6)) as sub (sub)}
              {@const active = iconDir.replace(/\/+$/, '') === joinSubdir(baseIconDir, sub)}
              <button
                type="button"
                onclick={() => pickSubdir('icon', sub)}
                class={cx(
                  'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                  active
                    ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                    : 'border-line bg-surface/80 text-muted hover:border-accent/45 hover:text-fg-strong',
                )}
              >
                {sub}
              </button>
            {/each}
            {#if orderedIconSubs.length > 6}
              <button
                type="button"
                onclick={() => (showAllIconSubdirs = !showAllIconSubdirs)}
                class="rounded-full px-1.5 py-0.5 text-[9.5px] font-medium text-orchid hover:underline"
              >
                {showAllIconSubdirs ? 'Thu gọn' : `+${orderedIconSubs.length - 6} nữa`}
              </button>
            {/if}
          </div>
        </div>

        <div class="flex flex-col gap-1.5">
          <Field label="Thư mục Ảnh / Illustration (PNG / SVG lớn)">
            <Input mono inputSize="sm" bind:value={imageDir} placeholder="src/assets/images" />
          </Field>
          <div class="flex flex-wrap items-center gap-1">
            <button
              type="button"
              onclick={() => pickSubdir('image', '')}
              class={cx(
                'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                imageDir.replace(/\/+$/, '') === baseImageDir
                  ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                  : 'border-line bg-surface/80 text-muted hover:text-fg-strong',
              )}
            >
              / (gốc)
            </button>
            {#if cleanSlug && !orderedImageSubs.includes(cleanSlug)}
              <button
                type="button"
                onclick={() => pickSubdir('image', cleanSlug)}
                class={cx(
                  'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                  imageDir.replace(/\/+$/, '') === joinSubdir(baseImageDir, cleanSlug)
                    ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                    : 'border-accent/35 bg-accent-soft/30 text-orchid hover:border-accent',
                )}
                title={`Tạo & xuất vào ${joinSubdir(baseImageDir, cleanSlug)}`}
              >
                + {cleanSlug}
              </button>
            {/if}
            {#each (showAllImageSubdirs ? orderedImageSubs : orderedImageSubs.slice(0, 6)) as sub (sub)}
              {@const active = imageDir.replace(/\/+$/, '') === joinSubdir(baseImageDir, sub)}
              <button
                type="button"
                onclick={() => pickSubdir('image', sub)}
                class={cx(
                  'rounded-full border px-2 py-0.5 font-mono text-[9.5px] transition-colors',
                  active
                    ? 'border-accent/65 bg-accent-soft text-lavender font-semibold'
                    : 'border-line bg-surface/80 text-muted hover:border-accent/45 hover:text-fg-strong',
                )}
              >
                {sub}
              </button>
            {/each}
            {#if orderedImageSubs.length > 6}
              <button
                type="button"
                onclick={() => (showAllImageSubdirs = !showAllImageSubdirs)}
                class="rounded-full px-1.5 py-0.5 text-[9.5px] font-medium text-orchid hover:underline"
              >
                {showAllImageSubdirs ? 'Thu gọn' : `+${orderedImageSubs.length - 6} nữa`}
              </button>
            {/if}
          </div>
        </div>
      </div>

      <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
        <Toggle
          bind:checked={reuseRepoAssets}
          label="Tái sử dụng file trong Repo"
          description="Trùng SHA-256 sẽ không ghi bản mới"
        />
        <Toggle
          bind:checked={addPrefix}
          label="Tiền tố ic_ / img_"
          description="Chuẩn đặt tên Viettel OA"
          onchange={() => void runInspect()}
        />
        <Toggle
          bind:checked={currentColor}
          label="currentColor đơn sắc"
          description="Cho icon đổi màu theo CSS"
          onchange={() => void runInspect()}
        />
      </div>
    </div>

    <!-- Asset List Table -->
    {#if inspectError}
      <div role="alert" class="flex items-center justify-between gap-2 rounded-[12px] border border-danger/40 bg-danger-soft/80 px-3.5 py-2.5 text-[12px] text-danger">
        <span class="truncate">{inspectError}</span>
        <Button size="xs" variant="secondary" icon={RefreshCw} onclick={runInspect}>Thử lại</Button>
      </div>
    {:else if loading && !inspection}
      <div class="clay-well py-10 text-center text-[12px] text-muted">
        Đang tối ưu SVG, tính SHA-256 và đối chiếu thư mục Repo…
      </div>
    {:else if items.length === 0}
      <div class="clay-well flex flex-col items-center justify-center gap-2 py-10 text-center text-[12px] text-muted">
        <ImageIcon size={22} aria-hidden="true" class="text-subtle opacity-60" />
        <span>Chưa có asset nào trong các màn hình đang bật.</span>
      </div>
    {:else}
      <div class="flex flex-col gap-2">
        <!-- Screen & Category Filter Bar -->
        <div class="flex flex-wrap items-center gap-2">
          <div class="relative min-w-[170px] flex-1">
            <Search size={13} aria-hidden="true" class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-subtle" />
            <input
              type="search"
              bind:value={searchQuery}
              placeholder="Tìm tên SVG hoặc tên màn hình…"
              aria-label="Tìm tên SVG hoặc tên màn hình"
              class="ctl h-8 w-full pr-2.5 pl-8 text-[11.5px]"
            />
          </div>

          {#if screenOptions.length > 0}
            <div class="relative flex items-center">
              <Filter size={12} aria-hidden="true" class="pointer-events-none absolute left-2.5 text-orchid" />
              <select
                bind:value={screenFilter}
                aria-label="Lọc asset theo màn hình"
                class="ctl h-8 max-w-[260px] cursor-pointer pr-7 pl-7.5 text-[11.5px] font-medium"
              >
                <option value="__all__">Tất cả màn hình ({items.length})</option>
                {#if sharedAcrossScreensCount > 0}
                  <option value="__shared__">Dùng chung ≥ 2 màn ({sharedAcrossScreensCount})</option>
                {/if}
                {#each screenOptions as opt (opt.name)}
                  <option value={opt.name}>{opt.name} ({opt.count})</option>
                {/each}
              </select>
            </div>
          {/if}

          <div class="clay-well inline-flex rounded-full p-0.5 text-[10.5px]" role="group" aria-label="Lọc loại asset">
            <button
              type="button"
              onclick={() => (categoryFilter = 'all')}
              class={cx(
                'rounded-full px-2.5 py-1 font-medium whitespace-nowrap transition-colors',
                categoryFilter === 'all' ? 'glass-seg-active' : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              Tất cả
            </button>
            <button
              type="button"
              onclick={() => (categoryFilter = 'icon')}
              class={cx(
                'rounded-full px-2.5 py-1 font-medium whitespace-nowrap transition-colors',
                categoryFilter === 'icon' ? 'glass-seg-active' : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              Icon ({inspection?.iconCount ?? 0})
            </button>
            <button
              type="button"
              onclick={() => (categoryFilter = 'image')}
              class={cx(
                'rounded-full px-2.5 py-1 font-medium whitespace-nowrap transition-colors',
                categoryFilter === 'image' ? 'glass-seg-active' : 'border border-transparent text-muted hover:text-fg-strong',
              )}
            >
              Ảnh ({inspection?.imageCount ?? 0})
            </button>
            {#if (inspection?.warningCount ?? 0) > 0}
              <button
                type="button"
                onclick={() => (categoryFilter = 'warning')}
                class={cx(
                  'rounded-full px-2.5 py-1 font-medium whitespace-nowrap transition-colors',
                  categoryFilter === 'warning' ? 'glass-seg-active' : 'border border-transparent text-warning hover:text-fg-strong',
                )}
              >
                Cảnh báo ({inspection?.warningCount})
              </button>
            {/if}
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-1 text-[11px] text-muted">
          <span>
            {#if hasActiveFilter}
              Đang hiện <strong class="text-fg-strong">{visibleItems.length}</strong>/{items.length} file · Đã chọn xuất {selectedItems.length}
            {:else}
              Chọn {selectedItems.length}/{items.length} file duy nhất (có thể sửa tên trực tiếp · bấm chip màn hình để lọc)
            {/if}
          </span>
          <div class="flex items-center gap-3">
            {#if hasActiveFilter}
              <button
                type="button"
                onclick={clearFilters}
                class="inline-flex items-center gap-1 text-[10.5px] font-medium text-orchid hover:underline"
              >
                <X size={10.5} aria-hidden="true" /> Xóa bộ lọc
              </button>
            {/if}
            {#if Object.values(skippedHashes).some(Boolean) || Object.values(renameMap).some((v) => v.trim())}
              <button
                type="button"
                onclick={() => {
                  skippedHashes = {};
                  renameMap = {};
                }}
                class="inline-flex items-center gap-1 text-[10.5px] font-medium text-orchid hover:underline"
              >
                <RotateCcw size={10.5} aria-hidden="true" /> Khôi phục mặc định
              </button>
            {/if}
          </div>
        </div>

        {#if visibleItems.length === 0}
          <div class="clay-well flex flex-col items-center justify-center gap-2 py-8 text-center text-[12px] text-muted">
            <Filter size={18} aria-hidden="true" class="text-subtle opacity-65" />
            <span>Không có SVG/Asset nào khớp bộ lọc hiện tại.</span>
            <Button size="xs" variant="secondary" onclick={clearFilters}>Hiển thị tất cả</Button>
          </div>
        {:else}
          <div class="flex max-h-[340px] flex-col gap-1.5 overflow-y-auto pr-0.5">
            {#each visibleItems as it (it.sha256)}
              {@const skipped = !!skippedHashes[it.sha256]}
              {@const groups = itemGroups(it)}
              {@const previewUrl = taskFileUrl(task.id, `screens/${it.sampleScreenId}/assets/${it.sampleFileName}`)}
              <div
                class={cx(
                  'flex flex-wrap items-center gap-2.5 rounded-[12px] border px-3 py-2 transition-colors',
                  itemRowTone(skipped, it.warnings.length > 0),
                )}
              >
                <input
                  type="checkbox"
                  checked={!skipped}
                  onchange={() => toggleSkip(it.sha256)}
                  aria-label={`Chọn xuất ${it.fileName}`}
                  class="h-4 w-4 shrink-0 cursor-pointer accent-accent"
                />

                <span class="flex size-9 shrink-0 items-center justify-center rounded-[9px] border border-line bg-surface p-1">
                  <img src={previewUrl} alt={it.fileName} loading="lazy" class="max-h-full max-w-full object-contain" />
                </span>

                <div class="min-w-[200px] flex-1">
                  {#if it.reusedRepoRelPath && reuseRepoAssets}
                    <div class="flex items-center gap-1.5">
                      <span class="truncate font-mono text-[11.5px] font-semibold text-success" title={it.reusedRepoRelPath}>
                        {it.reusedRepoRelPath}
                      </span>
                    </div>
                  {:else}
                    <input
                      type="text"
                      value={renameMap[it.sha256] ?? it.fileName}
                      oninput={(e) => setRename(it.sha256, e.currentTarget.value)}
                      disabled={skipped}
                      aria-label={`Tên file xuất cho ${it.fileName}`}
                      class="ctl h-7 w-full px-2 font-mono text-[11.5px]"
                    />
                  {/if}
                  <div class="mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-subtle">
                    <span class="uppercase">{it.category === 'icon' ? 'Icon' : 'Image'} · {it.kind}</span>
                    {#if it.width && it.height}
                      <span>· {Math.round(it.width)}×{Math.round(it.height)}px</span>
                    {/if}
                    <span>· {formatKb(it.sizeBytes)}</span>
                    {#if it.occurrences > 1}
                      <span
                        class="rounded-full border border-accent/35 bg-accent-soft px-1.5 font-mono text-[9.5px] font-semibold text-lavender"
                        title={`Dùng trong ${it.occurrences} frame:\n${it.screenNames.join('\n')}`}
                      >
                        ×{it.occurrences} frame → 1 file
                      </span>
                    {/if}
                    {#if it.reusedRepoRelPath && reuseRepoAssets}
                      <span class="inline-flex items-center gap-0.5 rounded-full border border-success/40 bg-success-soft px-1.5 text-[9.5px] font-semibold text-success">
                        <FolderGit2 size={9.5} aria-hidden="true" /> Có sẵn trong Repo
                      </span>
                    {/if}
                  </div>
                  {#if groups.length > 0}
                    <div class="mt-1.5 flex flex-wrap items-center gap-1" title={`Các frame chứa asset này:\n${it.screenNames.join('\n')}`}>
                      {#each groups.slice(0, 4) as grp (grp)}
                        {@const isActiveChip = screenFilter === grp}
                        <button
                          type="button"
                          onclick={() => toggleScreenChip(grp)}
                          title={isActiveChip ? `Bỏ lọc màn "${grp}"` : `Lọc tất cả asset thuộc màn "${grp}"`}
                          class={cx(
                            'inline-flex max-w-[210px] items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium transition-colors',
                            isActiveChip
                              ? 'border-accent bg-accent-soft text-fg-strong'
                              : 'border-line bg-surface/80 text-muted hover:border-accent/50 hover:text-fg-strong',
                          )}
                        >
                          <Monitor size={9.5} aria-hidden="true" class="shrink-0 text-orchid" />
                          <span class="truncate">{grp}</span>
                        </button>
                      {/each}
                      {#if groups.length > 4}
                        <span
                          class="rounded-full border border-line bg-surface/70 px-1.5 py-0.5 font-mono text-[9.5px] text-subtle"
                          title={groups.slice(4).join(', ')}
                        >
                          +{groups.length - 4} màn
                        </span>
                      {/if}
                    </div>
                  {/if}
                  {#if it.warnings.length > 0}
                    <p class="mt-1 flex items-center gap-1 text-[10.5px] text-warning">
                      <AlertTriangle size={10.5} aria-hidden="true" class="shrink-0" />
                      <span>{it.warnings.join(' · ')}</span>
                    </p>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    {#if lastSaved.length > 0}
      <div class="clay-subcard flex flex-col gap-1.5 border-success/35 p-3">
        <span class="inline-flex items-center gap-1.5 text-[11.5px] font-semibold text-success">
          <CheckCircle2 size={13} aria-hidden="true" />
          Đã chuẩn hóa {lastSaved.length} đường dẫn asset (bấm để copy):
        </span>
        <div class="flex max-h-[120px] flex-wrap gap-1.5 overflow-y-auto">
          {#each lastSaved as ex (ex.relPath)}
            <button
              type="button"
              onclick={() => {
                void copyText(ex.relPath);
                toasts.show(`Đã copy ${ex.relPath}`);
              }}
              class="inline-flex items-center gap-1 rounded-full border border-line bg-surface px-2.5 py-0.5 font-mono text-[10.5px] text-fg transition-colors hover:border-accent/55 hover:text-fg-strong"
            >
              {#if ex.reusedFromRepo}
                <Check size={10} aria-hidden="true" class="text-success" />
              {/if}
              <span>{ex.relPath}</span>
              <Copy size={9.5} aria-hidden="true" class="text-subtle" />
            </button>
          {/each}
        </div>
      </div>
    {/if}
  </div>

  <footer class="flex shrink-0 items-center justify-between gap-2.5 border-t border-line bg-surface/80 px-5 py-3">
    <span class="text-[11px] text-muted">
      {inspection ? `${selectedItems.length} file duy nhất · ${inspection.dedupSavedCount} bản lặp được khử trùng` : 'Sẵn sàng kiểm duyệt'}
    </span>
    <div class="flex items-center gap-2">
      <Button size="sm" variant="ghost" onclick={onclose}>Đóng</Button>
      <Button
        size="sm"
        variant="primary"
        icon={Download}
        loading={exporting}
        disabled={!task.repoPath?.trim() || selectedItems.length === 0}
        onclick={runExport}
      >
        {exporting ? 'Đang xuất chuẩn SHA-256…' : `Xuất ${selectedItems.length} asset vào Repo`}
      </Button>
    </div>
  </footer>
</Dialog>
