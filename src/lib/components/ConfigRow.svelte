<script lang="ts">
  import { FolderOpen } from '@lucide/svelte';
  import { hasNativeDialogs, pickDirectory } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import type { Task } from '../types';
  import Input from './ui/Input.svelte';
  import Select from './ui/Select.svelte';
  import Toggle from './ui/Toggle.svelte';
  import { ui } from '../stores/ui.svelte';

  let { task }: { task: Task } = $props();

  const effortOptions = [
    { value: 'low', label: 'low' },
    { value: 'medium', label: 'medium' },
    { value: 'high', label: 'high' },
    { value: 'xhigh', label: 'xhigh' },
    { value: 'max', label: 'max' },
  ];

  async function pickRepo(): Promise<void> {
    const picked = await pickDirectory(task.repoPath);
    if (picked && picked !== task.repoPath) await tasks.savePatch({ repoPath: picked });
  }
</script>

<div class="flex shrink-0 flex-wrap items-end gap-3">
  <label class="flex min-w-[260px] flex-[3] flex-col gap-1">
    <span class="label">Repo đích</span>
    <div class="flex gap-1.5">
      <Input
        mono
        inputSize="sm"
        value={task.repoPath}
        placeholder="/đường/dẫn/tới/repo"
        onchange={(e) => tasks.savePatch({ repoPath: e.currentTarget.value.trim() })}
      />
      {#if hasNativeDialogs}
        <button
          type="button"
          onclick={pickRepo}
          title="Chọn thư mục từ Finder"
          class="lunor-btn-secondary inline-flex h-7.5 shrink-0 items-center gap-1.5 rounded-ctl px-3 text-[12px] font-medium"
        >
          <FolderOpen size={13} class="text-orchid" />
          Chọn…
        </button>
      {/if}
    </div>
  </label>

  <label class="flex w-[124px] flex-col gap-1">
    <span class="label">Effort</span>
    <Select
      inputSize="sm"
      mono
      ariaLabel="Effort"
      class="w-full"
      options={effortOptions}
      value={task.effort || 'high'}
      onvaluechange={(val) => tasks.savePatch({ effort: val })}
    />
  </label>

  <label class="flex min-w-[160px] flex-1 flex-col gap-1">
    <span class="label">Model (tùy chọn)</span>
    <Input
      inputSize="sm"
      value={task.model}
      placeholder={`Mặc định của ${ui.agentLabel}`}
      onchange={(e) => tasks.savePatch({ model: e.currentTarget.value.trim() })}
    />
  </label>

  <Toggle
    class="h-7.5 items-center"
    checked={!!task.autoApprove}
    label="Auto-approve"
    title="Tự động đồng ý tool permissions khi chạy CLI trực tiếp"
    onchange={(v) => tasks.savePatch({ autoApprove: v })}
  />
</div>
