<script lang="ts">
  import type { ViRow } from '$lib/types';
  import { formatDuration, formatMs } from '$lib/utils/format';

  interface Props {
    rows: ViRow[];
  }

  let { rows }: Props = $props();
  let hoverIdx = $state<number | null>(null);

  const W = 820;
  const H = 250;
  const PAD = { top: 18, right: 56, bottom: 28, left: 56 };
  const plotW = W - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;

  const stats = $derived.by(() => {
    if (rows.length === 0) return null;
    let minV = Infinity;
    let maxV = 0;
    let sumV = 0;
    let minI = Infinity;
    let maxI = -Infinity;
    let sumI = 0;
    let peakMw = 0;

    for (const r of rows) {
      minV = Math.min(minV, r.min_mv, r.avg_mv);
      maxV = Math.max(maxV, r.avg_mv);
      sumV += r.avg_mv;
      minI = Math.min(minI, r.avg_ma, r.peak_ma);
      maxI = Math.max(maxI, r.avg_ma, r.peak_ma);
      sumI += r.avg_ma;
      peakMw = Math.max(peakMw, Math.abs(r.avg_mv * r.peak_ma) / 1000);
    }

    const t0 = rows[0].elapsed_ms;
    const t1 = rows[rows.length - 1].elapsed_ms;

    // Pad vertical ranges nicely so flat traces stay centered and readable.
    const vMin = Math.max(0, Math.floor((minV - 500) / 1000) * 1000);
    const vMax = Math.max(vMin + 1000, Math.ceil((maxV + 500) / 1000) * 1000);
    const iMin = Math.min(0, Math.floor((minI - 200) / 500) * 500);
    const iMax = Math.max(iMin + 500, Math.ceil((maxI + 200) / 500) * 500);

    return {
      t0,
      t1,
      durationMs: Math.max(0, t1 - t0),
      minV,
      maxV,
      avgV: sumV / rows.length,
      minI,
      maxI,
      avgI: sumI / rows.length,
      peakW: peakMw / 1000,
      vMin,
      vMax,
      iMin,
      iMax,
    };
  });

  function xAt(ms: number): number {
    if (!stats || stats.t1 === stats.t0) return PAD.left + plotW / 2;
    return PAD.left + ((ms - stats.t0) / (stats.t1 - stats.t0)) * plotW;
  }

  function yVolt(mv: number): number {
    if (!stats) return PAD.top + plotH;
    return PAD.top + plotH - ((mv - stats.vMin) / (stats.vMax - stats.vMin)) * plotH;
  }

  function yCurr(ma: number): number {
    if (!stats) return PAD.top + plotH;
    return PAD.top + plotH - ((ma - stats.iMin) / (stats.iMax - stats.iMin)) * plotH;
  }

  // Downsample only if very large (> 1000 points) for smooth SVG rendering.
  const sampled = $derived.by(() => {
    if (rows.length <= 1000) return rows;
    const step = Math.ceil(rows.length / 1000);
    const out: ViRow[] = [];
    for (let i = 0; i < rows.length; i += step) out.push(rows[i]);
    if (out.at(-1) !== rows.at(-1)) out.push(rows[rows.length - 1]);
    return out;
  });

  function polyline(points: [number, number][]): string {
    return points.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
  }

  const paths = $derived.by(() => {
    if (!stats) return null;
    return {
      avgV: polyline(sampled.map((r) => [xAt(r.elapsed_ms), yVolt(r.avg_mv)])),
      minV: polyline(sampled.map((r) => [xAt(r.elapsed_ms), yVolt(r.min_mv)])),
      avgI: polyline(sampled.map((r) => [xAt(r.elapsed_ms), yCurr(r.avg_ma)])),
      peakI: polyline(sampled.map((r) => [xAt(r.elapsed_ms), yCurr(r.peak_ma)])),
    };
  });

  function onPointerMove(event: PointerEvent) {
    if (!stats || sampled.length === 0) return;
    const svg = event.currentTarget as SVGSVGElement;
    const rect = svg.getBoundingClientRect();
    const x = ((event.clientX - rect.left) / rect.width) * W;
    const frac = Math.max(0, Math.min(1, (x - PAD.left) / plotW));
    const targetMs = stats.t0 + frac * (stats.t1 - stats.t0);
    let best = 0;
    let bestDist = Infinity;
    for (let i = 0; i < sampled.length; i++) {
      const d = Math.abs(sampled[i].elapsed_ms - targetMs);
      if (d < bestDist) {
        bestDist = d;
        best = i;
      }
    }
    hoverIdx = best;
  }

  const hovered = $derived(hoverIdx !== null ? (sampled[hoverIdx] ?? null) : null);
</script>

