<script lang="ts">
  import { ChevronDown, LogOut } from '@lucide/svelte';
  import type { GitBranchesInfo, TlgpConfig, TlgpStatus } from '../../types';
  import Button from '../ui/Button.svelte';
  import Field from '../ui/Field.svelte';
  import Input from '../ui/Input.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import Textarea from '../ui/Textarea.svelte';

  interface Props {
    cfg: TlgpConfig;
    git: GitBranchesInfo;
    status: TlgpStatus | null;
    taskTitle: string;
    authLoading: boolean;
    targetBranchOptions: SelectOption[];
    diffBaseOptions: SelectOption[];
    defaultBase: string;
    onsavecfg: () => void;
    onbranchchange: () => void;
    onlogoutgdocs: () => void | Promise<void>;
  }

  let {
    cfg = $bindable(),
    git,
    status,
    taskTitle,
    authLoading,
    targetBranchOptions,
    diffBaseOptions,
    defaultBase,
    onsavecfg,
    onbranchchange,
    onlogoutgdocs,
  }: Props = $props();
</script>

<details class="group">
  <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3.5 py-2.5 text-[11.5px] font-medium text-muted select-none hover:bg-surface/50 hover:text-fg-strong">
    <span>Tùy chọn nâng cao</span>
    <ChevronDown size={12.5} aria-hidden="true" class="transition-transform group-open:rotate-180" />
  </summary>

  <div class="flex flex-col gap-2.5 border-t border-line bg-surface/35 px-3.5 py-3">
    <div class="grid grid-cols-2 gap-2">
      <Field label="Nhánh viết TLGP">
        {#if git.branches.length > 0}
          <Select
            mono
            inputSize="md"
            class="w-full"
            ariaLabel="Nhánh viết TLGP"
            options={targetBranchOptions}
            bind:value={cfg.targetBranch}
            onvaluechange={onbranchchange}
          />
        {:else}
          <Input
            mono
            inputSize="sm"
            bind:value={cfg.targetBranch}
            onchange={onbranchchange}
            placeholder={git.currentBranch || 'feat/...'}
          />
        {/if}
      </Field>

      <Field label="So với nhánh">
        {#if diffBaseOptions.length > 0}
          <Select
            mono
            inputSize="md"
            class="w-full"
            ariaLabel="So với nhánh"
            options={diffBaseOptions}
            bind:value={cfg.diffBase}
            onvaluechange={onbranchchange}
          />
        {:else}
          <Input
            mono
            inputSize="sm"
            bind:value={cfg.diffBase}
            onchange={onbranchchange}
            placeholder={defaultBase}
          />
        {/if}
      </Field>
    </div>

    {#if cfg.tlgpMode === 'upgrade'}
      <Field label="Tên phân hệ (để trống tự lấy tên Feature)">
        <Input
          inputSize="sm"
          bind:value={cfg.moduleTitle}
          onchange={onsavecfg}
          placeholder={taskTitle || 'VD: Quản lý nhân sự'}
        />
      </Field>
    {/if}

    <Field label="Ghi chú thêm cho AI">
      <Textarea
        rows={2}
        bind:value={cfg.extraNote}
        onchange={onsavecfg}
        placeholder="VD: Tập trung các rule validate và luồng tương tác chính…"
      />
    </Field>

    {#if cfg.tlgpMode === 'upgrade' && (cfg.targetDocUrl.trim() || status?.gdocsAuthenticated)}
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2">
        {#if cfg.targetDocUrl.trim()}
          <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
            <input
              type="checkbox"
              bind:checked={cfg.gdocsCreateBackup}
              onchange={onsavecfg}
              class="h-3.5 w-3.5 accent-fg-strong"
            />
            Sao lưu Google Docs trước khi ghi
          </label>
        {/if}
        {#if status?.gdocsAuthenticated}
          <Button size="xs" variant="ghost" icon={LogOut} loading={authLoading} onclick={() => void onlogoutgdocs()}>
            Đổi tài khoản Google
          </Button>
        {/if}
      </div>
    {/if}
  </div>
</details>
