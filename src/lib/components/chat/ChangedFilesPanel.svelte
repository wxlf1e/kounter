<script lang="ts">
  import { Columns2, ExternalLink, FileCode2, Pencil, RefreshCw, RotateCcw } from '@lucide/svelte';
  import { api } from '../../api';
  import { tasks } from '../../stores/tasks.svelte';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type { RepoChangedFile, RepoDiffResponse } from '../../types';
  import { cx, errMessage } from '../../utils';

  interface Props {
    taskId: string;
    repoPath: string;
    refreshSignal?: number;
    onCountChange?: (count: number) => void;
  }

  let { taskId, repoPath, refreshSignal = 0, onCountChange }: Props = $props();

  let loading = $state(false);
  let reverting = $state<string | null>(null);
  let error = $state('');
  let files = $state<RepoChangedFile[]>([]);
  let selectedFile = $state<string | null>(null);
  let diffText = $state('');
  let sideBySide = $state(false);

  const diffLines = $derived(diffText ? diffText.split('\n') : []);

  interface SplitRow {
    left: string;
    leftKind: 'ctx' | 'del' | 'meta' | 'empty';
    right: string;
    rightKind: 'ctx' | 'add' | 'meta' | 'empty';
  }

  const splitRows = $derived.by<SplitRow[]>(() => {
    const out: SplitRow[] = [];
    let i = 0;
    while (i < diffLines.length) {
      const ln = diffLines[i];
      if (ln.startsWith('---') || ln.startsWith('+++') || ln.startsWith('@@') || ln.startsWith('diff ')) {
        out.push({ left: ln, leftKind: 'meta', right: ln, rightKind: 'meta' });
        i++;
        continue;
      }
      if (ln.startsWith('-')) {
        const dels: string[] = [];
        const adds: string[] = [];
        while (i < diffLines.length && diffLines[i].startsWith('-') && !diffLines[i].startsWith('---')) {
          dels.push(diffLines[i].slice(1));
          i++;
        }
        while (i < diffLines.length && diffLines[i].startsWith('+') && !diffLines[i].startsWith('+++')) {
          adds.push(diffLines[i].slice(1));
          i++;
        }
        const n = Math.max(dels.length, adds.length);
        for (let k = 0; k < n; k++) {
          out.push({
            left: dels[k] ?? '',
            leftKind: k < dels.length ? 'del' : 'empty',
            right: adds[k] ?? '',
            rightKind: k < adds.length ? 'add' : 'empty',
          });
        }
        continue;
      }
      if (ln.startsWith('+')) {
        out.push({ left: '', leftKind: 'empty', right: ln.slice(1), rightKind: 'add' });
        i++;
        continue;
      }
      const txt = ln.startsWith(' ') ? ln.slice(1) : ln;
      out.push({ left: txt, leftKind: 'ctx', right: txt, rightKind: 'ctx' });
      i++;
    }
    return out;
  });

  async function fetchDiff(target?: string | null): Promise<void> {
    loading = true;
    error = '';
    try {
      const qs = target ? `?file=${encodeURIComponent(target)}` : '';
      const res = await api<RepoDiffResponse>(
        `/api/tasks/${encodeURIComponent(taskId)}/changed-files-diff${qs}`,
      );
      files = res.files ?? [];
      selectedFile = res.selectedFile ?? null;
      diffText = res.diff ?? '';
      onCountChange?.(files.length);
    } catch (err) {
      error = errMessage(err);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void taskId;
    void refreshSignal;
    void fetchDiff(selectedFile);
  });

  function statusTag(status: string): { label: string; cls: string } {
    switch (status) {
      case 'added':
      case 'untracked':
        return { label: 'A', cls: 'text-success' };
      case 'deleted':
        return { label: 'D', cls: 'text-danger' };
      case 'renamed':
        return { label: 'R', cls: 'text-info' };
      default:
        return { label: 'M', cls: 'text-warning' };
    }
  }

  function diffLineClass(line: string): string {
    if (line.startsWith('+++') || line.startsWith('---')) return 'text-muted font-semibold';
    if (line.startsWith('@@')) return 'bg-surface-2/80 text-info';
    if (line.startsWith('+')) return 'bg-success-soft/55 text-success';
    if (line.startsWith('-')) return 'bg-danger-soft/55 text-danger';
    return 'text-fg/85';
  }

  function splitCellClass(kind: SplitRow['leftKind'] | SplitRow['rightKind']): string {
    if (kind === 'meta') return 'bg-surface-2/70 text-info';
    if (kind === 'del') return 'bg-danger-soft/55 text-danger';
    if (kind === 'add') return 'bg-success-soft/55 text-success';
    if (kind === 'empty') return 'bg-bg/40 text-muted/40';
    return 'text-fg/85';
  }

  function openInExternalEditor(rel: string): void {
    if (!repoPath || !rel) return;
    const abs = `${repoPath.replace(/\/$/, '')}/${rel.replace(/^\//, '')}`;
    void tasks.openPath(abs, true);
  }

  function openInWorkbench(rel: string): void {
    if (!rel) return;
    ui.openCodeFile(rel);
  }

  async function revertFile(rel: string): Promise<void> {
    if (!rel || reverting) return;
    const ok = await ui.confirm({
      title: `Revert thay đổi trong "${rel.split('/').pop()}"?`,
      message: `Mọi thay đổi chưa commit của "${rel}" sẽ được hoàn tác về bản HEAD (hoặc xóa nếu là file mới chưa tracked).`,
      confirmLabel: 'Revert file',
      danger: true,
    });
    if (!ok) return;
    reverting = rel;
    try {
      await api(`/api/tasks/${encodeURIComponent(taskId)}/revert-file`, {
        method: 'POST',
        body: { path: rel },
      });
      toasts.success(`Đã revert "${rel}"`);
      if (selectedFile === rel) selectedFile = null;
      await fetchDiff(null);
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Revert thất bại' });
    } finally {
      reverting = null;
    }
  }
