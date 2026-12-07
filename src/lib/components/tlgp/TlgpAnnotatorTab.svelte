<script lang="ts">
  import {
    ArrowLeft,
    CornerDownRight,
    FileOutput,
    ImagePlus,
    Layers,
    Save,
    ScanSearch,
    Trash2,
  } from '@lucide/svelte';
  import type {
    TlgpBadgePosition,
    TlgpBoxComponent,
    TlgpMediaItem,
    TlgpRenderStyle,
    TlgpWorkspace,
    TlgpWorkspaceResponse,
  } from '../../types';
  import { cx, isImeComposing } from '../../utils';
  import TlgpAnnotatorCanvas from '../TlgpAnnotatorCanvas.svelte';
  import Button from '../ui/Button.svelte';
  import EmptyState from '../ui/EmptyState.svelte';
  import Select, { type SelectOption } from '../ui/Select.svelte';

  interface Props {
    wsLoading: boolean;
    workspace: TlgpWorkspace | null;
    wsMeta: TlgpWorkspaceResponse | null;
    imageUrl: string;
    currentParentId: string | null;
    selectedBoxId: string | null;
    canSuggestFigma: boolean;
    hasMultipleImages: boolean;
    suggesting: boolean;
    scaffolding: boolean;
    compilingDocx: boolean;
    addingImages: boolean;
    parentComp: TlgpBoxComponent | null;
    activeItem: TlgpMediaItem | null;
    currentLevelBoxes: TlgpBoxComponent[];
    badgePosOptions: SelectOption[];
    onaddimages: () => void | Promise<void>;
    onbacktoauto: () => void;
    onworkspacechange: (next: TlgpWorkspace) => void;
    onsuggest: () => void | Promise<void>;
    onscaffold: () => void | Promise<unknown>;
    onapplystyleallimages: (rs: TlgpRenderStyle) => void | Promise<void>;
    onupdateboxlabel: (boxId: string, label: string) => void;
    onupdateboxpos: (boxId: string, pos: TlgpBadgePosition) => void;
    ondeletebox: (boxId: string) => void;
    oncompiledocx: () => void | Promise<void>;
  }

  let {
    wsLoading,
    workspace,
    wsMeta,
    imageUrl,
    currentParentId = $bindable(),
    selectedBoxId = $bindable(),
    canSuggestFigma,
    hasMultipleImages,
    suggesting,
    scaffolding,
    compilingDocx,
    addingImages,
    parentComp,
    activeItem,
    currentLevelBoxes,
    badgePosOptions,
    onaddimages,
    onbacktoauto,
    onworkspacechange,
    onsuggest,
    onscaffold,
    onapplystyleallimages,
    onupdateboxlabel,
    onupdateboxpos,
    ondeletebox,
    oncompiledocx,
  }: Props = $props();
</script>

