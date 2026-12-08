<script lang="ts">
  import {
    AlertTriangle,
    CheckCircle2,
    Copy,
    FolderOpen,
    Layers,
    Plus,
    RefreshCw,
    Settings,
    Sparkles,
    XCircle,
  } from '@lucide/svelte';
  import { api, getAppInfo } from '../api';
  import { copyText, hasNativeDialogs, pickDirectory } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { EnvCheckResponse } from '../types';
  import { errMessage } from '../utils';
  import Badge from './ui/Badge.svelte';
  import Button from './ui/Button.svelte';

  let checkingEnv = $state(false);
  let pickingRepo = $state(false);

  const defaultRepo = $derived((ui.appInfo.defaultRepoPath || tasks.defaultRepoPath || '').trim());
  const hasRepo = $derived(Boolean(defaultRepo));
  const envCheck = $derived(ui.envCheck);
  const stackProfile = $derived(envCheck?.stackProfile ?? null);
  const keyChecks = $derived.by(() => {
    const ids = new Set(['git', 'node', 'ngc', 'agy', 'python', 'chrome', 'mcp_plugin']);
    return (envCheck?.checks ?? []).filter((c) => ids.has(c.id));
  });
  // Surface the actionable hint + fix command for blocking checks right on the card
  // (previously hidden in a hover tooltip), capped to keep the card compact.
  const problemChecks = $derived(keyChecks.filter((c) => c.status !== 'ok').slice(0, 3));

  async function copyFixCommand(cmd: string): Promise<void> {
    try {
      await copyText(cmd);
      toasts.success(`Đã copy lệnh: ${cmd}`);
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Copy lệnh cài đặt' });
    }
  }

  async function refreshEnvCheck(): Promise<void> {
    if (checkingEnv) return;
    checkingEnv = true;
    try {
      ui.envCheck = await api<EnvCheckResponse>('/api/env-check');
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Kiểm tra môi trường' });
    } finally {
      checkingEnv = false;
    }
  }

  async function pickDefaultRepo(): Promise<void> {
    if (!hasNativeDialogs) {
      ui.openSettings('workspace');
      return;
    }
    pickingRepo = true;
    try {
      const dir = await pickDirectory(defaultRepo || undefined);
      if (!dir) return;
      await api('/api/settings', {
        method: 'POST',
        body: { defaultRepoPath: dir },
      });
      ui.appInfo = await getAppInfo();
      tasks.defaultRepoPath = dir;
      await refreshEnvCheck();
      if (tasks.tasks.length === 0) {
        // First run: create the first Feature right away (named after the current branch) so the user lands in a
        // working tool instead of having to understand and click Step 3.
        await tasks.create();
        toasts.success(`Đã chọn Repo và tạo Feature đầu tiên theo nhánh hiện tại.`);
      } else {
        toasts.success(`Đã gắn Repo mặc định: ${dir}`);
      }
    } catch (err) {
      toasts.error(errMessage(err), { title: 'Chọn Repo mặc định' });
    } finally {
      pickingRepo = false;
    }
  }

  function shortCheckLabel(id: string): string {
    switch (id) {
      case 'git':
        return 'Git';
      case 'node':
        return 'Node';
      case 'ngc':
        return stackProfile && stackProfile.id !== 'unknown' ? stackProfile.label : 'Compiler';
      case 'agy':
        return 'AI CLI';
      case 'python':
        return 'Rust TLGP';
      case 'chrome':
        return 'Chrome CDP';
      case 'mcp_plugin':
        return 'MCP';
      default:
        return id;
    }
  }

  function checkPillClass(status: string): string {
    if (status === 'ok') {
      return 'border-success/35 bg-success-soft/30 text-fg-strong';
    }
    if (status === 'missing') {
      return 'border-danger/40 bg-danger-soft/35 text-danger';
    }
    return 'border-warning/40 bg-warning/10 text-warning';
  }
</script>

