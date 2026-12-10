<script lang="ts">
  import ViChart from '$lib/components/ViChart.svelte';
  import type { LogSessionSummary, PdPacket, ViRow } from '$lib/types';
  import { downloadText } from '$lib/utils/export';
  import { formatBytes, formatDuration, formatMs, hex32 } from '$lib/utils/format';

  interface Props {
    sessions: LogSessionSummary[];
    getViRows: (session: number) => ViRow[];
    getPdPackets: (session: number) => PdPacket[];
    getCsvText: (filename: string) => string;
  }

  let { sessions, getViRows, getPdPackets, getCsvText }: Props = $props();

  const sessionIds = $derived.by(() => {
    const ids = Array.from(new Set(sessions.map((s) => s.session)));
    ids.sort((a, b) => b - a);
    return ids;
  });

  let activeSession = $state<number | null>(null);
  let pdSearch = $state('');
  let hideGoodCrc = $state(false);
  let showViTable = $state(false);

  $effect(() => {
    if (sessionIds.length === 0) {
      activeSession = null;
    } else if (activeSession === null || !sessionIds.includes(activeSession)) {
      activeSession = sessionIds[0];
    }
  });

  const activeViMeta = $derived(
    sessions.find((s) => s.session === activeSession && s.stream === 'vi') ?? null,
  );
  const activePdMeta = $derived(
    sessions.find((s) => s.session === activeSession && s.stream === 'pd') ?? null,
  );
  const viRows = $derived(activeViMeta ? getViRows(activeViMeta.session) : []);
  const pdPackets = $derived(activePdMeta ? getPdPackets(activePdMeta.session) : []);

  const filteredPackets = $derived.by(() => {
    const q = pdSearch.trim().toLowerCase();
    return pdPackets.filter((p) => {
      if (hideGoodCrc && p.message === 'GoodCRC') return false;
      if (!q) return true;
      return (
        p.message.toLowerCase().includes(q) ||
        p.summary.toLowerCase().includes(q) ||
        p.sop.toLowerCase().includes(q) ||
        p.words.some((w) => hex32(w).includes(q))
      );
    });
  });

  function downloadCsv(meta: LogSessionSummary) {
    downloadText(getCsvText(meta.filename), meta.filename, 'text/csv;charset=utf-8');
  }
</script>

