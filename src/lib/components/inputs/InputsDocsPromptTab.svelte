<script lang="ts">
  import { ArrowLeft, ArrowRight, FileCode, FileText, Link2, Upload, X } from '@lucide/svelte';
  import { tasks } from '../../stores/tasks.svelte';
  import type { DocCategory, DocFile, Task } from '../../types';
  import { cx, formatKb, isImeComposing } from '../../utils';
  import Button from '../ui/Button.svelte';
  import Input from '../ui/Input.svelte';
  import Tabs from '../ui/Tabs.svelte';
  import Textarea from '../ui/Textarea.svelte';
  import { ui } from '../../stores/ui.svelte';

  type DocTab = 'tlnv' | 'api' | 'prompt';

  interface Props {
    task: Task;
    docTab: DocTab;
    tlnvFiles: DocFile[];
    apiFiles: DocFile[];
    activeDocCategory: DocCategory;
    activeDocFiles: DocFile[];
    htmlDragOver: boolean;
    dropHighlighted: boolean;
    uploading: boolean;
    showPathInput: boolean;
    pathValue: string;
    onchoosedocs: () => void;
    ondropdocs: (e: DragEvent) => void;
    onattachpath: () => void | Promise<void>;
    onbacktoframe: () => void;
    ongotostep2: () => void | Promise<void>;
  }

  let {
    task,
    docTab = $bindable(),
    tlnvFiles,
    apiFiles,
    activeDocCategory,
    activeDocFiles,
    htmlDragOver = $bindable(),
    dropHighlighted,
    uploading,
    showPathInput = $bindable(),
    pathValue = $bindable(),
    onchoosedocs,
    ondropdocs,
    onattachpath,
    onbacktoframe,
    ongotostep2,
  }: Props = $props();
</script>

<div class="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
  <div class="flex items-center justify-between gap-2">
    <span class="text-[11.5px] font-medium text-fg-strong">Tài liệu &amp; Prompt bổ sung</span>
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
  </div>

  {#if docTab === 'prompt'}
    <Input
      inputSize="sm"
      value={task.tlnvScope}
      placeholder="Phạm vi ưu tiên (để trống nếu làm toàn bộ)…"
      aria-label="Phạm vi ưu tiên"
      onchange={(e) => tasks.savePatch({ tlnvScope: e.currentTarget.value.trim() })}
    />
    <Textarea
      rows={6}
      value={task.extraPrompt}
      placeholder={`Yêu cầu thêm gửi cho ${ui.agentLabel} (VD: Dựng Angular 20 trong src/app/features/...)…`}
      aria-label="Yêu cầu bổ sung"
      onchange={(e) => tasks.savePatch({ extraPrompt: e.currentTarget.value })}
    />
  {:else}
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        data-drop-category={activeDocCategory}
        onclick={onchoosedocs}
        ondragover={(e) => {
          e.preventDefault();
          htmlDragOver = true;
        }}
        ondragleave={() => (htmlDragOver = false)}
        ondrop={ondropdocs}
        disabled={uploading}
        class={cx(
          'flex h-9 flex-1 items-center justify-center gap-2 rounded-md border border-dashed text-[11.5px] transition-colors',
          dropHighlighted
            ? 'border-fg-strong bg-surface-2 text-fg-strong'
            : 'border-line-strong text-muted hover:border-fg/50 hover:text-fg-strong',
        )}
      >
        <Upload size={12.5} />
        {docTab === 'tlnv' ? 'Đính kèm tài liệu (.md, .docx)' : 'Đính kèm API (.json, .yaml)'}
      </button>

      <button
        type="button"
        onclick={() => (showPathInput = !showPathInput)}
        title="Dán đường dẫn file trên máy"
        aria-label="Dán đường dẫn file"
        class={cx(
          'flex size-9 shrink-0 items-center justify-center rounded-md border transition-colors',
          showPathInput ? 'border-line-strong bg-surface-2 text-fg-strong' : 'border-line bg-surface text-muted hover:text-fg-strong',
        )}
      >
        <Link2 size={12.5} />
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
            if (e.key === 'Enter' && !isImeComposing(e)) void onattachpath();
          }}
        />
        <Button size="sm" variant="secondary" disabled={!pathValue.trim()} onclick={() => void onattachpath()}>Gắn</Button>
      </div>
    {/if}

    {#if activeDocFiles.length > 0}
      <div class="flex flex-col divide-y divide-line rounded-md border border-line bg-surface/40">
        {#each activeDocFiles as f (f.absPath)}
          <div class="flex items-center gap-2 px-2.5 py-1.5" title={f.absPath}>
            {#if docTab === 'tlnv'}
              <FileText size={12.5} class="shrink-0 text-muted" />
            {:else}
              <FileCode size={12.5} class="shrink-0 text-muted" />
            {/if}
            <span class="min-w-0 flex-1 truncate text-[11.5px] font-medium text-fg-strong">{f.name}</span>
            {#if f.sizeBytes}
              <span class="shrink-0 font-mono text-[10px] text-muted">{formatKb(f.sizeBytes)}</span>
            {/if}
            <button
              type="button"
              aria-label={`Gỡ ${f.name}`}
              onclick={() => tasks.removeDoc(activeDocCategory, f.absPath)}
              class="rounded-[4px] p-0.5 text-muted hover:bg-danger-soft hover:text-danger"
            >
              <X size={11.5} />
            </button>
          </div>
        {/each}
      </div>
    {/if}

    {#if docTab === 'tlnv'}
      <Textarea
        rows={5}
        value={task.tlnvNote}
        placeholder="Ghi chú nghiệp vụ, edge case hoặc luồng tương tác chung…"
        aria-label="Ghi chú nghiệp vụ"
        onchange={(e) => tasks.savePatch({ tlnvNote: e.currentTarget.value })}
      />
    {:else}
      <Textarea
        rows={5}
        mono
        value={task.apiNote}
        placeholder="Dán nhanh endpoint / JSON payload mẫu…"
        aria-label="Ghi chú API"
        onchange={(e) => tasks.savePatch({ apiNote: e.currentTarget.value })}
      />
    {/if}
  {/if}
</div>

<div class="flex shrink-0 items-center gap-2 border-t border-line bg-bg px-3.5 py-2.5">
  <Button size="sm" variant="secondary" icon={ArrowLeft} onclick={onbacktoframe}>
    Quay lại gán Frame
  </Button>
  <Button size="sm" variant="primary" icon={ArrowRight} onclick={() => void ongotostep2()} class="flex-1">
    Xem sơ đồ &amp; Chốt
  </Button>
</div>
