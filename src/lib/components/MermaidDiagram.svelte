<script lang="ts">
  import { Check, Copy, Maximize2, X, ZoomIn, ZoomOut } from '@lucide/svelte';
  import { copyText } from '../native';
  import { ui } from '../stores/ui.svelte';
  import BrailleSpinner from './BrailleSpinner.svelte';

  interface Props {
    chart: string;
    incomplete?: boolean;
  }

  let { chart, incomplete = false }: Props = $props();

  let svgHtml = $state('');
  let renderError = $state('');
  let rendering = $state(false);
  let copied = $state(false);
  let expanded = $state(false);
  let modalZoom = $state(1);

  const uid = `mmd-${Math.random().toString(36).slice(2, 9)}`;

  $effect(() => {
    const src = chart.trim();
    const theme = ui.theme;
    if (incomplete || !src) {
      svgHtml = '';
      renderError = '';
      return;
    }
    let cancelled = false;
    rendering = true;
    renderError = '';

    void (async () => {
      try {
        const mod = await import('mermaid');
        const mermaid = mod.default;
        const isDark = theme === 'dark';
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: 'strict',
          htmlLabels: false,
          flowchart: { htmlLabels: false },
          theme: 'base',
          fontFamily: 'Source Sans 3, system-ui, sans-serif',
          themeVariables: isDark
            ? {
                darkMode: true,
                background: '#141414',
                primaryColor: '#1c1c1c',
                primaryTextColor: '#e6e6e6',
                primaryBorderColor: '#5b5b5b',
                lineColor: '#8d8d8d',
                secondaryColor: '#242424',
                tertiaryColor: '#1a1a1a',
                textColor: '#e6e6e6',
                mainBkg: '#1c1c1c',
                nodeBorder: '#5b5b5b',
                clusterBkg: '#181818',
                clusterBorder: '#434343',
                edgeLabelBackground: '#141414',
              }
            : {
                darkMode: false,
                background: '#f5f5f3',
                primaryColor: '#ffffff',
                primaryTextColor: '#1c1c1c',
                primaryBorderColor: '#a3a3a3',
                lineColor: '#525252',
                secondaryColor: '#efefef',
                tertiaryColor: '#f5f5f3',
                textColor: '#1c1c1c',
                mainBkg: '#ffffff',
                nodeBorder: '#a3a3a3',
                clusterBkg: '#f9f9f7',
                clusterBorder: '#d4d4d4',
                edgeLabelBackground: '#f5f5f3',
              },
        });
        const renderId = `${uid}-${Date.now().toString(36)}`;
        const { svg } = await mermaid.render(renderId, src);
        if (!cancelled) {
          svgHtml = svg;
          renderError = '';
        }
      } catch (err) {
        if (!cancelled) {
          svgHtml = '';
          renderError = err instanceof Error ? err.message : 'Không thể render sơ đồ Mermaid';
        }
      } finally {
        if (!cancelled) rendering = false;
      }
    })();

    return () => {
      cancelled = true;
    };
  });

  async function copyChart(): Promise<void> {
    await copyText(chart);
    copied = true;
    setTimeout(() => {
      copied = false;
    }, 1500);
  }
</script>

{#if incomplete || (rendering && !svgHtml)}
  <div class="my-2 flex items-center gap-2 py-3 font-mono text-[11px] text-muted">
    <BrailleSpinner label="Rendering Mermaid diagram" />
    <span>Rendering diagram…</span>
  </div>
{:else if renderError}
  <div class="group/md relative my-1">
    <button
      type="button"
      aria-label="Copy mermaid source"
      onclick={() => void copyChart()}
      class="absolute top-2 right-2 z-10 flex size-6 items-center justify-center rounded-md text-muted/75 opacity-0 transition-opacity hover:bg-surface-2 hover:text-fg-strong group-hover/md:opacity-100"
    >
      {#if copied}<Check size={13} class="text-success" />{:else}<Copy size={13} />{/if}
    </button>
    <div class="lh-code-block overflow-hidden">
      <div class="border-b border-line/60 px-3 py-1 font-mono text-[10.5px] text-warning">
        Mermaid preview lỗi: {renderError}
      </div>
      <pre class="overflow-x-auto px-3.5 py-2.5 font-mono text-[12px] leading-[1.5] text-fg">{chart}</pre>
    </div>
  </div>
{:else if svgHtml}
  <!-- LearnHarness Bare Mermaid: sits directly in message flow with hover Copy + Expand -->
  <div class="group/md relative my-2">
    <div class="absolute top-1 right-1 z-10 flex items-center gap-0.5 opacity-0 transition-opacity focus-within:opacity-100 group-hover/md:opacity-100">
      <button
        type="button"
        aria-label="Copy diagram source"
        onclick={() => void copyChart()}
        class="flex size-6 items-center justify-center rounded-md bg-bg/85 text-muted hover:bg-surface-2 hover:text-fg-strong"
      >
        {#if copied}<Check size={13} class="text-success" />{:else}<Copy size={13} />{/if}
      </button>
      <button
        type="button"
        aria-label="Phóng to sơ đồ"
        onclick={() => {
          modalZoom = 1;
          expanded = true;
        }}
        class="flex size-6 items-center justify-center rounded-md bg-bg/85 text-muted hover:bg-surface-2 hover:text-fg-strong"
      >
        <Maximize2 size={12.5} />
      </button>
    </div>
    <div class="lh-mermaid overflow-x-auto py-2">
      {@html svgHtml}
    </div>
  </div>
{/if}

{#if expanded && svgHtml}
  <div class="fixed inset-0 z-[70] flex flex-col bg-bg/95">
    <div class="flex h-11 shrink-0 items-center justify-between border-b border-line px-4">
      <span class="font-mono text-[12px] text-muted">Mermaid Diagram</span>
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          onclick={() => (modalZoom = Math.max(0.5, Number((modalZoom - 0.15).toFixed(2))))}
          aria-label="Thu nhỏ sơ đồ"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted hover:text-fg-strong"
        >
          <ZoomOut size={13} />
        </button>
        <span class="min-w-[42px] text-center font-mono text-[11px] text-fg">{Math.round(modalZoom * 100)}%</span>
        <button
          type="button"
          onclick={() => (modalZoom = Math.min(2.5, Number((modalZoom + 0.15).toFixed(2))))}
          aria-label="Phóng to sơ đồ"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted hover:text-fg-strong"
        >
          <ZoomIn size={13} />
        </button>
        <button
          type="button"
          onclick={() => void copyChart()}
          aria-label="Copy mã Mermaid"
          class="flex h-7 items-center gap-1 rounded-md border border-line bg-surface px-2 font-mono text-[11px] text-fg hover:bg-surface-2"
        >
          {#if copied}<Check size={12} class="text-success" /> Copied{:else}<Copy size={12} /> Copy{/if}
        </button>
        <button
          type="button"
          onclick={() => (expanded = false)}
          aria-label="Đóng xem phóng to"
          class="flex size-7 items-center justify-center rounded-md border border-line bg-surface text-muted hover:text-fg-strong"
        >
          <X size={14} />
        </button>
      </div>
    </div>
    <div class="flex min-h-0 flex-1 items-center justify-center overflow-auto p-8">
      <div
        class="lh-mermaid-full transition-transform"
        style={`transform: scale(${modalZoom}); transform-origin: center center;`}
      >
        {@html svgHtml}
      </div>
    </div>
  </div>
{/if}