{#if sessions.length === 0}
  <div
    class="rounded-xl border border-dashed border-slate-300 px-4 py-12 text-center dark:border-slate-700"
  >
    <p class="font-medium">No charging log sessions found in this storage file.</p>
    <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
      Enable <strong>Charging Logs</strong> in Settings or hold <strong>Left + Right</strong> on the meter
      to start a session.
    </p>
  </div>
{:else}
  <div class="mb-4 flex flex-wrap gap-2">
    {#each sessionIds as id (id)}
      {@const vi = sessions.find((s) => s.session === id && s.stream === 'vi')}
      {@const pd = sessions.find((s) => s.session === id && s.stream === 'pd')}
      <button
        type="button"
        class={[
          'flex cursor-pointer items-baseline gap-2 rounded-lg border bg-slate-50 px-3 py-1.5 text-sm transition dark:bg-slate-900',
          activeSession === id
            ? 'border-blue-600 ring-1 ring-blue-600 dark:border-blue-400 dark:ring-blue-400'
            : 'border-slate-200 hover:border-slate-400 dark:border-slate-800 dark:hover:border-slate-600',
        ]}
        onclick={() => (activeSession = id)}
      >
        <strong>Session {id}</strong>
        <span class="text-xs text-slate-500 dark:text-slate-400">
          {#if vi}{vi.row_count} VI{/if}
          {#if vi && pd}
            ·
          {/if}
          {#if pd}{pd.packet_count} PD{/if}
        </span>
      </button>
    {/each}
  </div>

  {#if activeViMeta}
    <section class="mb-6">
      <div class="mb-3 flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-base font-semibold">Voltage &amp; Current ({activeViMeta.filename})</h3>
          <span class="text-xs text-slate-500 dark:text-slate-400">
            {activeViMeta.row_count} samples · {formatDuration(activeViMeta.duration_ms)} ·
            {formatBytes(activeViMeta.csv_bytes)}
          </span>
        </div>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={() => (showViTable = !showViTable)}
          >
            {showViTable ? 'Hide table' : 'Show table'}
          </button>
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={() => downloadCsv(activeViMeta)}
          >
            Download CSV
          </button>
        </div>
      </div>

      <ViChart rows={viRows} />

      {#if showViTable}
        <div
          class="mt-3 max-h-115 overflow-auto rounded-lg border border-slate-200 bg-slate-50 dark:border-slate-800 dark:bg-slate-900"
        >
          <table class="w-full border-collapse text-left text-xs">
            <thead>
              <tr
                class="sticky top-0 border-b border-slate-200 bg-slate-100 font-semibold dark:border-slate-800 dark:bg-slate-800"
              >
                <th class="px-2.5 py-2">Time</th>
                <th class="px-2.5 py-2">Avg V</th>
                <th class="px-2.5 py-2">Min V</th>
                <th class="px-2.5 py-2">Avg I</th>
                <th class="px-2.5 py-2">Peak I</th>
              </tr>
            </thead>
            <tbody>
              {#each viRows.slice(0, 500) as r, idx (`${r.elapsed_ms}-${idx}`)}
                <tr class="border-b border-slate-200 font-mono dark:border-slate-800">
                  <td class="px-2.5 py-1.5">{formatMs(r.elapsed_ms)}</td>
                  <td class="px-2.5 py-1.5">{(r.avg_mv / 1000).toFixed(3)} V</td>
                  <td class="px-2.5 py-1.5">{(r.min_mv / 1000).toFixed(3)} V</td>
                  <td class="px-2.5 py-1.5">{(r.avg_ma / 1000).toFixed(3)} A</td>
                  <td class="px-2.5 py-1.5">{(r.peak_ma / 1000).toFixed(3)} A</td>
                </tr>
              {/each}
            </tbody>
          </table>
          {#if viRows.length > 500}
            <p class="px-3 py-2 text-xs text-slate-500 dark:text-slate-400">
              Showing first 500 of {viRows.length} rows — download CSV for all rows.
            </p>
          {/if}
        </div>
      {/if}
    </section>
  {/if}

  {#if activePdMeta}
    <section class="mb-6">
      <div class="mb-3 flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-base font-semibold">USB PD Traffic ({activePdMeta.filename})</h3>
          <span class="text-xs text-slate-500 dark:text-slate-400">
            {activePdMeta.packet_count} packets ({activePdMeta.row_count} words) ·
            {formatBytes(activePdMeta.csv_bytes)}
          </span>
        </div>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={() => downloadCsv(activePdMeta)}
          >
            Download CSV
          </button>
        </div>
      </div>

      <div class="mb-2.5 flex flex-wrap items-center gap-2.5">
        <input
          type="search"
          class="min-w-60 flex-1 rounded-md border border-slate-200 bg-slate-50 px-3 py-1.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-blue-500 focus:outline-none dark:border-slate-700 dark:bg-slate-900 dark:text-slate-100"
          placeholder="Filter by message (SourceCapabilities, Request, Epr, 0x…)…"
          bind:value={pdSearch}
        />
        <label class="inline-flex cursor-pointer items-center gap-1.5 text-xs">
          <input type="checkbox" class="accent-blue-600" bind:checked={hideGoodCrc} />
          Hide GoodCRC
        </label>
        <span class="text-xs text-slate-500 dark:text-slate-400">
          {filteredPackets.length} / {pdPackets.length}
        </span>
      </div>

      <div
        class="max-h-115 overflow-auto rounded-lg border border-slate-200 bg-slate-50 dark:border-slate-800 dark:bg-slate-900"
      >
        <table class="w-full border-collapse text-left text-xs">
          <thead>
            <tr
              class="sticky top-0 border-b border-slate-200 bg-slate-100 font-semibold dark:border-slate-800 dark:bg-slate-800"
            >
              <th class="px-2.5 py-2">Time</th>
              <th class="px-2.5 py-2">SOP</th>
              <th class="px-2.5 py-2">Message</th>
              <th class="px-2.5 py-2">Details</th>
              <th class="px-2.5 py-2">Raw words</th>
            </tr>
          </thead>
          <tbody>
            {#each filteredPackets.slice(0, 500) as pkt (`${pkt.elapsed_ms}-${pkt.packet_id}`)}
              <tr class="border-b border-slate-200 align-top dark:border-slate-800">
                <td class="px-2.5 py-1.5 font-mono whitespace-nowrap">
                  {formatMs(pkt.elapsed_ms)}
                </td>
                <td class="px-2.5 py-1.5 font-mono">{pkt.sop}</td>
                <td class="px-2.5 py-1.5 font-semibold">{pkt.message}</td>
                <td class="px-2.5 py-1.5">{pkt.summary}</td>
                <td
                  class="px-2.5 py-1.5 font-mono text-[11px] break-all text-slate-500 dark:text-slate-400"
                >
                  {pkt.words.map(hex32).join(' ')}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        {#if filteredPackets.length > 500}
          <p class="px-3 py-2 text-xs text-slate-500 dark:text-slate-400">
            Showing first 500 of {filteredPackets.length} packets — refine filter or download CSV.
          </p>
        {/if}
      </div>
    </section>
  {/if}
{/if}
