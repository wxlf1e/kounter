<script lang="ts">
  import {
    CheckCircle2,
    ClipboardCopy,
    ExternalLink,
    LogIn,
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

  interface Props {
    cfg: TlgpConfig;
    status: TlgpStatus | null;
    authLoading: boolean;
    gdocsInspect: TlgpGdocsInspectResponse | null;
    lastGdocsPush: TlgpPushGdocsResponse | null;
    badgeTone: 'success' | 'warning';
    onsavecfg: () => void;
    onlogin: () => void | Promise<void>;
  }

  let {
    cfg = $bindable(),
    status,
    authLoading,
    gdocsInspect,
    lastGdocsPush,
    badgeTone,
    onsavecfg,
    onlogin,
  }: Props = $props();
</script>

<div class="flex flex-col gap-2.5">
  <Field label="Link Google Docs đích">
    {#snippet actions()}
      {#if status?.gdocsAuthenticated}
        <Badge tone={badgeTone}>Đã nối</Badge>
      {:else}
        <Button size="xs" variant="soft" icon={LogIn} loading={authLoading} onclick={() => void onlogin()}>
          Đăng nhập
        </Button>
      {/if}
    {/snippet}
    <Input
      mono
      inputSize="sm"
      bind:value={cfg.targetDocUrl}
      onchange={onsavecfg}
      placeholder="https://docs.google.com/document/d/.../edit"
    />
  </Field>

  {#if ui.gdocsAuthUrl && !status?.gdocsAuthenticated}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-[4px] border border-line-strong bg-surface p-2 text-[11px] text-fg">
      <span>Đang chờ đăng nhập trên trình duyệt…</span>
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

  {#if gdocsInspect?.isOfficeFile}
    <p class="rounded-[4px] border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
      {gdocsInspect.officeWarning || 'File đích là .docx/Office. Hãy chuyển sang Google Tài liệu rồi dán link mới.'}
    </p>
  {/if}

  {#if lastGdocsPush}
    <div class="flex flex-col gap-1 rounded-[4px] border border-success/35 bg-success-soft px-2.5 py-2 text-[11px]">
      <div class="flex items-center justify-between gap-2">
        <span class="flex items-center gap-1.5 font-medium text-success">
          <CheckCircle2 size={12} aria-hidden="true" />
          Đã cập nhật {lastGdocsPush.sectionCount ?? 0} mục · {lastGdocsPush.uploadedImages ?? 0} ảnh
        </span>
        <button
          type="button"
          onclick={() => void openExternal(lastGdocsPush?.webUrl || cfg.targetDocUrl)}
          class="inline-flex shrink-0 items-center gap-1 font-medium text-success hover:underline"
        >
          Mở Doc <ExternalLink size={10.5} />
        </button>
      </div>
      {#if lastGdocsPush.resolvedModuleTitle}
        <p class="text-[10.5px] leading-snug text-success/90">
          Đã chèn
          <b>{lastGdocsPush.nativeModuleNumber ? `${lastGdocsPush.nativeModuleNumber} ` : ''}{lastGdocsPush.resolvedModuleTitle}</b>
          {#if lastGdocsPush.stopHeading}
            ngay trên “{lastGdocsPush.stopHeading}”
          {/if}
        </p>
      {/if}
      {#if lastGdocsPush.tocRefreshed}
        <p class="text-[10.5px] text-success/90">Đã tự động tải lại Mục lục.</p>
      {:else if lastGdocsPush.tocNeedsRefresh}
        <p class="rounded-[4px] border border-warning/40 bg-warning-soft px-2 py-1 text-[10.5px] leading-snug text-warning">
          Chưa tự tải lại Mục lục được (chưa nối Chrome đã đăng nhập Google) — bấm <b>Mở Doc</b> rồi bấm <b>↻</b> trên Mục lục.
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
