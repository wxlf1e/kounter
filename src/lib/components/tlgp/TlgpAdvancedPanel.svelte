<script lang="ts">
  import {
    ChevronDown,
    ClipboardCopy,
    Cpu,
    FileOutput,
    FolderOpen,
    GitBranch,
    Globe,
    LogOut,
    NotebookPen,
    Plus,
    Search,
    X,
  } from '@lucide/svelte';
  import type { Snippet } from 'svelte';
  import { hasNativeDialogs, openExternal } from '../../native';
  import type {
    GitBranchesInfo,
    TlgpConfig,
    TlgpGdocsInspectResponse,
    TlgpStatus,
  } from '../../types';
  import { cx } from '../../utils';
  import Button from '../ui/Button.svelte';
  import Field from '../ui/Field.svelte';
  import Input from '../ui/Input.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';
  import Textarea from '../ui/Textarea.svelte';

  interface Props {
    cfg: TlgpConfig;
    git: GitBranchesInfo;
    status: TlgpStatus | null;
    branchList: string[];
    isLiveCapture: boolean;
    compilingDocx: boolean;
    copyingPrompt: boolean;
    inspectingGdocs: boolean;
    pushingGdocs: boolean;
    authLoading: boolean;
    running: boolean;
    gdocsInspect: TlgpGdocsInspectResponse | null;
    gdocsTabOptions: SelectOption[];
    gdocsInsertModeOptions: SelectOption[];
    extraTop?: Snippet;
    onsavecfg: () => void;
    onpickdocx: () => void | Promise<void>;
    onpickoutdir: () => void | Promise<void>;
    onclearbranches: () => void;
    onusecurrentbranch: () => void | Promise<void>;
    ontogglebranch: (name: string) => void;
    onremovebranch: (name: string) => void;
    oncompiledocx: () => void | Promise<void>;
    oncopyprompt: () => void | Promise<void>;
    onrunplan: () => void | Promise<void>;
    oninspectgdocs: () => void | Promise<void>;
    onpushgdocs: (allowOverwriteComments: boolean) => void | Promise<void>;
    onlogoutgdocs: () => void | Promise<void>;
  }

  let {
    cfg = $bindable(),
    git,
    status,
    branchList,
    isLiveCapture,
    compilingDocx,
    copyingPrompt,
    inspectingGdocs,
    pushingGdocs,
    authLoading,
    running,
    gdocsInspect,
    gdocsTabOptions,
    gdocsInsertModeOptions,
    extraTop,
    onsavecfg,
    onpickdocx,
    onpickoutdir,
    onclearbranches,
    onusecurrentbranch,
    ontogglebranch,
    onremovebranch,
    oncompiledocx,
    oncopyprompt,
    onrunplan,
    oninspectgdocs,
    onpushgdocs,
    onlogoutgdocs,
  }: Props = $props();
</script>

