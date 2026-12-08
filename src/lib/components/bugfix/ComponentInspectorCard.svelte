<script lang="ts">
  import {
    AlertTriangle,
    FileCode2,
    Globe,
    Loader2,
    MessageSquare,
    MousePointerClick,
    Search,
    Type,
    X,
  } from '@lucide/svelte';
  import { api } from '../../api';
  import { ui } from '../../stores/ui.svelte';
  import type {
    ComponentInspectAction,
    ComponentInspectApi,
    ComponentInspectResponse,
    ComponentInspectText,
    GraphNode,
  } from '../../types';
  import { cx, errMessage, normalize } from '../../utils';

  interface Props {
    taskId: string;
    node: GraphNode;
  }

  let { taskId, node }: Props = $props();

  let info = $state<ComponentInspectResponse | null>(null);
  let loading = $state(false);
  let loadError = $state('');
  let subTab = $state<'texts' | 'actions' | 'apis'>('texts');
  let textFilter = $state('');

  let reqSeq = 0;

  $effect(() => {
    const tid = taskId;
    const nid = node.id;
    textFilter = '';

    if (!tid || !nid || node.kind !== 'component') {
      info = null;
      return;
    }

    const seq = ++reqSeq;
    loading = true;
    loadError = '';
    void api<ComponentInspectResponse>(`/api/tasks/${encodeURIComponent(tid)}/bugfix/graph/inspect`, {
      method: 'POST',
      body: { nodeId: nid },
    })
      .then((res) => {
        if (seq !== reqSeq) return;
        info = res;
        const texts = res.texts ?? [];
        const actions = res.actions ?? [];
        const apiList = res.apis ?? [];
        if (texts.length === 0 && actions.length > 0) {
          subTab = 'actions';
        } else if (texts.length === 0 && actions.length === 0 && apiList.length > 0) {
          subTab = 'apis';
        } else {
          subTab = 'texts';
        }
      })
      .catch((err) => {
        if (seq !== reqSeq) return;
        loadError = errMessage(err);
        info = null;
      })
      .finally(() => {
        if (seq === reqSeq) loading = false;
      });
  });

  const filteredTexts = $derived.by(() => {
    const list = info?.texts ?? [];
    const q = normalize(textFilter.trim());
    if (!q) return list;
    return list.filter(
      (t) => normalize(t.text).includes(q) || normalize(t.key).includes(q),
    );
  });

  function openTextSource(t: ComponentInspectText): void {
    if (t.key && t.i18nLine > 0) {
      ui.openCodeFile('src/assets/i18n/vi.json', t.i18nLine);
      return;
    }
    const htmlFile = info?.htmlFile || node.files.find((f) => f.endsWith('.html'));
    if (htmlFile) {
      ui.openCodeFile(htmlFile, t.htmlLine > 0 ? t.htmlLine : undefined);
    }
  }

  function askAiFixText(t: ComponentInspectText): void {
    const htmlFile = info?.htmlFile || node.relPath;
    const locParts: string[] = [];
    if (t.key) {
      locParts.push(
        t.i18nLine > 0
          ? `@src/assets/i18n/vi.json:${t.i18nLine} (key \`${t.key}\`)`
          : `key \`${t.key}\` trong \`vi.json\``,
      );
    }
    if (htmlFile) {
      locParts.push(t.htmlLine > 0 ? `@${htmlFile}:${t.htmlLine}` : `@${htmlFile}`);
    }
    const sharedWarn =
      t.sharedCount > 1
        ? `\nLưu ý: Key \`${t.key}\` đang dùng chung ở ${t.sharedCount} component — nếu chỉ sửa riêng ${node.label}, hãy tạo key mới thay vì sửa đè key chung.`
        : '';

    ui.sendToAgentChat({
      contextLabel: `Chữ UI · ${node.label}`,
      sourceTab: 'bugfix',
      mode: 'agent',
      directChat: true,
      prompt: `Mình muốn sửa đoạn chữ UI trong **${node.label}**:\n- Chữ hiện tại: "${t.text}"\n- Vị trí code: ${locParts.join(' · ')}${sharedWarn}\n\nHãy kiểm tra vị trí trên và hỏi/áp dụng chữ mới giúp mình.`,
    });
  }

  function openActionSource(act: ComponentInspectAction): void {
    if (info?.tsFile && act.tsLine > 0) {
      ui.openCodeFile(info.tsFile, act.tsLine);
      return;
    }
    const htmlFile = info?.htmlFile || node.files.find((f) => f.endsWith('.html'));
    if (htmlFile) {
      ui.openCodeFile(htmlFile, act.htmlLine > 0 ? act.htmlLine : undefined);
    } else if (node.relPath) {
      ui.openCodeFile(node.relPath);
    }
  }

  function formatFileLineRef(file: string | undefined, line: number, fallback: string): string {
    const clean = (file ?? '').trim();
    if (!clean) return fallback;
    return line > 0 ? `@${clean}:${line}` : `@${clean}`;
  }

  function askAiAboutAction(act: ComponentInspectAction): void {
    const tsRef = formatFileLineRef(info?.tsFile, act.tsLine, node.relPath);
    const htmlRef = info?.htmlFile && act.htmlLine > 0 ? `@${info.htmlFile}:${act.htmlLine}` : '';
    const labelLine = act.label ? `- Nhãn nút/vùng trên UI: "${act.label}"\n` : '';
    ui.sendToAgentChat({
      contextLabel: `Hành động · ${act.handler}()`,
      sourceTab: 'bugfix',
      mode: 'agent',
      directChat: true,
      prompt: `Kiểm tra luồng xử lý của nút/sự kiện trong **${node.label}**:\n${labelLine}- Sự kiện HTML: \`(${act.event})="${act.rawExpr}"\`${htmlRef ? ` (${htmlRef})` : ''}\n- Hàm xử lý TS: \`${act.handler}()\` (${tsRef})\n\nGiải thích nhanh luồng chạy hoặc kiểm tra bug ở hành động này.`,
    });
  }

  function methodBadgeCls(method: string): string {
    const upper = (method ?? '').trim().toUpperCase();
    if (upper === 'GET') return 'border-info/45 bg-info-soft/60 text-info';
    if (upper === 'POST') return 'border-success/45 bg-success-soft/60 text-success';
    if (upper === 'PUT' || upper === 'PATCH') return 'border-warning/45 bg-warning-soft/60 text-warning';
    if (upper === 'DELETE') return 'border-danger/45 bg-danger-soft/60 text-danger';
    return 'border-line bg-bg text-muted';
  }

  function openApiSource(item: ComponentInspectApi): void {
    const file = (item.serviceFile ?? '').trim() || info?.tsFile || node.relPath;
    if (!file) return;
    const line = item.serviceLine > 0 ? item.serviceLine : undefined;
    ui.openCodeFile(file, line);
  }

  function askAiAboutApi(item: ComponentInspectApi): void {
    const method = (item.method || 'GET').toUpperCase();
    const svcRef = formatFileLineRef(item.serviceFile, item.serviceLine, node.relPath);
    const fieldPreview = (item.fields ?? []).slice(0, 12).join(', ');
    const fieldLine = fieldPreview ? `- Trường dữ liệu bóc tách: \`${fieldPreview}\`\n` : '';
    const respLine = item.responseType ? `- Kiểu trả về: \`${item.responseType}\`\n` : '';
    ui.sendToAgentChat({
      contextLabel: `API · ${method} ${item.serviceName || item.url}`,
      sourceTab: 'bugfix',
      mode: 'agent',
      directChat: true,
      prompt: `Kiểm tra luồng gọi API trong **${node.label}**:\n- Endpoint: \`${method} ${item.url || '(chưa rõ URL)'}\`\n- Service: \`${item.serviceName || 'N/A'}\` (${svcRef})\n${respLine}${fieldLine}\nGiải thích mapping dữ liệu FE ↔ BE hoặc rà lỗi sai tên trường / kiểu dữ liệu ở API này.`,
    });
  }