</script>

<div class="flex h-full min-h-0 w-full flex-col overflow-hidden bg-bg">
  <!-- Header Bar -->
  <div class="flex shrink-0 items-center justify-between gap-2 border-b border-line/70 px-4 py-2 font-mono text-[11px] text-muted">
    <span>
      {files.length === 0 ? 'Working tree sạch — chưa có file nào thay đổi' : `${files.length} file đang thay đổi trong repo`}
    </span>
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        onclick={() => (sideBySide = !sideBySide)}
        title="Chuyển chế độ xem Unified / Side-by-side"
        class={cx(
          'inline-flex items-center gap-1 rounded-[4px] border px-2 py-0.5 text-[10.5px] transition-colors',
          sideBySide
            ? 'border-line-strong bg-surface-2 text-fg-strong'
            : 'border-line bg-surface text-muted hover:text-fg-strong',
        )}
      >
        <Columns2 size={11} />
        <span>{sideBySide ? 'Split' : 'Unified'}</span>
      </button>
      <button
        type="button"
        onclick={() => void fetchDiff(selectedFile)}
        disabled={loading}
        aria-label="Làm mới danh sách file thay đổi"
        class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-surface px-2 py-0.5 text-[10.5px] text-fg hover:bg-surface-2"
      >
        <RefreshCw size={11} class={loading ? 'animate-spin' : ''} />
        <span>Làm mới</span>
      </button>
    </div>
  </div>

  {#if error}
    <div role="alert" class="p-4 font-mono text-[12px] text-danger">{error}</div>
  {:else if files.length === 0}
    <div class="flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center text-muted">
      <FileCode2 size={24} class="opacity-45" />
      <p class="font-mono text-[12px]">Chưa có file nào được chỉnh sửa bởi {ui.agentLabel} trong repo này.</p>
    </div>
  {:else}
    <div class="flex min-h-0 flex-1 flex-col overflow-hidden md:flex-row">
      <!-- File List -->
      <div class="flex max-h-[180px] w-full shrink-0 flex-col divide-y divide-line/60 overflow-y-auto border-b border-line md:max-h-none md:w-[220px] md:border-r md:border-b-0">
        {#each files as f (f.relPath)}
          {@const st = statusTag(f.status)}
          {@const active = selectedFile === f.relPath}
          <button
            type="button"
            onclick={() => void fetchDiff(f.relPath)}
            class={cx(
              'flex items-center justify-between gap-2 px-3 py-2 text-left font-mono text-[11px] transition-colors',
              active ? 'bg-surface-2 text-fg-strong' : 'text-fg hover:bg-surface',
            )}
          >
            <span class="flex min-w-0 items-center gap-1.5">
              <span class={cx('w-3 shrink-0 font-semibold', st.cls)}>{st.label}</span>
              <span class="truncate" title={f.relPath}>{f.relPath.split('/').pop()}</span>
            </span>
            <span class="flex shrink-0 items-center gap-1 text-[10px] tabular-nums">
              {#if f.additions > 0}<span class="text-success">+{f.additions}</span>{/if}
              {#if f.deletions > 0}<span class="text-danger">-{f.deletions}</span>{/if}
            </span>
          </button>
        {/each}
      </div>

      <!-- Diff Preview -->
      <div class="flex min-h-0 flex-1 flex-col overflow-hidden">
        {#if selectedFile}
          {@const curRel = selectedFile}
          <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-line/70 bg-surface px-3 py-1.5 font-mono text-[11px]">
            <span class="min-w-0 flex-1 truncate text-fg-strong" title={curRel}>{curRel}</span>
            <div class="flex shrink-0 items-center gap-1">
              <button
                type="button"
                onclick={() => openInWorkbench(curRel)}
                class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-[10.5px] text-fg hover:bg-surface-2"
              >
                <Pencil size={10.5} />
                <span>Sửa tại chỗ</span>
              </button>
              <button
                type="button"
                disabled={reverting === curRel}
                onclick={() => void revertFile(curRel)}
                class="inline-flex items-center gap-1 rounded-[4px] border border-danger/45 bg-danger-soft/70 px-2 py-0.5 text-[10.5px] text-danger hover:bg-danger/20 disabled:opacity-50"
              >
                <RotateCcw size={10.5} />
                <span>Revert</span>
              </button>
              <button
                type="button"
                onclick={() => openInExternalEditor(curRel)}
                title="Mở bằng ứng dụng ngoài / Finder"
                aria-label="Mở bằng ứng dụng ngoài"
                class="inline-flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:text-fg-strong"
              >
                <ExternalLink size={10.5} />
              </button>
            </div>
          </div>

          <div class="min-h-0 flex-1 overflow-auto p-3 pb-44">
            {#if diffLines.length === 0}
              <p class="font-mono text-[11.5px] text-muted">(Không có diff văn bản — file nhị phân hoặc chưa đổi nội dung)</p>
            {:else if sideBySide}
              <div class="lh-code-block overflow-x-auto font-mono text-[11px] leading-[1.5]">
                <div class="grid min-w-[640px] grid-cols-2 divide-x divide-line/60">
                  <div class="flex flex-col">
                    {#each splitRows as row, ri (ri)}
                      <div class={cx('min-h-[1.5em] px-2 whitespace-pre', splitCellClass(row.leftKind))}>
                        {row.left || ' '}
                      </div>
                    {/each}
                  </div>
                  <div class="flex flex-col">
                    {#each splitRows as row, ri (ri)}
                      <div class={cx('min-h-[1.5em] px-2 whitespace-pre', splitCellClass(row.rightKind))}>
                        {row.right || ' '}
                      </div>
                    {/each}
                  </div>
                </div>
              </div>
            {:else}
              <div class="lh-code-block overflow-x-auto font-mono text-[11.5px] leading-[1.55]">
                {#each diffLines as ln, li (li)}
                  <div class={cx('px-2.5 whitespace-pre', diffLineClass(ln))}>{ln || ' '}</div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}
</div>
