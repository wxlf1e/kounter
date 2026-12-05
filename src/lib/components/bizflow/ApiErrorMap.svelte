<script lang="ts">
  import { asList, truncate, type BizFlow, type BizSelection } from '../../bizflow';
  import StatusPill from './StatusPill.svelte';

  interface Props {
    flow: BizFlow;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
  }

  let { flow, selected, onselect }: Props = $props();

  let section = $state<'exceptions' | 'apis' | 'messages'>('exceptions');

  const exceptions = $derived(
    flow.useCases.flatMap((uc) => [...uc.exceptions, ...uc.alternates].map((b) => ({ uc, b }))),
  );
  const msgById = $derived(new Map(flow.messages.map((m) => [m.id, m])));

  const METHOD_TONE: Record<string, string> = {
    GET: 'text-success border-success/40',
    POST: 'text-info border-info/40',
    PUT: 'text-warning border-warning/40',
    PATCH: 'text-warning border-warning/40',
    DELETE: 'text-danger border-danger/40',
  };

  const tabs = $derived([
    { id: 'exceptions' as const, label: `Ngoại lệ & nhánh (${exceptions.length})` },
    { id: 'apis' as const, label: `API & mã lỗi (${flow.apis.length})` },
    { id: 'messages' as const, label: `Thông điệp (${flow.messages.length})` },
  ]);
</script>

