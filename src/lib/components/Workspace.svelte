<script lang="ts">
  import { tasks } from '../stores/tasks.svelte';
  import { ui } from '../stores/ui.svelte';
  import type { Task } from '../types';
  import InputsView from '../views/InputsView.svelte';
  import LiveAuditView from '../views/LiveAuditView.svelte';
  import TlgpView from '../views/TlgpView.svelte';
  import VdiView from '../views/VdiView.svelte';
  import BizflowView from '../views/BizflowView.svelte';
  import ConfigRow from './ConfigRow.svelte';

  let { task }: { task: Task } = $props();
</script>

<div class="flex min-h-0 flex-1 flex-col gap-2.5 overflow-hidden">
  {#if !ui.configCollapsed}
    <div class="glass-chrome shrink-0 animate-fade-in rounded-[18px] px-4 py-2.5">
      <ConfigRow {task} />
    </div>
  {/if}

  <!-- Floating Dark Fintech Claymorphism 3-Pillar Canvas -->
  <main
    class={`min-h-0 flex-1 overflow-y-auto px-0.5 py-0.5 ${
      ui.activeTab === 'tlgp' || ui.activeTab === 'live' || ui.activeTab === 'bizflow'
        ? 'min-[1060px]:overflow-hidden'
        : 'min-[1180px]:overflow-hidden'
    }`}
  >
    {#key `${tasks.selectedId ?? ''}:${ui.activeTab}`}
      <div class="h-full min-h-0 animate-view-in">
        {#if ui.activeTab === 'inputs'}
          <InputsView {task} />
        {:else if ui.activeTab === 'live'}
          <LiveAuditView {task} />
        {:else if ui.activeTab === 'vdi'}
          <VdiView {task} />
        {:else if ui.activeTab === 'bizflow'}
          <BizflowView {task} />
        {:else}
          <TlgpView {task} />
        {/if}
      </div>
    {/key}
  </main>
</div>