{#if wsLoading && !workspace}
  <div class="flex flex-1 items-center justify-center p-6 text-[12px] text-muted">
    Đang chuẩn bị ảnh và khung TLGP…
  </div>
{:else if !wsMeta?.hasImage || !workspace}
  <div class="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
    <EmptyState
      icon={ImagePlus}
      title={wsMeta?.message || 'Chưa có ảnh màn hình để chỉnh khung.'}
    />
    <div class="flex flex-wrap justify-center gap-2">
      <Button variant="primary" icon={ImagePlus} loading={addingImages} onclick={() => void onaddimages()}>
        + Thêm ảnh…
      </Button>
      <Button variant="ghost" icon={ArrowLeft} onclick={onbacktoauto}>
        Về Tạo TLGP
      </Button>
    </div>
  </div>
{:else}
  <div class="grid min-h-0 flex-1 grid-cols-1 divide-y divide-line @min-[960px]:grid-cols-[minmax(0,1fr)_296px] @min-[960px]:divide-x @min-[960px]:divide-y-0">
    <div class="min-h-0 overflow-hidden p-3">
      <TlgpAnnotatorCanvas
        {workspace}
        {imageUrl}
        {currentParentId}
        {selectedBoxId}
        {canSuggestFigma}
        {hasMultipleImages}
        {suggesting}
        saving={scaffolding}
        onworkspacechange={onworkspacechange}
        onselect={(id) => (selectedBoxId = id)}
        ondrilldown={(pid) => {
          currentParentId = pid;
          selectedBoxId = null;
        }}
        {onsuggest}
        onscaffold={() => void onscaffold()}
        onapplystyleallimages={(rs) => void onapplystyleallimages(rs)}
      />
    </div>

    <aside class="flex min-h-0 flex-col overflow-hidden bg-bg">
      <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line px-3">
        <div class="flex min-w-0 items-center gap-1.5">
          <Layers size={12} class="shrink-0 text-muted" aria-hidden="true" />
          <span class="truncate text-[11.5px] font-medium text-fg-strong">
            {parentComp ? `#${parentComp.number} ${parentComp.label || 'Khối con'}` : activeItem?.name || 'Các khung'}
          </span>
          <span class="shrink-0 font-mono text-[10px] text-muted tabular-nums">{currentLevelBoxes.length}/20</span>
        </div>
        {#if currentParentId}
          <Button
            size="xs"
            variant="ghost"
            icon={ArrowLeft}
            onclick={() => {
              currentParentId = parentComp?.parentId ?? null;
              selectedBoxId = null;
            }}
          >
            Lên
          </Button>
        {/if}
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto">
        {#if currentLevelBoxes.length === 0}
          <div class="p-6 text-center text-[11.5px] text-muted">
            Kéo chuột trên ảnh bên trái để vẽ khung số <strong class="font-medium text-fg">1, 2, 3…</strong>
            {#if canSuggestFigma && !currentParentId}
              <div class="mt-3 flex justify-center">
                <Button size="xs" variant="soft" icon={ScanSearch} loading={suggesting} onclick={() => void onsuggest()}>
                  Gợi ý từ Figma
                </Button>
              </div>
            {/if}
          </div>
        {:else}
          <div class="divide-y divide-line">
            {#each currentLevelBoxes as box (box.id)}
              {@const active = box.id === selectedBoxId}
              <div
                role="button"
                tabindex="0"
                onclick={() => (selectedBoxId = box.id)}
                onkeydown={(e) => {
                  if (e.key === 'Enter' && !isImeComposing(e)) selectedBoxId = box.id;
                }}
                class={cx(
                  'flex items-center gap-1.5 px-2.5 py-1.5 transition-colors',
                  active ? 'bg-surface-2' : 'hover:bg-surface/60',
                )}
              >
                <span class="flex size-5 shrink-0 items-center justify-center rounded-full border border-[#dc2626] bg-white text-[9.5px] font-bold text-[#dc2626]">
                  {box.number}
                </span>

                <input
                  value={box.label}
                  aria-label={`Tên thành phần số ${box.number}`}
                  onclick={(e) => e.stopPropagation()}
                  oninput={(e) => onupdateboxlabel(box.id, (e.currentTarget as HTMLInputElement).value)}
                  placeholder={`Thành phần #${box.number}…`}
                  class="min-w-0 flex-1 rounded-[3px] bg-transparent px-1 text-[11.5px] text-fg placeholder:text-muted/60 focus:bg-bg"
                />

                <Select
                  inputSize="xs"
                  align="right"
                  minMenuWidth={136}
                  class="w-11 shrink-0"
                  ariaLabel="Vị trí số thứ tự"
                  title="Vị trí số thứ tự"
                  options={badgePosOptions}
                  value={box.style?.badgePosition ?? workspace.renderStyle?.defaultPosition ?? 'top_left'}
                  onvaluechange={(val) => onupdateboxpos(box.id, val as TlgpBadgePosition)}
                />

                <button
                  type="button"
                  title="Khoanh phần tử con"
                  onclick={(e) => {
                    e.stopPropagation();
                    selectedBoxId = null;
                    currentParentId = box.id;
                  }}
                  class={cx(
                    'inline-flex h-6 shrink-0 items-center gap-0.5 rounded-[3px] px-1 font-mono text-[10px] transition-colors',
                    box.childrenIds.length > 0
                      ? 'bg-surface text-fg-strong'
                      : 'text-muted hover:bg-surface hover:text-fg-strong',
                  )}
                >
                  <CornerDownRight size={10.5} />
                  {box.childrenIds.length || ''}
                </button>

                <button
                  type="button"
                  title="Xóa khung này"
                  aria-label={`Xóa khung ${box.number}`}
                  onclick={(e) => {
                    e.stopPropagation();
                    ondeletebox(box.id);
                  }}
                  class="flex size-5.5 shrink-0 items-center justify-center rounded-[3px] text-muted hover:bg-danger-soft hover:text-danger"
                >
                  <Trash2 size={11} />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>

      <div class="flex shrink-0 flex-col gap-1.5 border-t border-line bg-bg p-3">
        <Button
          size="sm"
          class="w-full"
          variant="soft"
          icon={Save}
          loading={scaffolding}
          disabled={currentLevelBoxes.length > 20}
          onclick={() => void onscaffold()}
        >
          Lưu khung &amp; vẽ lại ảnh
        </Button>
        <Button
          size="sm"
          class="w-full"
          variant="primary"
          icon={FileOutput}
          loading={compilingDocx}
          disabled={currentLevelBoxes.length > 20}
          onclick={async () => {
            await onscaffold();
            await oncompiledocx();
          }}
        >
          Lưu &amp; Xuất .docx
        </Button>
      </div>
    </aside>
  </div>
{/if}