<div class="flex h-full min-h-0 flex-col gap-2">
  <div class="inline-flex w-fit rounded-[9px] border border-line bg-surface-2/80 p-0.5 text-[11px]">
    {#each tabs as t (t.id)}
      <button
        type="button"
        onclick={() => (section = t.id)}
        class="rounded-[7px] px-2.5 py-1 font-medium transition-colors {section === t.id ? 'bg-accent text-white shadow-xs' : 'text-muted hover:text-fg-strong'}"
      >
        {t.label}
      </button>
    {/each}
  </div>

  <div class="clay-well min-h-0 flex-1 overflow-auto rounded-[14px]">
    {#if section === 'exceptions'}
      <table class="w-full border-collapse text-[11.5px]">
        <thead class="sticky top-0 z-10 bg-surface/95 text-left text-[10.5px] text-subtle backdrop-blur">
          <tr>
            <th class="px-2.5 py-2">Nhánh</th>
            <th class="px-2 py-2">Khi</th>
            <th class="px-2 py-2">UI / thông điệp</th>
            <th class="px-2 py-2">Mã lỗi → outcome</th>
            <th class="px-2 py-2">Phục hồi</th>
            <th class="px-2 py-2">Trạng thái</th>
          </tr>
        </thead>
        <tbody>
          {#each exceptions as { uc, b } (b.id)}
            {@const msg = b.ui?.msg ? msgById.get(b.ui.msg) : undefined}
            <tr
              class="cursor-pointer border-t border-line/70 align-top hover:bg-surface-2/50 {selected?.id === b.id ? 'bg-accent-soft' : ''}"
              onclick={() => onselect({ kind: 'branch', id: b.id })}
            >
              <td class="px-2.5 py-1.5 whitespace-nowrap">
                <span class="font-mono text-[10.5px] font-semibold {b.id.includes('.E') ? 'text-danger' : 'text-warning'}">{b.label ?? b.id}</span>
                <div class="text-[9.5px] text-subtle">{uc.id}{b.at ? ` · bước ${b.at}` : ''}</div>
              </td>
              <td class="px-2 py-1.5"><div class="line-clamp-2">{b.when}</div></td>
              <td class="px-2 py-1.5">
                <span class="mr-1 rounded-full border border-line px-1.5 text-[9.5px] text-muted">{b.ui?.type ?? 'ui'}</span>
                {#if b.ui?.text}<span class="text-fg-strong">“{truncate(b.ui.text, 80)}”</span>{/if}
                {#if msg?.match === false}
                  <div class="mt-0.5 text-[10.5px] text-fuchsia">Code: “{truncate(msg.code, 80)}”</div>
                {/if}
              </td>
              <td class="px-2 py-1.5 font-mono text-[10.5px] text-muted">
                {[b.apiError, b.outcome].filter(Boolean).join(' → ') || '—'}
              </td>
              <td class="px-2 py-1.5 whitespace-nowrap text-muted">{b.recovery ?? '—'}</td>
              <td class="px-2 py-1.5"><StatusPill status={b.status} /></td>
            </tr>
          {:else}
            <tr><td colspan="6" class="px-3 py-6 text-center text-muted">TLNV chưa mô tả ngoại lệ nào.</td></tr>
          {/each}
        </tbody>
      </table>
    {:else if section === 'apis'}
      {#if flow.apis.length === 0}
        <div class="px-4 py-8 text-center text-[12px] text-muted">
          Chưa có danh mục API. Bấm <b>AI map code</b> để Kounter quét service và mã lỗi thực tế.
        </div>
      {:else}
        <div class="flex flex-col gap-2 p-2">
          {#each flow.apis as a (a.id)}
            <div class="rounded-[12px] border bg-surface/70 p-2.5 {selected?.id === a.id ? 'border-accent' : 'border-line'}">
              <button type="button" class="flex w-full flex-wrap items-center gap-2 text-left" onclick={() => onselect({ kind: 'api', id: a.id })}>
                <span class="font-mono text-[10px] font-semibold text-lavender">{a.id}</span>
                <span class="rounded-[6px] border px-1.5 font-mono text-[10px] font-bold {METHOD_TONE[(a.method ?? '').toUpperCase()] ?? 'text-muted border-line'}">
                  {(a.method ?? '').toUpperCase()}
                </span>
                <span class="font-mono text-[11.5px] text-fg-strong">{a.path}</span>
                {#if (a.usedBy ?? []).length > 0}
                  <span class="ml-auto text-[10px] text-subtle">dùng ở {(a.usedBy ?? []).join(', ')}</span>
                {/if}
              </button>
              {#if asList(a.req).length > 0 || asList(a.res).length > 0}
                <div class="mt-1.5 grid grid-cols-2 gap-2 text-[10.5px]">
                  <div><span class="text-subtle">Request:</span> <span class="font-mono text-muted">{asList(a.req).join(', ')}</span></div>
                  <div><span class="text-subtle">Response:</span> <span class="font-mono text-muted">{asList(a.res).join(', ')}</span></div>
                </div>
              {/if}
              {#if (a.errors ?? []).length > 0}
                <table class="mt-1.5 w-full text-[10.5px]">
                  <tbody>
                    {#each a.errors ?? [] as e, i (i)}
                      <tr class="border-t border-line/60 align-top">
                        <td class="py-1 pr-2 font-mono font-semibold whitespace-nowrap text-danger">{e.errorCode ?? e.code}</td>
                        <td class="py-1 pr-2 text-fg">{e.meaning}</td>
                        <td class="py-1 pr-2 whitespace-nowrap">
                          {#if e.handledBy}
                            <button type="button" class="font-mono text-lavender hover:underline" onclick={() => onselect({ kind: 'branch', id: e.handledBy ?? '' })}>
                              {e.handledBy}
                            </button>
                          {/if}
                        </td>
                        <td class="py-1 text-muted">{e.ui ?? ''}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    {:else}
      <table class="w-full border-collapse text-[11.5px]">
        <thead class="sticky top-0 z-10 bg-surface/95 text-left text-[10.5px] text-subtle backdrop-blur">
          <tr>
            <th class="px-2.5 py-2">ID</th>
            <th class="px-2 py-2">Text TLNV</th>
            <th class="px-2 py-2">Text trong code</th>
            <th class="px-2 py-2">Khớp</th>
          </tr>
        </thead>
        <tbody>
          {#each flow.messages as m (m.id)}
            <tr
              class="cursor-pointer border-t border-line/70 align-top hover:bg-surface-2/50 {selected?.id === m.id ? 'bg-accent-soft' : ''}"
              onclick={() => onselect({ kind: 'message', id: m.id })}
            >
              <td class="px-2.5 py-1.5 font-mono text-[10.5px] whitespace-nowrap text-lavender">{m.id}</td>
              <td class="px-2 py-1.5">{m.tlnv ?? '—'}</td>
              <td class="px-2 py-1.5">
                {m.code ?? '—'}
                {#if m.i18nKey}<div class="font-mono text-[10px] text-subtle">{m.i18nKey}</div>{/if}
              </td>
              <td class="px-2 py-1.5 whitespace-nowrap">
                {#if m.match === true}
                  <span class="text-success">✓ Khớp</span>
                {:else if m.match === false}
                  <span class="text-fuchsia">✗ Lệch</span>
                {:else}
                  <span class="text-subtle">?</span>
                {/if}
              </td>
            </tr>
          {:else}
            <tr><td colspan="4" class="px-3 py-6 text-center text-muted">Chưa có thông điệp.</td></tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
</div>
