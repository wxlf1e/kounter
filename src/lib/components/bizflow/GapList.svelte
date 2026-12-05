<script lang="ts">
  import { AlertTriangle, CheckCircle2, XCircle } from '@lucide/svelte';
  import { SEVERITY_META, type BizFlow, type BizSelection, type BizSelectionKind, type BizValidation } from '../../bizflow';

  interface Props {
    flow: BizFlow;
    validation: BizValidation | null;
    selected: BizSelection | null;
    onselect: (sel: BizSelection) => void;
    resolveKind: (id: string) => BizSelectionKind | null;
  }

  let { flow, validation, selected, onselect, resolveKind }: Props = $props();

  const groups = $derived(
    (['high', 'medium', 'low'] as const).map((sev) => ({
      sev,
      items: flow.gaps.filter((g) => (g.severity ?? 'low') === sev),
    })),
  );

  const KIND_LABEL: Record<string, string> = {
    MISSING: 'Thiếu',
    DEVIATION: 'Lệch',
    PARTIAL: 'Một phần',
    EXTRA: 'Làm thêm',
    RISK: 'Rủi ro',
    DOC_CONFLICT: 'TLNV mâu thuẫn',
    TEXT: 'Text lệch',
  };

  function jump(ref?: string): void {
    if (!ref) return;
    const kind = resolveKind(ref);
    if (kind) onselect({ kind, id: ref });
  }
</script>

<div class="grid h-full min-h-0 grid-cols-1 gap-2.5 min-[1100px]:grid-cols-[minmax(0,1fr)_minmax(260px,0.6fr)]">
  <div class="clay-well flex min-h-0 flex-col gap-3 overflow-y-auto rounded-[14px] p-2.5">
    {#if flow.gaps.length === 0}
      <div class="flex flex-col items-center gap-1.5 py-8 text-center text-[12px] text-muted">
        <CheckCircle2 size={22} class="text-success" />
        Chưa ghi nhận gap nào. Sau khi <b>AI map code</b>, mọi mục <i>Chưa làm / Lệch / Một phần</i> sẽ tự xuất hiện ở đây.
      </div>
    {/if}
    {#each groups as g (g.sev)}
      {#if g.items.length > 0}
        <div class="flex flex-col gap-1.5">
          <span class="text-[11px] font-semibold text-subtle">
            Mức {SEVERITY_META[g.sev].label.toLowerCase()} · {g.items.length}
          </span>
          {#each g.items as gap (gap.id)}
            <div
              role="button"
              tabindex="0"
              onclick={() => jump(gap.ref)}
              onkeydown={(e) => e.key === 'Enter' && jump(gap.ref)}
              class="cursor-pointer rounded-[11px] border bg-surface/75 px-2.5 py-2 transition-colors hover:border-accent/55 {selected?.id === gap.ref
                ? 'border-accent'
                : 'border-line'}"
              style={`border-left: 4px solid var(--${g.sev === 'high' ? 'danger' : g.sev === 'medium' ? 'warning' : 'fg-subtle'})`}
            >
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="rounded-full border border-line px-1.5 text-[9.5px] font-semibold text-fg-strong">{KIND_LABEL[gap.kind ?? ''] ?? gap.kind}</span>
                {#if gap.ref}<span class="font-mono text-[10px] text-lavender">{gap.ref}</span>{/if}
                {#if gap.source === 'auto'}<span class="text-[9.5px] text-subtle">tự sinh</span>{/if}
              </div>
              <div class="mt-0.5 text-[12px] leading-snug text-fg-strong">{gap.title}</div>
              {#if gap.note}<div class="mt-0.5 text-[11px] text-muted">{gap.note}</div>{/if}
            </div>
          {/each}
        </div>
      {/if}
    {/each}
  </div>

  <div class="clay-well flex min-h-0 flex-col gap-1.5 overflow-y-auto rounded-[14px] p-2.5">
    <span class="text-[11px] font-semibold text-fg-strong">Kiểm tra tham chiếu</span>
    {#if !validation}
      <span class="text-[11px] text-muted">Chưa kiểm tra.</span>
    {:else}
      <div class="flex flex-wrap gap-1.5 text-[10.5px]">
        <span class="rounded-full border border-danger/35 bg-danger-soft px-2 py-0.5 text-danger">{validation.errors} lỗi</span>
        <span class="rounded-full border border-warning/35 bg-warning-soft px-2 py-0.5 text-warning">{validation.warnings} cảnh báo</span>
        <span class="rounded-full border border-line px-2 py-0.5 text-muted">
          {validation.checkedRefs - validation.brokenRefs}/{validation.checkedRefs} ref code hợp lệ
        </span>
      </div>
      {#each validation.issues as issue, i (i)}
        <div class="flex items-start gap-1.5 rounded-[9px] border border-line/70 bg-surface/60 px-2 py-1.5 text-[11px]">
          {#if issue.level === 'error'}
            <XCircle size={12} class="mt-0.5 shrink-0 text-danger" />
          {:else}
            <AlertTriangle size={12} class="mt-0.5 shrink-0 text-warning" />
          {/if}
          <div class="min-w-0">
            <div class="truncate font-mono text-[10px] text-subtle" title={issue.at}>{issue.at || '—'}</div>
            <div class="text-fg">{issue.message}</div>
          </div>
        </div>
      {:else}
        <span class="text-[11px] text-success">Mọi id, tham chiếu và dòng code đều hợp lệ.</span>
      {/each}
    {/if}
  </div>
</div>
