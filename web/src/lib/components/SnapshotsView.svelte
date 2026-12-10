<script lang="ts">
  import type { SnapshotSummary } from '$lib/types';
  import { bytesToBlob, downloadBlob, downloadText, webpBytesToPngBlob } from '$lib/utils/export';
  import { formatUptime } from '$lib/utils/format';

  interface Props {
    snapshots: SnapshotSummary[];
    getWebp: (index: number, full: boolean) => Uint8Array;
    getObjectUrl: (index: number, full: boolean) => string;
  }

  let { snapshots, getWebp, getObjectUrl }: Props = $props();

  let search = $state('');
  let pageFilter = $state('ALL');
  let selectedIndex = $state<number | null>(null);
  let showFull = $state(false);
  let copied = $state(false);

  const pageTypes = $derived.by(() => {
    const names = Array.from(
      new Set(snapshots.filter((s) => s.status === 'ok').map((s) => s.page_name)),
    ).sort();
    return ['ALL', ...names];
  });

  const filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return snapshots.filter((s) => {
      if (pageFilter !== 'ALL' && s.page_name !== pageFilter) return false;
      if (!q) return true;
      return (
        s.name.toLowerCase().includes(q) ||
        s.page_name.toLowerCase().includes(q) ||
        s.version.toLowerCase().includes(q) ||
        s.text.toLowerCase().includes(q)
      );
    });
  });

  const selected = $derived(
    selectedIndex !== null ? (snapshots.find((s) => s.index === selectedIndex) ?? null) : null,
  );

  const selectedPos = $derived(
    selected ? filtered.findIndex((s) => s.index === selected.index) : -1,
  );

  function openSnapshot(snap: SnapshotSummary) {
    if (snap.status !== 'ok') return;
    selectedIndex = snap.index;
    showFull = false;
    copied = false;
  }

  function closeModal() {
    selectedIndex = null;
  }

  function stepSelection(delta: number) {
    if (selectedPos < 0) return;
    let pos = selectedPos + delta;
    while (pos >= 0 && pos < filtered.length) {
      if (filtered[pos].status === 'ok') {
        selectedIndex = filtered[pos].index;
        showFull = false;
        copied = false;
        return;
      }
      pos += delta;
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (selected === null) return;
    if (event.key === 'Escape') {
      closeModal();
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault();
      stepSelection(-1);
    } else if (event.key === 'ArrowRight') {
      event.preventDefault();
      stepSelection(1);
    }
  }

  function downloadCurrentWebp(snap: SnapshotSummary, full: boolean) {
    const bytes = getWebp(snap.index, full);
    const suffix = full ? '_full' : '';
    downloadBlob(bytesToBlob(bytes, 'image/webp'), `${snap.name}${suffix}.webp`);
  }

  async function downloadCurrentPng(snap: SnapshotSummary, full: boolean) {
    const bytes = getWebp(snap.index, full);
    const png = await webpBytesToPngBlob(bytes);
    const suffix = full ? '_full' : '';
    downloadBlob(png, `${snap.name}${suffix}.png`);
  }

  async function copyText(text: string) {
    await navigator.clipboard.writeText(text);
    copied = true;
    setTimeout(() => {
      copied = false;
    }, 1500);
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if snapshots.length === 0}
  <div
    class="rounded-xl border border-dashed border-slate-300 px-4 py-12 text-center dark:border-slate-700"
  >
    <p class="font-medium">No snapshots found in this storage file.</p>
    <p class="mt-1 text-sm text-slate-500 dark:text-slate-400">
      Hold <strong>OK + Right</strong> on the meter (logger builds) to save a snapshot into
      <code class="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-xs dark:bg-slate-800">
        STORAGE.BIN
      </code>.
    </p>
  </div>
{:else}
  <div class="mb-4 flex flex-wrap items-center gap-2.5">
    <input
      type="search"
      class="min-w-56 flex-1 rounded-md border border-slate-200 bg-slate-50 px-3 py-1.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-blue-500 focus:outline-none dark:border-slate-700 dark:bg-slate-900 dark:text-slate-100"
      placeholder="Search text, page name, commit…"
      bind:value={search}
    />
    <select
      class="rounded-md border border-slate-200 bg-slate-50 px-2.5 py-1.5 text-sm text-slate-900 focus:border-blue-500 focus:outline-none dark:border-slate-700 dark:bg-slate-900 dark:text-slate-100"
      bind:value={pageFilter}
      aria-label="Filter by page"
    >
      {#each pageTypes as type (type)}
        <option value={type}>{type === 'ALL' ? 'All pages' : type}</option>
      {/each}
    </select>
    <span class="text-xs text-slate-500 dark:text-slate-400">
      {filtered.length} / {snapshots.length}
    </span>
  </div>

  <div class="grid grid-cols-[repeat(auto-fill,minmax(260px,1fr))] gap-3.5">
    {#each filtered as snap (snap.index)}
      <article
        class={[
          'flex flex-col overflow-hidden rounded-lg border border-slate-200 bg-slate-50 dark:border-slate-800 dark:bg-slate-900',
          snap.status !== 'ok' && 'opacity-75',
        ]}
      >
        {#if snap.status === 'ok'}
          <button
            type="button"
            class="block aspect-video w-full cursor-pointer bg-black p-0"
            onclick={() => openSnapshot(snap)}
          >
            <img
              class="block size-full object-contain image-pixelated"
              src={getObjectUrl(snap.index, false)}
              alt="{snap.name} — {snap.page_name}"
              loading="lazy"
            />
          </button>
        {:else}
          <div
            class="grid aspect-video place-items-center bg-slate-100 text-xs font-medium text-amber-700 dark:bg-slate-800 dark:text-amber-300"
          >
            Damaged / Unsupported
          </div>
        {/if}

        <div class="flex flex-col gap-2 p-3">
          <div class="flex items-center justify-between gap-2">
            <strong class="font-mono text-sm">{snap.name}</strong>
            <span
              class="rounded-full border border-slate-200 bg-slate-100 px-2 py-0.5 text-xs whitespace-nowrap text-slate-600 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300"
            >
              {snap.page_name}
            </span>
          </div>

          <div
            class="flex flex-wrap items-center gap-1.5 text-xs text-slate-500 dark:text-slate-400"
          >
            <span>uptime {formatUptime(snap.uptime_s)}</span>
            {#if snap.has_full}
              <span
                class="rounded-full border border-slate-200 bg-slate-100 px-2 py-0.5 text-[11px] text-slate-700 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300"
              >
                Full list
              </span>
            {/if}
            {#if snap.truncated}
              <span
                class="rounded-full border border-amber-300/70 bg-amber-50 px-2 py-0.5 text-[11px] text-amber-800 dark:border-amber-700/60 dark:bg-amber-950/40 dark:text-amber-300"
              >
                Truncated
              </span>
            {/if}
            {#if snap.warning}
              <span
                class="rounded-full border border-amber-300/70 bg-amber-50 px-2 py-0.5 text-[11px] text-amber-800 dark:border-amber-700/60 dark:bg-amber-950/40 dark:text-amber-300"
                title={snap.warning}
              >
                Notice
              </span>
            {/if}
          </div>

          {#if snap.status === 'ok'}
            <div class="mt-0.5 flex flex-wrap gap-1.5">
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-white px-2 py-1 text-xs font-medium text-slate-800 transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200 dark:hover:border-blue-400"
                onclick={() => openSnapshot(snap)}
              >
                Inspect
              </button>
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-white px-2 py-1 text-xs font-medium text-slate-800 transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200 dark:hover:border-blue-400"
                onclick={() => downloadCurrentWebp(snap, false)}
              >
                WebP
              </button>
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-white px-2 py-1 text-xs font-medium text-slate-800 transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200 dark:hover:border-blue-400"
                onclick={() => void downloadCurrentPng(snap, false)}
              >
                PNG
              </button>
              {#if snap.has_full}
                <button
                  type="button"
                  class="cursor-pointer rounded border border-slate-200 bg-white px-2 py-1 text-xs font-medium text-slate-800 transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-200 dark:hover:border-blue-400"
                  onclick={() => downloadCurrentWebp(snap, true)}
                >
                  Full
                </button>
              {/if}
            </div>
          {:else if snap.warning}
            <p class="text-xs text-amber-700 dark:text-amber-300">{snap.warning}</p>
          {/if}
        </div>
      </article>
    {/each}
  </div>
{/if}

{#if selected}
  <div
    class="fixed inset-0 z-40 grid place-items-center bg-black/65 p-4 backdrop-blur-xs"
    role="dialog"
    aria-modal="true"
    aria-label={selected.name}
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) closeModal();
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') closeModal();
    }}
  >
    <div
      class="flex max-h-[92vh] w-full max-w-5xl flex-col overflow-hidden rounded-xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-950"
    >
      <header
        class="flex flex-wrap items-center justify-between gap-3 border-b border-slate-200 px-4 py-3 dark:border-slate-800"
      >
        <div class="flex flex-wrap items-center gap-2">
          <strong class="font-mono text-sm">{selected.name}</strong>
          <span
            class="rounded-full border border-slate-200 bg-slate-100 px-2 py-0.5 text-xs text-slate-600 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300"
          >
            {selected.page_name}
          </span>
          <span class="text-xs text-slate-500 dark:text-slate-400">
            firmware {selected.version} · uptime {formatUptime(selected.uptime_s)}
          </span>
        </div>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 disabled:cursor-not-allowed disabled:opacity-45 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={() => stepSelection(-1)}
            disabled={selectedPos <= 0}
          >
            ← Prev
          </button>
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 disabled:cursor-not-allowed disabled:opacity-45 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={() => stepSelection(1)}
            disabled={selectedPos < 0 || selectedPos >= filtered.length - 1}
          >
            Next →
          </button>
          <button
            type="button"
            class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
            onclick={closeModal}
          >
            Close
          </button>
        </div>
      </header>

      {#if selected.warning}
        <div
          class="mx-4 mt-3 rounded-md border border-amber-300 bg-amber-50 px-3.5 py-2 text-xs text-amber-800 dark:border-amber-800/70 dark:bg-amber-950/50 dark:text-amber-300"
        >
          {selected.warning}
        </div>
      {/if}

      <div
        class="grid min-h-0 flex-1 grid-cols-1 overflow-y-auto md:grid-cols-[1.35fr_1fr] md:overflow-hidden"
      >
        <div
          class="flex min-h-0 flex-col gap-3 border-b border-slate-200 p-4 md:border-r md:border-b-0 dark:border-slate-800"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            {#if selected.has_full}
              <div
                class="inline-flex overflow-hidden rounded-md border border-slate-200 dark:border-slate-700"
              >
                <button
                  type="button"
                  class={[
                    'cursor-pointer px-2.5 py-1 text-xs font-medium transition',
                    !showFull
                      ? 'bg-blue-600 text-white dark:bg-blue-500'
                      : 'bg-slate-50 text-slate-600 hover:text-slate-900 dark:bg-slate-900 dark:text-slate-400 dark:hover:text-slate-100',
                  ]}
                  onclick={() => (showFull = false)}
                >
                  Screen (240×135)
                </button>
                <button
                  type="button"
                  class={[
                    'cursor-pointer px-2.5 py-1 text-xs font-medium transition',
                    showFull
                      ? 'bg-blue-600 text-white dark:bg-blue-500'
                      : 'bg-slate-50 text-slate-600 hover:text-slate-900 dark:bg-slate-900 dark:text-slate-400 dark:hover:text-slate-100',
                  ]}
                  onclick={() => (showFull = true)}
                >
                  Full list
                </button>
              </div>
            {/if}
            <div class="flex flex-wrap gap-1.5">
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
                onclick={() => downloadCurrentWebp(selected, showFull)}
              >
                Download WebP
              </button>
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
                onclick={() => void downloadCurrentPng(selected, showFull)}
              >
                Download PNG
              </button>
              <button
                type="button"
                class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
                onclick={() => downloadText(selected.text, `${selected.name}.txt`)}
              >
                Download .txt
              </button>
            </div>
          </div>

          <div
            class={[
              'flex max-h-[68vh] flex-1 justify-center overflow-auto rounded-md bg-black',
              showFull ? 'items-start' : 'items-center',
            ]}
          >
            <img
              class="block h-auto max-w-full image-pixelated"
              src={getObjectUrl(selected.index, showFull)}
              alt="{selected.name} preview"
            />
          </div>
        </div>

        <div class="flex min-h-0 flex-col gap-2 p-4">
          <div class="flex items-center justify-between">
            <span class="text-xs font-medium text-slate-500 dark:text-slate-400">
              Extracted text
            </span>
            <button
              type="button"
              class="cursor-pointer rounded border border-slate-200 bg-slate-50 px-2.5 py-1 text-xs font-medium transition hover:border-blue-500 dark:border-slate-700 dark:bg-slate-900 dark:hover:border-blue-400"
              onclick={() => void copyText(selected.text)}
            >
              {copied ? 'Copied' : 'Copy text'}
            </button>
          </div>
          <pre
            class="flex-1 overflow-auto rounded-md border border-slate-200 bg-slate-100 p-3 font-mono text-xs leading-relaxed whitespace-pre dark:border-slate-800 dark:bg-slate-900">{selected.text}</pre>
        </div>
      </div>
    </div>
  </div>
{/if}
