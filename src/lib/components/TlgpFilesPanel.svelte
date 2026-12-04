<script lang="ts">
  import {
    AlertTriangle,
    ChevronDown,
    FileCode2,
    FileText,
    FolderSearch,
    RefreshCw,
    SquareArrowOutUpRight,
  } from '@lucide/svelte';
  import FileRow from '../components/ui/FileRow.svelte';
  import IconButton from '../components/ui/IconButton.svelte';
  import Skeleton from '../components/ui/Skeleton.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import type { ToolFile } from '../types';
  import { formatDateTime, formatKb } from '../utils';

  interface Props {
    files: ToolFile[];
    loading: boolean;
    error?: string | null;
    onrefresh: () => void;
    onopenskill?: () => void;
  }

  let { files, loading, error = null, onrefresh, onopenskill }: Props = $props();

  const docxFiles = $derived(
    files.filter((f) => (f.kind || '').toLowerCase() === 'docx' || f.name.toLowerCase().endsWith('.docx')),
  );
  const otherFiles = $derived(
    files.filter((f) => !((f.kind || '').toLowerCase() === 'docx' || f.name.toLowerCase().endsWith('.docx'))),
  );

  function parentFolderLabel(absPath: string): string {
    const parts = absPath.replace(/\\/g, '/').split('/').filter(Boolean);
    const parent = parts.length >= 2 ? parts[parts.length - 2] : '';
    return parent && parent !== 'tlgp' ? `${parent}/` : '';
  }
</script>

<div class="flex flex-col gap-3">
  <div class="flex items-center justify-between gap-2">
    <div class="flex items-center gap-2">
      <FileText size={13.5} aria-hidden="true" class="text-orchid" />
      <span class="text-[12.5px] font-semibold text-fg-strong">
        Tài liệu Word đã xuất ({docxFiles.length})
      </span>
      {#if otherFiles.length > 0}
        <span class="rounded-full border border-line bg-surface-2 px-2 py-0.5 font-mono text-[10px] text-subtle">
          +{otherFiles.length} spec
        </span>
      {/if}
    </div>
    <div class="flex items-center gap-0.5">
      {#if onopenskill}
        <IconButton size="sm" icon={FileText} label="Mở quy chuẩn SKILL.md" onclick={onopenskill} />
      {/if}
      <IconButton size="sm" icon={RefreshCw} label="Làm mới danh sách" onclick={onrefresh} />
    </div>
  </div>

  {#if loading && files.length === 0}
    <Skeleton lines={2} />
  {:else if error && files.length === 0}
    <div role="alert" class="flex items-center justify-between gap-2 rounded-ctl border border-danger/40 bg-danger-soft/80 px-3 py-2.5 text-[11.5px] text-danger">
      <span class="flex min-w-0 items-center gap-1.5">
        <AlertTriangle size={13} aria-hidden="true" class="shrink-0" />
        <span class="truncate" title={error}>Không tải được danh sách TLGP: {error}</span>
      </span>
      <button
        type="button"
        onclick={onrefresh}
        class="inline-flex h-6.5 shrink-0 items-center gap-1 rounded-[8px] border border-danger/45 bg-surface px-2 text-[11px] font-medium text-fg-strong hover:border-danger"
      >
        <RefreshCw size={10.5} aria-hidden="true" /> Thử lại
      </button>
    </div>
  {:else if files.length === 0}
    <div class="rounded-ctl border border-dashed border-line bg-surface-2/30 px-4 py-6 text-center text-[11.5px] text-subtle">
      Chưa có file <code class="font-mono text-muted">.docx</code> hay <code class="font-mono text-muted">spec.json</code> nào.
    </div>
  {:else}
    {#if docxFiles.length > 0}
      <div class="flex flex-col gap-1.5">
        {#each docxFiles as f, idx (f.absPath)}
          {@const folder = parentFolderLabel(f.absPath)}
          <FileRow
            name={f.name}
            active={idx === 0}
            title={f.absPath}
            meta={[
              idx === 0 ? 'Mới nhất' : '',
              folder,
              formatKb(f.sizeBytes),
              formatDateTime(f.updatedAt),
            ]
              .filter(Boolean)
              .join(' · ')}
          >
            {#snippet actions()}
              <IconButton size="sm" icon={SquareArrowOutUpRight} label="Mở file Word" onclick={() => tasks.openPath(f.absPath, false)} />
              <IconButton size="sm" icon={FolderSearch} label="Hiện trong Finder" onclick={() => tasks.openPath(f.absPath, true)} />
            {/snippet}
          </FileRow>
        {/each}
      </div>
    {:else}
      <div class="rounded-ctl border border-dashed border-line bg-surface-2/25 px-3 py-2.5 text-[11.5px] text-subtle">
        Chưa xuất file Word <code class="font-mono text-muted">.docx</code> nào.
      </div>
    {/if}

    {#if otherFiles.length > 0}
      <details class="group rounded-[14px] border border-line bg-surface-2/40" open={docxFiles.length === 0}>
        <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3 py-2 text-[11.5px] font-medium text-muted select-none hover:text-fg-strong">
          <span class="flex items-center gap-1.5">
            <FileCode2 size={12.5} aria-hidden="true" class="text-subtle" />
            Tệp kỹ thuật nội bộ ({otherFiles.length} spec.json)
          </span>
          <ChevronDown size={13} aria-hidden="true" class="text-subtle transition-transform group-open:rotate-180" />
        </summary>
        <div class="flex flex-col gap-1.5 border-t border-line px-2.5 py-2.5">
          {#each otherFiles as f (f.absPath)}
            {@const folder = parentFolderLabel(f.absPath)}
            <FileRow
              name={f.name}
              icon={FileCode2}
              title={f.absPath}
              meta={[folder, (f.kind || 'spec').toUpperCase(), formatKb(f.sizeBytes), formatDateTime(f.updatedAt)].filter(Boolean).join(' · ')}
            >
              {#snippet actions()}
                <IconButton size="sm" icon={SquareArrowOutUpRight} label="Mở tệp" onclick={() => tasks.openPath(f.absPath, false)} />
                <IconButton size="sm" icon={FolderSearch} label="Hiện trong Finder" onclick={() => tasks.openPath(f.absPath, true)} />
              {/snippet}
            </FileRow>
          {/each}
        </div>
      </details>
    {/if}
  {/if}
</div>
