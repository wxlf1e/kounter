<script lang="ts">
  import {
    CheckCircle2,
    ChevronDown,
    ClipboardCopy,
    ExternalLink,
    Globe,
    LogIn,
    LogOut,
    Search,
  } from '@lucide/svelte';
  import { copyText, openExternal } from '../../native';
  import { toasts } from '../../stores/toasts.svelte';
  import { ui } from '../../stores/ui.svelte';
  import type {
    TlgpConfig,
    TlgpGdocsInspectResponse,
    TlgpPushGdocsResponse,
    TlgpStatus,
  } from '../../types';
  import Badge from '../ui/Badge.svelte';
  import Button from '../ui/Button.svelte';
  import ErrorBanner from '../ui/ErrorBanner.svelte';
  import Field from '../ui/Field.svelte';
  import Input from '../ui/Input.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';

  interface Props {
    cfg: TlgpConfig;
    status: TlgpStatus | null;
    authLoading: boolean;
    inspectingGdocs: boolean;
    pushingGdocs: boolean;
    gdocsInspect: TlgpGdocsInspectResponse | null;
    lastGdocsPush: TlgpPushGdocsResponse | null;
    gdocsTabOptions: SelectOption[];
    gdocsInsertModeOptions: SelectOption[];
    badgeTone: 'success' | 'warning';
    onsavecfg: () => void;
    onlogin: () => void | Promise<void>;
    onlogout: () => void | Promise<void>;
    oninspect: () => void | Promise<void>;
    onpush: (allowOverwriteComments: boolean) => void | Promise<void>;
  }

  let {
    cfg = $bindable(),
    status,
    authLoading,
    inspectingGdocs,
    pushingGdocs,
    gdocsInspect,
    lastGdocsPush,
    gdocsTabOptions,
    gdocsInsertModeOptions,
    badgeTone,
    onsavecfg,
    onlogin,
    onlogout,
    oninspect,
    onpush,
  }: Props = $props();
</script>

