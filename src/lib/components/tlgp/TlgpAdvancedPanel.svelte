<script lang="ts">
  import { ChevronDown } from '@lucide/svelte';
  import type { GitBranchesInfo, TlgpConfig } from '../../types';
  import Field from '../ui/Field.svelte';
  import Input from '../ui/Input.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import Textarea from '../ui/Textarea.svelte';

  interface Props {
    cfg: TlgpConfig;
    git: GitBranchesInfo;
    targetBranchOptions: SelectOption[];
    diffBaseOptions: SelectOption[];
    defaultBase: string;
    onsavecfg: () => void;
    onbranchchange: () => void;
  }

  let {
    cfg = $bindable(),
    git,
    targetBranchOptions,
    diffBaseOptions,
    defaultBase,
    onsavecfg,
    onbranchchange,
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

    <Field label="Ghi chú thêm cho AI">
      <Textarea
        rows={2}
        bind:value={cfg.extraNote}
        onchange={onsavecfg}
        placeholder="VD: Tập trung các rule validate và luồng tương tác chính…"
      />
    </Field>
  </div>
</details>
