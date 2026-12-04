<script lang="ts">
  import { Check, Copy, ExternalLink, FileCode2 } from '@lucide/svelte';
  import { parseMarkdown, type InlineToken } from '../markdown';
  import { copyText, openExternal } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { toasts } from '../stores/toasts.svelte';

  interface Props {
    content: string;
    streaming?: boolean;
  }

  let { content, streaming = false }: Props = $props();

  const blocks = $derived(parseMarkdown(content));
  let copiedIdx = $state<number | null>(null);

  async function copyCodeBlock(code: string, idx: number): Promise<void> {
    await copyText(code);
    copiedIdx = idx;
    toasts.show('Đã copy đoạn mã', 'success', 1800, { silentLog: true });
    setTimeout(() => {
      if (copiedIdx === idx) copiedIdx = null;
    }, 1500);
  }

  function openFile(absPath: string): void {
    if (!absPath) return;
    void tasks.openPath(absPath, false);
  }
</script>

{#snippet renderInline(tokens: InlineToken[])}
  {#each tokens as tok, ti (ti)}
    {#if tok.kind === 'text'}
      {#each tok.text.split('\n') as seg, si (si)}
        {#if si > 0}<br />{/if}{seg}
      {/each}
    {:else if tok.kind === 'code'}
      <code class="rounded-[5px] border border-line bg-surface-2/95 px-1.5 py-[1px] font-mono text-[11.5px] text-fg-strong break-words">
        {tok.text}
      </code>
    {:else if tok.kind === 'bold'}
      <strong class="font-semibold text-fg-strong">{@render renderInline(tok.children)}</strong>
    {:else if tok.kind === 'italic'}
      <em class="italic text-fg/90">{@render renderInline(tok.children)}</em>
    {:else if tok.kind === 'strike'}
      <del class="line-through opacity-65">{@render renderInline(tok.children)}</del>
    {:else if tok.kind === 'file'}
      <button
        type="button"
        title={tok.absPath}
        onclick={() => openFile(tok.absPath)}
        class="mx-0.5 inline-flex max-w-full cursor-pointer items-center gap-1 rounded-full border border-accent/35 bg-accent-soft/80 px-2 py-[1px] align-baseline font-mono text-[11px] leading-[1.38] font-medium text-lavender transition-colors hover:border-accent/70 hover:bg-accent/25 hover:text-fg-strong"
      >
        <FileCode2 size={10.5} class="shrink-0 text-orchid" />
        <span class="truncate">{tok.label}</span>
      </button>
    {:else if tok.kind === 'link'}
      <button
        type="button"
        title={tok.href}
        onclick={() => void openExternal(tok.href)}
        class="inline-flex items-center gap-0.5 text-orchid underline decoration-orchid/40 underline-offset-2 transition-colors hover:text-fg-strong hover:decoration-orchid"
      >
        <span class="break-all">{tok.label}</span>
        <ExternalLink size={10.5} class="shrink-0" />
      </button>
    {/if}
  {/each}
{/snippet}

<div class="flex flex-col gap-2.5 text-[12.8px] leading-[1.62] text-fg" data-selectable>
  {#each blocks as blk, bi (bi)}
    {#if blk.kind === 'heading'}
      {#if blk.level === 1}
        <h1 class="mt-2 border-b border-line pb-1 text-[16px] font-semibold tracking-tight text-fg-strong">
          {@render renderInline(blk.tokens)}
        </h1>
      {:else if blk.level === 2}
        <h2 class="mt-1.5 text-[14.5px] font-semibold tracking-tight text-fg-strong">
          {@render renderInline(blk.tokens)}
        </h2>
      {:else if blk.level === 3}
        <h3 class="mt-1 text-[13.5px] font-semibold text-fg-strong">
          {@render renderInline(blk.tokens)}
        </h3>
      {:else}
        <h4 class="mt-0.5 text-[12.8px] font-semibold text-lavender">
          {@render renderInline(blk.tokens)}
        </h4>
      {/if}
    {:else if blk.kind === 'paragraph'}
      <p class="break-words">
        {@render renderInline(blk.tokens)}{#if streaming && bi === blocks.length - 1}<span
            class="ml-1 inline-block h-3.5 w-1.5 translate-y-0.5 animate-pulse rounded-xs bg-accent"
          ></span>{/if}
      </p>
    {:else if blk.kind === 'hr'}
      <hr class="my-1 border-line" />
    {:else if blk.kind === 'quote'}
      <blockquote class="rounded-r-[10px] border-l-2 border-accent bg-accent-soft/35 px-3.5 py-2 text-[12.3px] text-fg/90">
        {#each blk.lines as qLine, qi (qi)}
          <p class={qi > 0 ? 'mt-1' : ''}>{@render renderInline(qLine)}</p>
        {/each}
      </blockquote>
    {:else if blk.kind === 'list'}
      <ul class="flex flex-col gap-1.5 pl-0.5">
        {#each blk.items as item, ii (ii)}
          <li
            class="flex items-start gap-2"
            style={item.indent > 0 ? `padding-left: ${item.indent * 16}px;` : undefined}
          >
            {#if item.ordered}
              <span class="mt-[1px] shrink-0 font-mono text-[11.5px] font-semibold text-orchid tabular-nums">
                {item.marker ?? ii + 1}.
              </span>
            {:else}
              <span
                class="mt-[8px] size-1.5 shrink-0 rounded-full {item.indent > 0
                  ? 'border border-accent/80 bg-transparent'
                  : 'bg-accent'}"
              ></span>
            {/if}
            <span class="min-w-0 flex-1 break-words">{@render renderInline(item.tokens)}</span>
          </li>
        {/each}
      </ul>
    {:else if blk.kind === 'code'}
      <div class="overflow-hidden rounded-[12px] border border-line bg-bg/85 shadow-inner">
        <div class="flex h-8 items-center justify-between border-b border-line bg-surface/75 px-3">
          <span class="font-mono text-[10.5px] font-medium text-muted lowercase">
            {blk.lang || 'code'}
          </span>
          <button
            type="button"
            onclick={() => void copyCodeBlock(blk.code, bi)}
            class="inline-flex h-6 items-center gap-1 rounded-full border border-line bg-surface-2 px-2 text-[10.5px] font-medium text-muted transition-colors hover:border-accent/45 hover:text-fg-strong"
          >
            {#if copiedIdx === bi}
              <Check size={11} class="text-success" />
              <span class="text-success">Đã copy</span>
            {:else}
              <Copy size={11} class="text-orchid" />
              <span>Copy</span>
            {/if}
          </button>
        </div>
        <pre class="mono overflow-x-auto px-3.5 py-2.5 text-[11.8px] leading-relaxed text-fg">{blk.code}</pre>
      </div>
    {:else if blk.kind === 'table'}
      <div class="overflow-x-auto rounded-[12px] border border-line bg-surface/55">
        <table class="w-full border-collapse text-left text-[12px]">
          <thead>
            <tr class="border-b border-line bg-surface-2/75">
              {#each blk.headers as hCell, hi (hi)}
                <th class="px-3 py-2 font-semibold text-fg-strong">{@render renderInline(hCell)}</th>
              {/each}
            </tr>
          </thead>
          <tbody class="divide-y divide-line">
            {#each blk.rows as row, ri (ri)}
              <tr class="transition-colors hover:bg-surface-2/40">
                {#each row as cell, ci (ci)}
                  <td class="px-3 py-2 align-top text-fg/95">{@render renderInline(cell)}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {/each}

  {#if streaming && (blocks.length === 0 || blocks[blocks.length - 1].kind !== 'paragraph')}
    <span class="inline-block h-3.5 w-1.5 animate-pulse rounded-xs bg-accent"></span>
  {/if}
</div>