<details class="group">
  <summary class="flex cursor-pointer list-none items-center justify-between gap-2 px-3.5 py-2.5 text-[11.5px] font-medium text-fg select-none hover:bg-surface/50 hover:text-fg-strong">
    <span class="flex items-center gap-1.5">
      <Globe size={12} aria-hidden="true" class="text-muted" />
      Google Docs
    </span>
    <span class="flex items-center gap-1.5">
      <Badge tone={badgeTone}>{status?.gdocsAuthenticated ? 'Đã nối' : 'Chưa nối'}</Badge>
      <ChevronDown size={12.5} aria-hidden="true" class="text-muted transition-transform group-open:rotate-180" />
    </span>
  </summary>

  <div class="flex flex-col gap-2.5 border-t border-line bg-surface/35 px-3.5 py-3">
    <div class="flex items-center gap-1.5">
      <Input
        mono
        inputSize="sm"
        bind:value={cfg.targetDocUrl}
        onchange={onsavecfg}
        placeholder="https://docs.google.com/document/d/<DOC_ID>/edit"
      />
      {#if status?.gdocsAuthenticated}
        <Button size="xs" variant="ghost" icon={LogOut} loading={authLoading} onclick={() => void onlogout()}>
          Đổi TK
        </Button>
      {:else}
        <Button size="xs" variant="soft" icon={LogIn} loading={authLoading} onclick={() => void onlogin()}>
          Đăng nhập
        </Button>
      {/if}
    </div>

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

        <Field label={`Ghi Mục ${cfg.sectionPrefix || '1.4'}`}>
          <Select
            inputSize="md"
            class="w-full"
            minMenuWidth={280}
            ariaLabel={`Ghi Mục ${cfg.sectionPrefix || '1.4'}`}
            options={gdocsInsertModeOptions}
            bind:value={cfg.gdocsInsertMode}
            onvaluechange={() => onsavecfg()}
          />
        </Field>
      </div>

      <label class="flex cursor-pointer items-center gap-2 text-[11px] text-muted select-none">
        <input
          type="checkbox"
          bind:checked={cfg.numberHeadings}
          onchange={onsavecfg}
          class="h-3.5 w-3.5 accent-fg-strong"
        />
        Gắn cứng số chỉ mục (tắt để Google Docs tự đánh số)
      </label>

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
        <Button size="xs" variant="ghost" icon={Search} loading={inspectingGdocs} onclick={() => void oninspect()}>
          Kiểm tra Doc
        </Button>
        <Button size="xs" variant="soft" icon={Globe} loading={pushingGdocs} onclick={() => void onpush(false)}>
          Đẩy Google Docs ngay
        </Button>
      </div>
    {/if}

    {#if ui.gdocsAuthUrl && !status?.gdocsAuthenticated}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-[4px] border border-line-strong bg-surface p-2 text-[11px] text-fg">
        <span>Đang chờ OAuth trên trình duyệt (3 phút)…</span>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            onclick={() => void openExternal(ui.gdocsAuthUrl)}
            class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 font-medium text-fg-strong hover:bg-surface-2"
          >
            Mở <ExternalLink size={10.5} />
          </button>
          <button
            type="button"
            onclick={() => {
              void copyText(ui.gdocsAuthUrl);
              toasts.show('Đã copy link đăng nhập Google Docs.');
            }}
            class="inline-flex items-center gap-1 rounded-[4px] border border-line bg-bg px-2 py-0.5 text-muted hover:text-fg-strong"
          >
            <ClipboardCopy size={10.5} /> Copy
          </button>
        </div>
      </div>
    {/if}

    {#if status?.gdocsAuthError && !status?.gdocsAuthenticated}
      <ErrorBanner compact error={status.gdocsAuthError} area="Google Docs TLGP" onretry={onlogin} />
    {/if}

    {#if gdocsInspect}
      <div class="flex flex-col gap-1 rounded-[4px] border border-line bg-bg px-2.5 py-2 text-[11px]">
        <div class="flex items-center justify-between gap-2 font-medium text-fg-strong">
          <span class="truncate">{gdocsInspect.title || gdocsInspect.docId}</span>
          <button
            type="button"
            onclick={() => void openExternal(gdocsInspect?.webUrl || cfg.targetDocUrl)}
            class="inline-flex shrink-0 items-center gap-1 text-muted hover:text-fg-strong hover:underline"
          >
            Mở <ExternalLink size={10.5} />
          </button>
        </div>
        {#if gdocsInspect.detectedAnchor && gdocsInspect.detectedStopHeading}
          <p class="text-[10.5px] text-success">
            Chèn sau “{gdocsInspect.detectedAnchor}” · trước “{gdocsInspect.detectedStopHeading}”
          </p>
        {:else if gdocsInspect.detectedAnchor}
          <p class="text-[10.5px] text-muted">Mục gốc: “{gdocsInspect.detectedAnchor}”</p>
        {/if}
        {#if gdocsInspect.existingModules && gdocsInspect.existingModules.length > 0}
          <p class="text-[10.5px] text-muted">Phân hệ hiện có: {gdocsInspect.existingModules.join(', ')}</p>
        {/if}
        {#if gdocsInspect.openCommentsCount && gdocsInspect.openCommentsCount > 0}
          <p class="text-[10.5px] text-warning">
            Có {gdocsInspect.openCommentsCount} comment đang mở (sẽ tự dừng nếu vùng ghi đè có comment).
          </p>
        {/if}
        {#if gdocsInspect.activeLockHolder}
          <p class="rounded-[4px] border border-line bg-surface px-2 py-1 text-[10.5px] text-fg">
            {gdocsInspect.activeLockHolder} đang đẩy TLGP — Kounter sẽ tự xếp hàng chờ.
          </p>
        {/if}
        {#if gdocsInspect.isOfficeFile}
          <p class="rounded-[4px] border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
            {gdocsInspect.officeWarning || 'File đích là .docx/Office. Hãy chuyển sang Google Tài liệu rồi dán link mới.'}
          </p>
        {/if}
      </div>
    {/if}

    {#if lastGdocsPush}
      <div class="flex flex-col gap-1 rounded-[4px] border border-success/35 bg-success-soft px-2.5 py-1.5 text-[11px]">
        <div class="flex items-center justify-between gap-2">
          <span class="flex items-center gap-1.5 font-medium text-success">
            <CheckCircle2 size={12} aria-hidden="true" />
            Đã đẩy {lastGdocsPush.sectionCount ?? 0} mục · {lastGdocsPush.uploadedImages ?? 0} ảnh
          </span>
          <button
            type="button"
            onclick={() => void openExternal(lastGdocsPush?.webUrl || cfg.targetDocUrl)}
            class="inline-flex shrink-0 items-center gap-1 font-medium text-success hover:underline"
          >
            Xem <ExternalLink size={10.5} />
          </button>
        </div>
        {#if lastGdocsPush.resolvedModuleTitle}
          <p class="text-[10.5px] leading-snug text-success/90">
            Đã chèn
            <b>{lastGdocsPush.nativeModuleNumber ? `${lastGdocsPush.nativeModuleNumber} ` : ''}{lastGdocsPush.resolvedModuleTitle}</b>
            {#if lastGdocsPush.stopHeading}
              ngay trên mục "{lastGdocsPush.stopHeading}"
            {/if}
          </p>
        {/if}
        {#if lastGdocsPush.tocNeedsRefresh}
          <p class="rounded-[4px] border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
            Còn 1 bước: mở tài liệu, bấm vào <b>Mục lục</b> rồi bấm nút <b>↻ Cập nhật</b> — Google Docs không cho
            ứng dụng tự cập nhật mục lục.
          </p>
        {/if}
        {#if lastGdocsPush.backupWebUrl}
          <button
            type="button"
            onclick={() => void openExternal(lastGdocsPush?.backupWebUrl || '')}
            class="self-start text-[10.5px] text-success/85 hover:underline"
          >
            Mở bản sao dự phòng ↗
          </button>
        {/if}
      </div>
    {/if}
  </div>
</details>