<details class="group">
  <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3.5 py-2.5 text-[11.5px] font-medium text-muted select-none hover:bg-surface/50 hover:text-fg-strong">
    <span>Tùy chọn nâng cao</span>
    <ChevronDown size={12.5} aria-hidden="true" class="transition-transform group-open:rotate-180" />
  </summary>

  <div class="flex flex-col gap-3 border-t border-line bg-surface/35 px-3.5 py-3">
    {#if extraTop}
      {@render extraTop()}
    {/if}

    {#if cfg.targetDocUrl.trim() || status?.gdocsAuthenticated}
      <div class="flex flex-col gap-2 border-t border-line pt-2.5">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-medium text-fg-strong">Google Docs nâng cao</span>
          {#if status?.gdocsAuthenticated}
            <Button size="xs" variant="ghost" icon={LogOut} loading={authLoading} onclick={() => void onlogoutgdocs()}>
              Đổi tài khoản
            </Button>
          {/if}
        </div>

        {#if cfg.tlgpMode !== 'upgrade'}
          <Field label="Link Google Docs đích (tuỳ chọn)">
            <Input
              mono
              inputSize="sm"
              bind:value={cfg.targetDocUrl}
              onchange={onsavecfg}
              placeholder="https://docs.google.com/document/d/.../edit"
            />
          </Field>
        {/if}

        {#if cfg.targetDocUrl.trim()}
          <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <Field label="Tab đích">
              {#if gdocsInspect && gdocsInspect.tabs.length > 0}
                <Select
                  inputSize="md"
                  class="w-full"
                  ariaLabel="Tab đích"
                  options={gdocsTabOptions}
                  bind:value={cfg.targetTabId}
                  onvaluechange={() => onsavecfg()}
                />
              {:else}
                <Input mono inputSize="sm" bind:value={cfg.targetTabId} onchange={onsavecfg} placeholder="Mặc định" />
              {/if}
            </Field>

            <Field label="Cách chèn">
              <Select
                inputSize="md"
                class="w-full"
                minMenuWidth={260}
                ariaLabel="Cách chèn Google Docs"
                options={gdocsInsertModeOptions}
                bind:value={cfg.gdocsInsertMode}
                onvaluechange={() => onsavecfg()}
              />
            </Field>
          </div>

          <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
            <input
              type="checkbox"
              bind:checked={cfg.gdocsCreateBackup}
              onchange={onsavecfg}
              class="h-3.5 w-3.5 accent-fg-strong"
            />
            Tạo bản sao dự phòng trên Drive trước khi ghi
          </label>

          <div class="flex items-center gap-1.5">
            <Button size="xs" variant="ghost" icon={Search} loading={inspectingGdocs} onclick={() => void oninspectgdocs()}>
              Kiểm tra Doc
            </Button>
            <Button size="xs" variant="soft" icon={Globe} loading={pushingGdocs} onclick={() => void onpushgdocs(false)}>
              Đẩy lại Google Docs
            </Button>
          </div>
        {/if}

        {#if gdocsInspect}
          <div class="flex flex-col gap-1 rounded-[4px] border border-line bg-bg px-2.5 py-2 text-[10.5px]">
            <div class="flex items-center justify-between gap-2 font-medium text-fg-strong">
              <span class="truncate">{gdocsInspect.title || gdocsInspect.docId}</span>
              <button
                type="button"
                onclick={() => void openExternal(gdocsInspect?.webUrl || cfg.targetDocUrl)}
                class="shrink-0 text-muted hover:text-fg-strong hover:underline"
              >
                Mở ↗
              </button>
            </div>
            {#if gdocsInspect.detectedStopHeading}
              <p class="text-success">Chèn ngay trên “{gdocsInspect.detectedStopHeading}”</p>
            {/if}
            {#if gdocsInspect.existingModules && gdocsInspect.existingModules.length > 0}
              <p class="text-muted">Phân hệ hiện có: {gdocsInspect.existingModules.join(', ')}</p>
            {/if}
            {#if gdocsInspect.openCommentsCount && gdocsInspect.openCommentsCount > 0}
              <p class="text-warning">Có {gdocsInspect.openCommentsCount} comment đang mở.</p>
            {/if}
          </div>
        {/if}
      </div>
    {/if}

    <div class="flex flex-col gap-2.5 border-t border-line pt-2.5">
      <Field label="Mức phân tích AI">
        <div class="grid grid-cols-2 gap-0.5 rounded-[4px] border border-line bg-bg p-0.5" role="group" aria-label="Mức độ phân tích">
          <button
            type="button"
            aria-pressed={cfg.fastMode !== false}
            onclick={() => {
              cfg.fastMode = true;
              onsavecfg();
            }}
            class={cx(
              'inline-flex h-7 items-center justify-center gap-1 rounded-[3px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
              cfg.fastMode !== false ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            Nhanh (Khuyên dùng)
          </button>
          <button
            type="button"
            aria-pressed={cfg.fastMode === false}
            onclick={() => {
              cfg.fastMode = false;
              onsavecfg();
            }}
            class={cx(
              'inline-flex h-7 items-center justify-center gap-1 rounded-[3px] px-2 text-[11px] font-medium whitespace-nowrap transition-colors',
              cfg.fastMode === false ? 'bg-fg-strong text-bg' : 'text-muted hover:text-fg-strong',
            )}
          >
            <Cpu size={11} aria-hidden="true" />
            Chuyên sâu
          </button>
        </div>
      </Field>

      <Field label="Đường dẫn thư mục màn hình (phân tách dấu phẩy)">
        <Input
          mono
          inputSize="sm"
          bind:value={cfg.diffScope}
          title={cfg.diffScope || 'Có thể chọn nhiều đường dẫn, phân tách bằng dấu phẩy'}
          onchange={onsavecfg}
          placeholder="VD: src/app/features/a, src/app/features/b"
        />
      </Field>

      <div class="grid grid-cols-[minmax(0,1fr)_72px] gap-2">
        <Field label="Tiêu đề Mục (Heading 2)">
          <Input inputSize="sm" bind:value={cfg.sectionTitle} onchange={onsavecfg} placeholder="Tự nhận diện" />
        </Field>
        <Field label="Mục">
          <Input mono inputSize="sm" bind:value={cfg.sectionPrefix} onchange={onsavecfg} placeholder="1.4" />
        </Field>
      </div>

      <Field label="File .docx / Thư mục xuất">
        {#snippet actions()}
          {#if hasNativeDialogs}
            <Button size="xs" variant="ghost" icon={FileOutput} onclick={() => void onpickdocx()}>.docx…</Button>
            <Button size="xs" variant="ghost" icon={FolderOpen} onclick={() => void onpickoutdir()}>Thư mục…</Button>
          {/if}
        {/snippet}
        <Input mono inputSize="sm" bind:value={cfg.outputPath} onchange={onsavecfg} placeholder="Mặc định: tasks/<feature>/tlgp/..." />
      </Field>

      {#if isLiveCapture}
        <Field label="Ghi chú login / trạng thái Live App">
          <Input
            inputSize="sm"
            bind:value={cfg.liveLoginHint}
            onchange={onsavecfg}
            placeholder="VD: mở cả bộ lọc, cài đặt cột & modal"
          />
        </Field>
      {/if}

      <Field label="Nhánh Git bổ sung (khi gộp nhiều nhánh)">
        {#snippet actions()}
          <div class="flex items-center gap-1">
            {#if branchList.length > 0}
              <button
                type="button"
                onclick={onclearbranches}
                class="px-1 text-[10.5px] text-muted hover:text-danger hover:underline"
              >
                Xoá hết
              </button>
            {/if}
            <Button size="xs" variant="ghost" icon={Plus} onclick={() => void onusecurrentbranch()}>Branch hiện tại</Button>
          </div>
        {/snippet}
        <Textarea mono rows={2} bind:value={cfg.branches} onchange={onsavecfg} placeholder="VD: feat/employee-management" />
        {#if branchList.some((b) => !git.branches.includes(b))}
          <div class="flex flex-wrap gap-1">
            {#each branchList.filter((b) => !git.branches.includes(b)) as customBr (customBr)}
              <button
                type="button"
                onclick={() => onremovebranch(customBr)}
                title={`Gỡ nhánh ${customBr}`}
                class="inline-flex h-5.5 items-center gap-1 rounded-[4px] border border-line-strong bg-fg-strong px-2 font-mono text-[10px] text-bg transition-colors hover:opacity-85"
              >
                <GitBranch size={9.5} aria-hidden="true" />
                <span>{customBr}</span>
                <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
              </button>
            {/each}
          </div>
        {/if}
        {#if git.branches.length > 0}
          <div class="flex max-h-[60px] flex-wrap gap-1 overflow-auto">
            {#each git.branches as br (br)}
              {@const added = branchList.includes(br)}
              <button
                type="button"
                onclick={() => ontogglebranch(br)}
                title={added ? `Bấm để gỡ nhánh ${br}` : `Bấm để thêm nhánh ${br}`}
                class={cx(
                  'inline-flex h-5.5 items-center gap-1 rounded-[4px] border px-2 font-mono text-[10px] transition-colors',
                  added ? 'border-line-strong bg-fg-strong text-bg' : 'border-line bg-bg text-muted hover:text-fg-strong',
                )}
              >
                <GitBranch size={9.5} aria-hidden="true" />
                <span>{br === git.currentBranch ? `* ${br}` : br}</span>
                {#if added}
                  <X size={9.5} class="shrink-0 opacity-85" aria-hidden="true" />
                {/if}
              </button>
            {/each}
          </div>
        {/if}
      </Field>

      <Field label="TLGP kỳ trước / tài liệu tham khảo">
        <Input inputSize="sm" bind:value={cfg.prevDocRef} onchange={onsavecfg} placeholder="Link hoặc đường dẫn TLGP kỳ trước" />
      </Field>

      <Field label="Ghi chú thêm cho AI">
        <Textarea rows={2} bind:value={cfg.extraNote} onchange={onsavecfg} placeholder="VD: Tập trung các rule validate và luồng tương tác chính…" />
      </Field>

      <div class="grid grid-cols-3 gap-1.5 border-t border-line pt-2.5">
        <Button
          size="xs"
          variant="soft"
          icon={FileOutput}
          loading={compilingDocx}
          title="Xuất ngay .docx từ khung đã vẽ"
          onclick={() => void oncompiledocx()}
        >
          Xuất .docx
        </Button>
        <Button
          size="xs"
          variant="ghost"
          icon={ClipboardCopy}
          loading={copyingPrompt}
          title="Copy Prompt chuẩn bị sẵn"
          onclick={() => void oncopyprompt()}
        >
          Prompt
        </Button>
        <Button
          size="xs"
          variant="ghost"
          icon={NotebookPen}
          disabled={running}
          onclick={() => void onrunplan()}
        >
          Lập Plan
        </Button>
      </div>
    </div>
  </div>
</details>