</script>

{#if node.kind === 'component'}
  <div class="flex flex-col gap-2 rounded-[6px] border border-line bg-bg p-2.5">
    <!-- Top Header -->
    <div class="flex flex-wrap items-center justify-between gap-1.5">
      <div class="flex min-w-0 items-center gap-1.5">
        <span class="text-[11px] font-semibold text-fg-strong">Chữ &amp; Nút bấm thật</span>
        {#if info?.selector}
          <code class="truncate rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-muted" title="HTML selector của component">
            &lt;{info.selector}&gt;
          </code>
        {/if}
      </div>
    </div>

    <!-- Sub-tabs: Chữ hiển thị | Nút & Sự kiện | API & Trường -->
    {#if loading}
      <div class="flex h-[110px] items-center justify-center gap-2 rounded-[5px] border border-line bg-surface text-[11px] text-muted">
        <Loader2 size={13} class="animate-spin" />
        <span>Đang trích xuất chữ, nút bấm &amp; API…</span>
      </div>
    {:else if loadError}
      <div class="rounded-[5px] border border-danger/40 bg-danger-soft/40 p-2.5 text-[11px] text-danger">
        {loadError}
      </div>
    {:else if info}
      {@const apis = info.apis ?? []}
      <div class="inline-flex w-fit flex-wrap rounded-[4px] border border-line bg-surface p-0.5 font-mono text-[10.5px]">
        <button
          type="button"
          onclick={() => (subTab = 'texts')}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[3px] px-2 transition-colors',
            subTab === 'texts' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <Type size={11} aria-hidden="true" />
          <span>Chữ hiển thị ({info.texts.length})</span>
        </button>
        <button
          type="button"
          onclick={() => (subTab = 'actions')}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[3px] px-2 transition-colors',
            subTab === 'actions' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <MousePointerClick size={11} aria-hidden="true" />
          <span>Nút &amp; Sự kiện ({info.actions.length})</span>
        </button>
        <button
          type="button"
          onclick={() => (subTab = 'apis')}
          class={cx(
            'inline-flex h-6 items-center gap-1 rounded-[3px] px-2 transition-colors',
            subTab === 'apis' ? 'bg-surface-2 font-medium text-fg-strong' : 'text-muted hover:text-fg-strong',
          )}
        >
          <Globe size={11} aria-hidden="true" />
          <span>API &amp; Trường ({apis.length})</span>
        </button>
      </div>

      {#if subTab === 'texts'}
        {#if info.texts.length > 8}
          <div class="relative flex items-center">
            <Search size={11.5} class="pointer-events-none absolute left-2 text-muted" aria-hidden="true" />
            <input
              type="text"
              bind:value={textFilter}
              placeholder="Lọc chữ nhanh trong component…"
              aria-label="Lọc chữ trong component"
              class="h-6.5 w-full rounded-[4px] border border-line bg-surface pr-6 pl-6.5 text-[11px] text-fg-strong placeholder:text-muted/70 focus:border-line-strong"
            />
            {#if textFilter}
              <button
                type="button"
                onclick={() => (textFilter = '')}
                aria-label="Xóa lọc chữ"
                class="absolute right-1.5 text-muted hover:text-fg-strong"
              >
                <X size={11} />
              </button>
            {/if}
          </div>
        {/if}

        {#if filteredTexts.length === 0}
          <p class="py-2 text-[11px] text-muted">
            {info.texts.length === 0
              ? 'Component này chưa có chữ UI hoặc i18n trong template.'
              : 'Không khớp từ khóa lọc.'}
          </p>
        {:else}
          <div class="flex max-h-[260px] flex-col gap-1 overflow-y-auto pr-0.5">
            {#each filteredTexts as item (`${item.key}:${item.htmlLine}:${item.text}`)}
              <div class="flex items-start justify-between gap-2 rounded-[5px] border border-line/80 bg-surface px-2.5 py-1.5">
                <div class="min-w-0 flex-1">
                  <div class="text-[11.5px] leading-snug font-medium text-fg-strong">
                    “{item.text}”
                  </div>
                  <div class="mt-0.5 flex flex-wrap items-center gap-1.5 font-mono text-[9.5px] text-muted">
                    {#if item.key}
                      <span class="truncate text-info" title={item.key}>
                        vi.json{item.i18nLine > 0 ? `:L${item.i18nLine}` : ''}
                      </span>
                    {:else if item.htmlLine > 0}
                      <span>.html:L{item.htmlLine}</span>
                    {/if}
                    {#if item.kind === 'placeholder'}
                      <span class="rounded border border-line bg-bg px-1 text-[9px]">Placeholder</span>
                    {/if}
                    {#if item.sharedCount > 1}
                      <span
                        class="inline-flex items-center gap-0.5 rounded border border-warning/50 bg-warning-soft/50 px-1 text-[9px] text-warning"
                        title={`Key này đang dùng chung ở ${item.sharedCount} component`}
                      >
                        <AlertTriangle size={9} aria-hidden="true" />
                        Dùng chung {item.sharedCount} chỗ
                      </span>
                    {/if}
                  </div>
                </div>

                <div class="flex shrink-0 items-center gap-1 pt-0.5">
                  <button
                    type="button"
                    onclick={() => openTextSource(item)}
                    aria-label={`Mở code cho "${item.text}"`}
                    title="Mở đúng dòng trong vi.json / HTML"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <FileCode2 size={11} />
                  </button>
                  <button
                    type="button"
                    onclick={() => askAiFixText(item)}
                    aria-label={`Nhờ AI sửa "${item.text}"`}
                    title={`Đưa sang ${ui.agentLabel} Chat để sửa chữ này`}
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <MessageSquare size={11} />
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else if subTab === 'actions'}
        {#if info.actions.length === 0}
          <p class="py-2 text-[11px] text-muted">
            Chưa phát hiện sự kiện <code class="font-mono">(click)</code> / <code class="font-mono">(input)</code> nào trong template.
          </p>
        {:else}
          <div class="flex max-h-[260px] flex-col gap-1 overflow-y-auto pr-0.5">
            {#each info.actions as act (`${act.event}:${act.handler}:${act.htmlLine}`)}
              <div class="flex items-start justify-between gap-2 rounded-[5px] border border-line/80 bg-surface px-2.5 py-1.5">
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="rounded border border-info/45 bg-info-soft/60 px-1 font-mono text-[9.5px] text-info">
                      ({act.event})
                    </span>
                    <span class="truncate font-mono text-[11px] font-medium text-fg-strong" title={act.rawExpr}>
                      {act.handler}()
                    </span>
                  </div>
                  {#if act.label}
                    <div class="mt-0.5 truncate text-[11px] text-fg">
                      Nút / vùng: “{act.label}”
                    </div>
                  {/if}
                  <div class="mt-0.5 flex flex-wrap gap-2 font-mono text-[9.5px] text-muted">
                    {#if act.htmlLine > 0}
                      <span>.html:L{act.htmlLine}</span>
                    {/if}
                    {#if act.tsLine > 0}
                      <span class="text-success">.ts:L{act.tsLine}</span>
                    {/if}
                  </div>
                </div>

                <div class="flex shrink-0 items-center gap-1 pt-0.5">
                  <button
                    type="button"
                    onclick={() => openActionSource(act)}
                    aria-label={`Mở hàm ${act.handler} trong code`}
                    title="Mở đúng dòng hàm xử lý"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <FileCode2 size={11} />
                  </button>
                  <button
                    type="button"
                    onclick={() => askAiAboutAction(act)}
                    aria-label={`Hỏi AI về ${act.handler}`}
                    title="Hỏi AI hoặc sửa lỗi ở hành động này"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <MessageSquare size={11} />
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        {#if apis.length === 0}
          <p class="py-2 text-[11px] text-muted">
            Chưa phát hiện lời gọi API nào gắn trực tiếp với component hoặc service liên quan.
          </p>
        {:else}
          <div class="flex max-h-[260px] flex-col gap-1.5 overflow-y-auto pr-0.5">
            {#each apis as apiItem, idx (`${apiItem.method}:${apiItem.url}:${apiItem.serviceFile}:${apiItem.serviceLine}:${idx}`)}
              {@const methodUpper = (apiItem.method || 'GET').toUpperCase()}
              {@const allFields = apiItem.fields ?? []}
              {@const visibleFields = allFields.slice(0, 8)}
              {@const extraFieldCount = allFields.length - visibleFields.length}
              <div class="flex items-start justify-between gap-2 rounded-[5px] border border-line/80 bg-surface px-2.5 py-2">
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span
                      class={cx(
                        'rounded border px-1.5 py-0.5 font-mono text-[9.5px] font-semibold',
                        methodBadgeCls(methodUpper),
                      )}
                    >
                      {methodUpper}
                    </span>
                    <span
                      class="min-w-0 flex-1 truncate font-mono text-[11px] font-medium text-fg-strong"
                      title={apiItem.url || 'Chưa rõ URL'}
                    >
                      {apiItem.url || '(chưa rõ URL)'}
                    </span>
                  </div>

                  <div class="flex flex-wrap items-center gap-2 font-mono text-[10px] text-muted">
                    {#if apiItem.serviceName}
                      <span class="text-fg">{apiItem.serviceName}</span>
                    {/if}
                    {#if apiItem.serviceFile}
                      <span class="truncate" title={apiItem.serviceFile}>
                        {apiItem.serviceFile}{apiItem.serviceLine > 0 ? `:L${apiItem.serviceLine}` : ''}
                      </span>
                    {/if}
                    {#if apiItem.responseType}
                      <span class="rounded border border-line bg-bg px-1 text-[9.5px] text-muted">
                        {apiItem.responseType}
                      </span>
                    {/if}
                  </div>

                  {#if visibleFields.length > 0}
                    <div class="flex flex-wrap items-center gap-1 pt-0.5">
                      {#each visibleFields as fieldName, fieldIdx (`${fieldName}:${fieldIdx}`)}
                        <span class="rounded border border-line bg-bg px-1.5 py-0.5 font-mono text-[9.5px] text-fg">
                          {fieldName}
                        </span>
                      {/each}
                      {#if extraFieldCount > 0}
                        <span
                          class="rounded border border-line bg-surface-2 px-1.5 py-0.5 font-mono text-[9.5px] text-muted"
                          title={allFields.slice(8).join(', ')}
                        >
                          +{extraFieldCount}
                        </span>
                      {/if}
                    </div>
                  {/if}
                </div>

                <div class="flex shrink-0 items-center gap-1 pt-0.5">
                  <button
                    type="button"
                    onclick={() => openApiSource(apiItem)}
                    disabled={!apiItem.serviceFile && !info.tsFile && !node.relPath}
                    aria-label={`Mở code service cho ${apiItem.url || apiItem.serviceName}`}
                    title="Mở file service đúng dòng"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong disabled:opacity-45"
                  >
                    <FileCode2 size={11} />
                  </button>
                  <button
                    type="button"
                    onclick={() => askAiAboutApi(apiItem)}
                    aria-label={`Hỏi AI về API ${apiItem.url || apiItem.serviceName}`}
                    title="Hỏi AI về mapping trường / lỗi ở API này"
                    class="flex size-6 items-center justify-center rounded-[4px] border border-line bg-bg text-muted hover:bg-surface-2 hover:text-fg-strong"
                  >
                    <MessageSquare size={11} />
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {/if}
    {/if}
  </div>
{/if}