{#if stats && paths}
  <div class="mb-3.5 grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-2.5">
    <div
      class="flex flex-col gap-0.5 rounded-lg border border-slate-200 bg-slate-50 px-3 py-2.5 text-xs dark:border-slate-800 dark:bg-slate-900"
    >
      <span class="text-slate-500 dark:text-slate-400">Duration</span>
      <strong class="font-mono text-sm">{formatDuration(stats.t1)}</strong>
    </div>
    <div
      class="flex flex-col gap-0.5 rounded-lg border border-slate-200 bg-slate-50 px-3 py-2.5 text-xs dark:border-slate-800 dark:bg-slate-900"
    >
      <span class="text-slate-500 dark:text-slate-400">Voltage (avg / min / max)</span>
      <strong class="font-mono text-sm">
        {(stats.avgV / 1000).toFixed(2)}V / {(stats.minV / 1000).toFixed(2)}V / {(
          stats.maxV / 1000
        ).toFixed(2)}V
      </strong>
    </div>
    <div
      class="flex flex-col gap-0.5 rounded-lg border border-slate-200 bg-slate-50 px-3 py-2.5 text-xs dark:border-slate-800 dark:bg-slate-900"
    >
      <span class="text-slate-500 dark:text-slate-400">Current (avg / peak)</span>
      <strong class="font-mono text-sm">
        {(stats.avgI / 1000).toFixed(3)}A / {(stats.maxI / 1000).toFixed(3)}A
      </strong>
    </div>
    <div
      class="flex flex-col gap-0.5 rounded-lg border border-slate-200 bg-slate-50 px-3 py-2.5 text-xs dark:border-slate-800 dark:bg-slate-900"
    >
      <span class="text-slate-500 dark:text-slate-400">Peak Power</span>
      <strong class="font-mono text-sm">{stats.peakW.toFixed(1)} W</strong>
    </div>
  </div>

  <div
    class="rounded-lg border border-slate-200 bg-slate-50 p-3 dark:border-slate-800 dark:bg-slate-900"
  >
    <div class="mb-2 flex flex-wrap items-center gap-3 text-xs">
      <span class="inline-flex items-center gap-1.5">
        <i class="inline-block h-0.75 w-2.5 rounded-full bg-blue-500"></i> Avg V
      </span>
      <span class="inline-flex items-center gap-1.5">
        <i class="inline-block h-0.75 w-2.5 rounded-full bg-blue-300"></i> Min V dip
      </span>
      <span class="inline-flex items-center gap-1.5">
        <i class="inline-block h-0.75 w-2.5 rounded-full bg-amber-500"></i> Avg I
      </span>
      <span class="inline-flex items-center gap-1.5">
        <i class="inline-block h-0.75 w-2.5 rounded-full bg-red-500"></i> Peak I
      </span>
      {#if hovered}
        <span class="ml-auto font-mono text-xs">
          {formatMs(hovered.elapsed_ms)} · {(hovered.avg_mv / 1000).toFixed(3)}V (min {(
            hovered.min_mv / 1000
          ).toFixed(3)}V) · {(hovered.avg_ma / 1000).toFixed(3)}A (peak {(
            hovered.peak_ma / 1000
          ).toFixed(3)}A)
        </span>
      {:else}
        <span class="ml-auto text-xs text-slate-500 dark:text-slate-400">
          Hover chart to inspect sample
        </span>
      {/if}
    </div>

    <svg
      viewBox="0 0 {W} {H}"
      class="block h-auto w-full touch-none"
      role="img"
      aria-label="Voltage and current chart"
      onpointermove={onPointerMove}
      onpointerleave={() => (hoverIdx = null)}
    >
      {#each [0, 0.25, 0.5, 0.75, 1] as frac (frac)}
        {@const y = PAD.top + plotH * (1 - frac)}
        {@const vLabel = (stats.vMin + (stats.vMax - stats.vMin) * frac) / 1000}
        {@const iLabel = (stats.iMin + (stats.iMax - stats.iMin) * frac) / 1000}
        <line
          x1={PAD.left}
          x2={W - PAD.right}
          y1={y}
          y2={y}
          class="stroke-slate-200 dark:stroke-slate-800"
          stroke-width="1"
          stroke-dasharray="2 3"
        />
        <text
          x={PAD.left - 8}
          y={y + 4}
          text-anchor="end"
          class="fill-blue-500 font-mono text-[11px]"
        >
          {vLabel.toFixed(1)}V
        </text>
        <text
          x={W - PAD.right + 8}
          y={y + 4}
          text-anchor="start"
          class="fill-amber-500 font-mono text-[11px]"
        >
          {iLabel.toFixed(2)}A
        </text>
      {/each}

      <polyline
        points={paths.minV}
        class="fill-none stroke-blue-300"
        stroke-width="1.25"
        stroke-dasharray="3 2"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      <polyline
        points={paths.avgV}
        class="fill-none stroke-blue-500"
        stroke-width="2"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      <polyline
        points={paths.peakI}
        class="fill-none stroke-red-500/80"
        stroke-width="1.25"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      <polyline
        points={paths.avgI}
        class="fill-none stroke-amber-500"
        stroke-width="2"
        stroke-linejoin="round"
        stroke-linecap="round"
      />

      {#if hovered}
        {@const hx = xAt(hovered.elapsed_ms)}
        <line
          x1={hx}
          x2={hx}
          y1={PAD.top}
          y2={PAD.top + plotH}
          class="stroke-slate-900/35 dark:stroke-slate-100/35"
          stroke-width="1"
        />
        <circle cx={hx} cy={yVolt(hovered.avg_mv)} r="3.5" class="fill-blue-500" />
        <circle cx={hx} cy={yCurr(hovered.avg_ma)} r="3.5" class="fill-amber-500" />
      {/if}

      <text
        x={PAD.left}
        y={H - 6}
        text-anchor="start"
        class="fill-slate-500 font-mono text-[11px] dark:fill-slate-400"
      >
        {formatMs(stats.t0)}
      </text>
      <text
        x={W - PAD.right}
        y={H - 6}
        text-anchor="end"
        class="fill-slate-500 font-mono text-[11px] dark:fill-slate-400"
      >
        {formatMs(stats.t1)}
      </text>
    </svg>
  </div>
{/if}
