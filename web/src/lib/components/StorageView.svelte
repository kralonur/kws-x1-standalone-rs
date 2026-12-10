<script lang="ts">
  import type { SectorInfo, StorageSummary } from '$lib/types';

  interface Props {
    summary: StorageSummary;
  }

  let { summary }: Props = $props();
  let copied = $state(false);

  const sectorAccent: Record<SectorInfo['kind'], string> = {
    FREE: 'border-l-slate-300 dark:border-l-slate-700',
    SNAPSHT: 'border-l-violet-500',
    'VI SEL2': 'border-l-blue-500',
    'PD SEL2': 'border-l-emerald-500',
    'PD OLD': 'border-l-amber-500',
    UNKNOWN: 'border-l-red-500',
  };

  async function copyStatus() {
    await navigator.clipboard.writeText(summary.status_txt);
    copied = true;
    setTimeout(() => {
      copied = false;
    }, 1500);
  }
</script>

<div class="mb-5 grid grid-cols-[repeat(auto-fit,minmax(170px,1fr))] gap-3">
  {#each summary.sectors as sector (sector.index)}
    <div
      class={[
        'flex flex-col gap-2 rounded-lg border border-l-4 border-slate-200 bg-slate-50 px-3.5 py-3 dark:border-slate-800 dark:bg-slate-900',
        sectorAccent[sector.kind],
      ]}
    >
      <div class="flex items-center justify-between gap-2">
        <span class="font-mono text-sm">Sector {sector.index}</span>
        <span
          class="rounded-full border border-slate-200 bg-slate-100 px-2 py-0.5 text-xs text-slate-600 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300"
        >
          {sector.kind}
        </span>
      </div>
      <div class="flex justify-between font-mono text-xs text-slate-500 dark:text-slate-400">
        {#if sector.free}
          <span>8 KiB free</span>
        {:else}
          <span>session {sector.first_session}</span>
          <span>{sector.slots} slots</span>
        {/if}
      </div>
    </div>
  {/each}
</div>

<section
  class="overflow-hidden rounded-lg border border-slate-200 bg-slate-50 dark:border-slate-800 dark:bg-slate-900"
>
  <div
    class="flex items-center justify-between border-b border-slate-200 px-3.5 py-2.5 text-sm dark:border-slate-800"
  >
    <strong>STATUS.TXT</strong>
    <button
      type="button"
      class="cursor-pointer rounded border border-slate-200 bg-white px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-950 dark:hover:border-blue-400"
      onclick={() => void copyStatus()}
    >
      {copied ? 'Copied' : 'Copy'}
    </button>
  </div>
  <pre
    class="overflow-auto bg-slate-100 p-3.5 font-mono text-xs leading-relaxed dark:bg-slate-950">{summary.status_txt}</pre>
</section>
