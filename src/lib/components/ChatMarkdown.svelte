<script lang="ts">
  import { Check, Copy, ExternalLink, FileCode2 } from '@lucide/svelte';
  import { onDestroy, untrack } from 'svelte';
  import { highlightCode } from '../highlight';
  import { parseMarkdown, type InlineToken } from '../markdown';
  import { copyText, openExternal } from '../native';
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import MermaidDiagram from './MermaidDiagram.svelte';

  /**
   * LearnHarness Chrome Melt Markdown renderer:
   * - 16px Source Sans 3 reading prose with 1.5 leading & 900 Black headings
   * - Melted code blocks: zero header bar, recessed darker well + 1px border + hover corner copy icon
   * - Melted prose tables: content-hugging full-border rectangle, hairline dividers, prose font size + hover corner copy (as Markdown)
   * - Sharp-corner high-contrast hairline callouts for > [!IMPORTANT] / [!NOTE] / [!WARNING]
   */
  interface Props {
    content: string;
    streaming?: boolean;
    compact?: boolean;
  }

  let { content, streaming = false, compact = false }: Props = $props();

  // Streaming perf: coalesce token bursts into at most one markdown re-parse per animation frame
  let renderContent = $state(untrack(() => content));
  let parseRaf = 0;
  $effect(() => {
    const next = content;
    if (!streaming || typeof requestAnimationFrame === 'undefined') {
      if (parseRaf) cancelAnimationFrame(parseRaf);
      parseRaf = 0;
      renderContent = next;
      return;
    }
    if (parseRaf) return;
    parseRaf = requestAnimationFrame(() => {
      parseRaf = 0;
      renderContent = content;
    });
  });
  onDestroy(() => {
    if (parseRaf) cancelAnimationFrame(parseRaf);
  });

  const blocks = $derived(parseMarkdown(renderContent));
  let copiedKey = $state<string | null>(null);

  async function copySource(text: string, key: string): Promise<void> {
    if (!text) return;
    await copyText(text);
    copiedKey = key;
    setTimeout(() => {
      if (copiedKey === key) copiedKey = null;
    }, 1500);
  }

  function inlineToPlain(tokens: InlineToken[]): string {
    return tokens
      .map((t) => {
        if (t.kind === 'text' || t.kind === 'code') return t.text;
        if (t.kind === 'file' || t.kind === 'link') return t.label;
        return inlineToPlain(t.children);
      })
      .join('');
  }

  function tableToMarkdown(headers: InlineToken[][], rows: InlineToken[][][]): string {
    const h = headers.map((c) => inlineToPlain(c).replace(/\|/g, '\\|'));
    const sep = h.map(() => '---');
    const body = rows.map((r) => `| ${r.map((c) => inlineToPlain(c).replace(/\|/g, '\\|')).join(' | ')} |`);
    return [`| ${h.join(' | ')} |`, `| ${sep.join(' | ')} |`, ...body].join('\n');
  }

  function openFile(absPath: string, href?: string): void {
    if (!absPath) return;
    const repo = (tasks.selected?.repoPath || '').replace(/\/+$/, '');
    const normAbs = absPath.replace(/\\/g, '/');
    if (repo && normAbs.startsWith(`${repo}/`)) {
      const rel = normAbs.slice(repo.length + 1);
      const lineMatch = href ? /#L(\d+)/i.exec(href) : null;
      const lineNum = lineMatch ? Number.parseInt(lineMatch[1], 10) : undefined;
      ui.openCodeFile(rel, Number.isFinite(lineNum) ? lineNum : undefined);
      return;
    }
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
      <code class="lh-inline-code rounded px-1.5 py-[1px] font-mono text-[0.84em] break-words text-(--lh-ink-code)">
        {tok.text}
      </code>
    {:else if tok.kind === 'bold'}
      <strong>{@render renderInline(tok.children)}</strong>
    {:else if tok.kind === 'italic'}
      <em class="italic">{@render renderInline(tok.children)}</em>
    {:else if tok.kind === 'strike'}
      <del class="line-through opacity-65">{@render renderInline(tok.children)}</del>
    {:else if tok.kind === 'file'}
      <button
        type="button"
        title={tok.absPath}
        onclick={() => openFile(tok.absPath, tok.href)}
        class="lh-inline-code mx-0.5 inline-flex max-w-full cursor-pointer items-center gap-1 rounded px-1.5 py-[1px] align-baseline font-mono text-[0.82em] text-fg-strong transition-colors hover:border-line-strong hover:bg-surface-2"
      >
        <FileCode2 size={11} class="shrink-0 text-muted" aria-hidden="true" />
        <span class="truncate">{tok.label}</span>
      </button>
    {:else if tok.kind === 'link'}
      <button
        type="button"
        title={tok.href}
        onclick={() => void openExternal(tok.href)}
        class="inline-flex items-center gap-0.5 text-fg-strong underline decoration-muted/60 underline-offset-3 transition-colors hover:decoration-fg-strong"
      >
        <span class="break-all">{tok.label}</span>
        <ExternalLink size={11} class="shrink-0 opacity-70" aria-hidden="true" />
      </button>
    {/if}
  {/each}
{/snippet}

<div
  class={compact
    ? 'flex flex-col gap-2 font-prose text-[14px] leading-[1.5] text-muted'
    : 'lh-chat-prose flex flex-col gap-3.5'}
  data-selectable
>
  {#each blocks as blk, bi (bi)}
    {#if blk.kind === 'heading'}
      {#if blk.level === 1}
        <h1 class="mt-3 text-[22px] leading-[1.3]">
          {@render renderInline(blk.tokens)}
        </h1>
      {:else if blk.level === 2}
        <h2 class="mt-2.5 text-[19px] leading-[1.35]">
          {@render renderInline(blk.tokens)}
        </h2>
      {:else if blk.level === 3}
        <h3 class="mt-1.5 text-[17px] leading-[1.4]">
          {@render renderInline(blk.tokens)}
        </h3>
      {:else}
        <h4 class="mt-1 text-[16px] leading-[1.4]">
          {@render renderInline(blk.tokens)}
        </h4>
      {/if}
    {:else if blk.kind === 'paragraph'}
      <p class="break-words">
        {@render renderInline(blk.tokens)}{#if streaming && bi === blocks.length - 1}<span
            class="ml-1 inline-block h-[1.05em] w-[2px] translate-y-[2px] bg-fg-strong opacity-80"
          ></span>{/if}
      </p>
    {:else if blk.kind === 'hr'}
      <hr class="my-2 border-line" />
    {:else if blk.kind === 'callout'}
      <!-- LearnHarness Key-Idea Callout: sharp corners, white hairline stroke, no bg, hugs content -->
      <div
        data-alert-kind={blk.alertKind}
        class="my-1 w-fit max-w-full border border-fg-strong/85 px-4 py-3 text-fg"
      >
        {#each blk.lines as cLine, ci (ci)}
          <p class={ci > 0 ? 'mt-1.5' : ''}>{@render renderInline(cLine)}</p>
        {/each}
      </div>
    {:else if blk.kind === 'quote'}
      <blockquote class="my-1 border-l-4 border-muted/35 pl-4 text-muted italic">
        {#each blk.lines as qLine, qi (qi)}
          <p class={qi > 0 ? 'mt-1' : ''}>{@render renderInline(qLine)}</p>
        {/each}
      </blockquote>
    {:else if blk.kind === 'list'}
      <ul class="flex flex-col gap-1.5 pl-6">
        {#each blk.items as item, ii (ii)}
          <li
            class="relative flex items-start gap-2"
            style={item.indent > 0 ? `padding-left: ${item.indent * 18}px;` : undefined}
          >
            {#if item.ordered}
              <span class="mt-[1px] min-w-[1.25rem] shrink-0 font-mono text-[13px] font-medium text-muted tabular-nums">
                {item.marker ?? ii + 1}.
              </span>
            {:else}
              <span class="shrink-0 select-none text-muted/80" aria-hidden="true">•</span>
            {/if}
            <span class="min-w-0 flex-1 break-words">{@render renderInline(item.tokens)}</span>
          </li>
        {/each}
      </ul>
    {:else if blk.kind === 'code'}
      {#if blk.lang.trim().toLowerCase() === 'mermaid'}
        <MermaidDiagram chart={blk.code} incomplete={Boolean(blk.incomplete && streaming)} />
      {:else}
        <!-- LearnHarness Chrome Melt Code Block: zero header bar, recessed well, syntax color + hover corner copy -->
        {@const key = `code-${bi}`}
        {@const skipHighlight = Boolean(blk.incomplete && streaming)}
        {@const highlighted = skipHighlight ? '' : highlightCode(blk.code, blk.lang)}
        <div class="group/md relative">
          <button
            type="button"
            aria-label="Copy code"
            onclick={() => void copySource(blk.code, key)}
            class="absolute top-2 right-2 z-10 flex size-6 items-center justify-center rounded-md text-muted/75 opacity-0 transition-opacity hover:bg-surface-2 hover:text-fg-strong focus-visible:opacity-100 group-hover/md:opacity-100"
          >
            {#if copiedKey === key}
              <Check size={13} class="text-success" />
            {:else}
              <Copy size={13} />
            {/if}
          </button>
          <div class="lh-code-block overflow-hidden">
            {#if skipHighlight}
              <!-- Unclosed fence while streaming: plain text avoids re-highlighting the whole block per token -->
              <pre class="overflow-x-auto px-3.5 py-2.5 font-mono text-[12.5px] leading-[1.55] text-fg"><code>{blk.code}</code></pre>
            {:else}
              <pre class="overflow-x-auto px-3.5 py-2.5 font-mono text-[12.5px] leading-[1.55] text-fg"><code>{@html highlighted}</code></pre>
            {/if}
          </div>
        </div>
      {/if}
    {:else if blk.kind === 'table'}
      <!-- LearnHarness Chrome Melt Table: content-hugging rectangle, hairline dividers, hover corner copy -->
      {@const key = `tbl-${bi}`}
      <div class="group/md relative my-1 w-fit max-w-full">
        <button
          type="button"
          aria-label="Copy table as Markdown"
          onclick={() => void copySource(tableToMarkdown(blk.headers, blk.rows), key)}
          class="absolute top-1.5 right-1.5 z-10 flex size-6 items-center justify-center rounded-md bg-bg/85 text-muted/75 opacity-0 transition-opacity hover:bg-surface-2 hover:text-fg-strong focus-visible:opacity-100 group-hover/md:opacity-100"
        >
          {#if copiedKey === key}
            <Check size={13} class="text-success" />
          {:else}
            <Copy size={13} />
          {/if}
        </button>
        <div class="overflow-x-auto">
          <table class="lh-table text-left">
            <thead>
              <tr>
                {#each blk.headers as hCell, hi (hi)}
                  <th class="font-semibold text-fg-strong">{@render renderInline(hCell)}</th>
                {/each}
              </tr>
            </thead>
            <tbody>
              {#each blk.rows as row, ri (ri)}
                <tr>
                  {#each row as cell, ci (ci)}
                    <td class="text-fg">{@render renderInline(cell)}</td>
                  {/each}
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>
    {/if}
  {/each}

  {#if streaming && (blocks.length === 0 || blocks[blocks.length - 1].kind !== 'paragraph')}
    <span class="inline-block h-[1.05em] w-[2px] bg-fg-strong opacity-80"></span>
  {/if}
</div>