<div class="w-full rounded-card border border-line bg-surface p-4 text-left">
  <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line pb-3">
    <div class="flex items-center gap-2">
      <Sparkles size={15} class="text-accent" aria-hidden="true" />
      <span class="text-[12.5px] font-semibold text-fg-strong">Khởi động nhanh (3 bước)</span>
      {#if stackProfile && stackProfile.id !== 'unknown'}
        <Badge tone="info" icon={Layers}>{stackProfile.label}</Badge>
      {/if}
    </div>
    <div class="flex items-center gap-1.5">
      <Button
        size="xs"
        variant="outline"
        icon={RefreshCw}
        loading={checkingEnv}
        onclick={() => void refreshEnvCheck()}
      >
        Kiểm tra lại
      </Button>
      <Button size="xs" variant="ghost" icon={Settings} onclick={() => ui.openSettings('workspace')}>
        Cài đặt
      </Button>
    </div>
  </div>

  <div class="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-3">
    <!-- Step 1: Repo + Auto Stack -->
    <div class="flex flex-col justify-between gap-2 rounded-[6px] border border-line bg-bg p-3">
      <div>
        <div class="flex items-center justify-between gap-1.5">
          <span class="font-mono text-[10.5px] font-semibold text-muted">BƯỚC 1</span>
          {#if hasRepo}
            <CheckCircle2 size={14} class="text-success" aria-label="Đã cấu hình" />
          {:else}
            <AlertTriangle size={14} class="text-warning" aria-label="Chưa chọn repo" />
          {/if}
        </div>
        <p class="mt-1 text-[12px] font-semibold text-fg-strong">Chọn thư mục dự án</p>
        <p class="mt-0.5 truncate font-mono text-[10.5px] text-muted" title={defaultRepo || 'Chưa chọn'}>
          {defaultRepo || 'Tự nhận diện Angular, Next.js, React, Vue, Flutter, Rust…'}
        </p>
      </div>
      <div>
        <Button
          size="xs"
          variant={hasRepo ? 'outline' : 'primary'}
          icon={FolderOpen}
          loading={pickingRepo}
          onclick={() => void pickDefaultRepo()}
        >
          {hasRepo ? 'Đổi Repo…' : 'Chọn Repo…'}
        </Button>
      </div>
    </div>

    <!-- Step 2: Live Environment Preflight -->
    <div class="flex flex-col justify-between gap-2 rounded-[6px] border border-line bg-bg p-3">
      <div>
        <div class="flex items-center justify-between gap-1.5">
          <span class="font-mono text-[10.5px] font-semibold text-muted">BƯỚC 2</span>
          {#if envCheck}
            <span class="font-mono text-[10.5px] font-medium {envCheck.missingCount === 0 ? 'text-success' : 'text-warning'}">
              {envCheck.readyCount}/{envCheck.totalCount} sẵn sàng
            </span>
          {/if}
        </div>
        <p class="mt-1 text-[12px] font-semibold text-fg-strong">Trạng thái môi trường</p>
        <div class="mt-1.5 flex flex-wrap gap-1">
          {#if keyChecks.length === 0}
            <span class="text-[10.5px] text-muted">Đang kiểm tra môi trường…</span>
          {:else}
            {#each keyChecks as chk (chk.id)}
              <span
                title={`${chk.label}: ${chk.detail}`}
                class={`inline-flex items-center gap-1 rounded-[4px] border px-1.5 py-0.5 text-[10px] ${checkPillClass(chk.status)}`}
              >
                {#if chk.status === 'ok'}
                  <CheckCircle2 size={10} class="text-success" />
                {:else if chk.status === 'missing'}
                  <XCircle size={10} class="text-danger" />
                {:else}
                  <AlertTriangle size={10} class="text-warning" />
                {/if}
                <span>{shortCheckLabel(chk.id)}</span>
              </span>
            {/each}
          {/if}
        </div>
        {#if problemChecks.length > 0}
          <ul class="mt-2 flex flex-col gap-1.5">
            {#each problemChecks as chk (chk.id)}
              <li class="text-[10.5px] leading-snug">
                <span class="font-semibold {chk.status === 'missing' ? 'text-danger' : 'text-warning'}">
                  {shortCheckLabel(chk.id)}:
                </span>
                <span class="text-muted">{chk.hint || chk.detail}</span>
                {#if chk.fixCommand}
                  <button
                    type="button"
                    onclick={() => void copyFixCommand(chk.fixCommand || '')}
                    title="Copy lệnh để dán vào Terminal"
                    class="mt-0.5 flex max-w-full items-center gap-1 rounded-[4px] border border-line bg-surface px-1.5 py-0.5 font-mono text-[10px] text-fg-strong hover:bg-surface-2"
                  >
                    <Copy size={10} class="shrink-0" aria-hidden="true" />
                    <span class="truncate">{chk.fixCommand}</span>
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </div>

    <!-- Step 3: Create First Feature -->
    <div class="flex flex-col justify-between gap-2 rounded-[6px] border border-line bg-bg p-3">
      <div>
        <div class="flex items-center justify-between gap-1.5">
          <span class="font-mono text-[10.5px] font-semibold text-muted">BƯỚC 3</span>
          {#if hasRepo}
            <span class="font-mono text-[10px] text-success">Sẵn sàng</span>
          {:else}
            <span class="font-mono text-[10px] text-warning">Cần Bước 1</span>
          {/if}
        </div>
        <p class="mt-1 text-[12px] font-semibold text-fg-strong">Tạo Feature đầu tiên</p>
        <p class="mt-0.5 text-[11px] leading-snug text-muted">
          Feature = 1 việc bạn đang làm (gắn với repo + nhánh Git hiện tại). Mọi công cụ Fix Bug, Hiểu nghiệp vụ,
          Đóng gói VDI &amp; TLGP đều làm việc trong Feature này.
        </p>
      </div>
      <div>
        <Button size="xs" variant={hasRepo ? 'primary' : 'outline'} icon={Plus} onclick={() => void tasks.create()}>
          Tạo Feature mới
        </Button>
      </div>
    </div>
  </div>
</div>
