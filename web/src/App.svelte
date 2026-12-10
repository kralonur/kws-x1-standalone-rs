<script lang="ts">
  import { onMount } from 'svelte';
  import LogsView from '$lib/components/LogsView.svelte';
  import SnapshotsView from '$lib/components/SnapshotsView.svelte';
  import StorageView from '$lib/components/StorageView.svelte';
  import { LoadedArchive } from '$lib/utils/archive';
  import { downloadBlob } from '$lib/utils/export';
  import { formatBytes } from '$lib/utils/format';
  import exampleUrl from '$lib/wasm/example-storage.bin?url&no-inline';
  import init from '$lib/wasm/web_wasm.js';

  type Tab = 'snapshots' | 'logs' | 'storage';

  let wasmReady = $state(false);
  let wasmError = $state<string | null>(null);
  let loadError = $state<string | null>(null);
  let dragging = $state(false);
  let activeTab = $state<Tab>('snapshots');
  let archive = $state.raw<LoadedArchive | null>(null);
  let loadingExample = $state(false);
  let busyExport = $state(false);
  let fileInput = $state<HTMLInputElement | undefined>(undefined);

  const summary = $derived(archive?.summary ?? null);
  const standalone = $derived(archive?.standalone ?? null);

  onMount(() => {
    void init()
      .then(() => {
        wasmReady = true;
      })
      .catch((err: unknown) => {
        wasmError = err instanceof Error ? err.message : String(err);
      });

    return () => {
      archive?.dispose();
    };
  });

  async function loadFile(file: File, initialTab?: Tab) {
    if (!wasmReady) return;
    loadError = null;
    try {
      const next = await LoadedArchive.fromFile(file);
      archive?.dispose();
      archive = next;

      if (initialTab) {
        activeTab = initialTab;
      } else if (next.summary) {
        if (next.summary.snapshots.length > 0) {
          activeTab = 'snapshots';
        } else if (next.summary.sessions.length > 0) {
          activeTab = 'logs';
        } else {
          activeTab = 'storage';
        }
      } else {
        activeTab = 'logs';
      }
    } catch (err) {
      loadError = err instanceof Error ? err.message : String(err);
    }
  }

  async function loadExample() {
    loadingExample = true;
    loadError = null;
    try {
      const response = await fetch(exampleUrl);
      if (!response.ok) throw new Error(`Could not load the example (HTTP ${response.status}).`);
      const blob = await response.blob();
      if (!archive) await loadFile(new File([blob], 'example-storage.bin'), 'logs');
    } catch (err) {
      if (!archive) loadError = err instanceof Error ? err.message : String(err);
    } finally {
      loadingExample = false;
    }
  }

  function exportAll() {
    if (!archive) return;
    busyExport = true;
    try {
      const stem = archive.filename.replace(/\.[^.]+$/, '') || 'storage';
      downloadBlob(archive.exportBundleZip(), `${stem}-export.zip`);
    } finally {
      busyExport = false;
    }
  }

  function onFileInput(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (file) void loadFile(file);
    input.value = '';
  }

  function onDrop(event: DragEvent) {
    event.preventDefault();
    dragging = false;
    const file = event.dataTransfer?.files?.[0];
    if (file) void loadFile(file);
  }
</script>

<svelte:window
  ondragover={(e) => {
    e.preventDefault();
    dragging = true;
  }}
  ondragleave={(e) => {
    if (e.relatedTarget === null) dragging = false;
  }}
  ondrop={onDrop}
/>

<input
  bind:this={fileInput}
  type="file"
  accept=".bin,.BIN,.csv,.CSV"
  hidden
  onchange={onFileInput}
/>

<div class="mx-auto flex min-h-screen max-w-6xl flex-col px-5 pt-5 pb-12">
  <header
    class="flex flex-wrap items-center justify-between gap-3 border-b border-slate-200 pb-3.5 dark:border-slate-800"
  >
    <div class="flex flex-wrap items-center gap-2.5">
      <h1 class="text-lg font-semibold tracking-tight">Charging Log &amp; Snapshot Viewer</h1>
      <span
        class="rounded-full border border-slate-200 bg-slate-100 px-2.5 py-0.5 text-xs text-slate-600 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-400"
      >
        100% local · WebAssembly
      </span>
    </div>

    <div class="flex items-center gap-3">
      {#if archive}
        <span class="font-mono text-xs text-slate-500 dark:text-slate-400">
          {archive.filename}
          {#if summary}· {formatBytes(summary.bytes)}{/if}
        </span>
        <button
          type="button"
          class="cursor-pointer rounded-md border border-blue-600 bg-blue-600 px-3.5 py-1.5 text-sm font-medium text-white transition hover:bg-blue-700 disabled:cursor-not-allowed disabled:opacity-45 dark:border-blue-500 dark:bg-blue-500 dark:hover:bg-blue-400"
          onclick={exportAll}
          disabled={busyExport}
        >
          {busyExport ? 'Packing…' : 'Export all (.zip)'}
        </button>
      {/if}
      <button
        type="button"
        class="cursor-pointer rounded-md border border-slate-200 bg-slate-50 px-3.5 py-1.5 text-sm font-medium text-slate-900 transition hover:border-blue-500 disabled:cursor-not-allowed disabled:opacity-45 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-100 dark:hover:border-blue-400"
        onclick={() => fileInput?.click()}
        disabled={!wasmReady}
      >
        {archive ? 'Open another file' : 'Open STORAGE.BIN'}
      </button>
    </div>
  </header>

  {#if wasmError}
    <div
      class="mt-3 rounded-md border border-red-300 bg-red-50 px-3.5 py-2.5 text-sm text-red-700 dark:border-red-900/70 dark:bg-red-950/50 dark:text-red-300"
    >
      Failed to load WebAssembly module: {wasmError}
    </div>
  {:else if loadError}
    <div
      class="mt-3 rounded-md border border-red-300 bg-red-50 px-3.5 py-2.5 text-sm text-red-700 dark:border-red-900/70 dark:bg-red-950/50 dark:text-red-300"
    >
      {loadError}
    </div>
  {/if}

  {#if !archive}
    <main class="grid flex-1 content-center justify-items-center gap-4 py-8">
      <button
        type="button"
        class={[
          'w-full max-w-xl cursor-pointer rounded-xl border-2 border-dashed bg-slate-50 px-8 py-12 text-center transition disabled:cursor-not-allowed disabled:opacity-50 dark:bg-slate-900/70',
          dragging
            ? 'border-blue-500 bg-blue-50/50 dark:border-blue-400 dark:bg-blue-950/20'
            : 'border-slate-300 hover:border-blue-500 dark:border-slate-700 dark:hover:border-blue-400',
        ]}
        onclick={() => fileInput?.click()}
        disabled={!wasmReady}
      >
        <div class="mb-2 text-lg font-semibold">
          {wasmReady ? 'Drop STORAGE.BIN or a log CSV here' : 'Loading WebAssembly engine…'}
        </div>
        <p class="text-sm text-slate-600 dark:text-slate-400">
          Or click to browse from your meter’s read-only
          <code class="rounded bg-slate-200/80 px-1.5 py-0.5 font-mono text-xs dark:bg-slate-800">
            CHARGE LOG
          </code>
          USB drive.
        </p>
        <div class="mt-6 flex flex-col gap-1 text-xs text-slate-500 dark:text-slate-400">
          <span>Redraws page snapshots to WebP / PNG / text</span>
          <span>Charts VI extrema &amp; decodes compressed PD logs</span>
          <span>Everything stays on your device</span>
        </div>
      </button>
      <div class="flex flex-wrap items-center justify-center gap-4">
        <button
          type="button"
          class="cursor-pointer rounded-md border border-slate-200 bg-slate-50 px-3.5 py-1.5 text-sm font-medium text-slate-900 transition hover:border-blue-500 disabled:cursor-not-allowed disabled:opacity-45 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-100 dark:hover:border-blue-400"
          onclick={loadExample}
          disabled={!wasmReady || loadingExample}
        >
          {loadingExample ? 'Loading example…' : 'Try example'}
        </button>
        <a
          href="https://github.com/kralonur/kws-x1-standalone-rs/blob/main/docs/web-viewer.md"
          class="text-sm text-blue-700 underline dark:text-blue-400"
        >
          How to export files from the meter
        </a>
      </div>
    </main>
  {:else}
    {@const current = archive}
    <nav
      class="mt-3.5 mb-4.5 flex flex-wrap items-center gap-1 border-b border-slate-200 dark:border-slate-800"
      aria-label="Views"
    >
      {#if summary}
        <button
          type="button"
          class={[
            'inline-flex cursor-pointer items-center gap-2 border-b-2 px-3 py-2 text-sm font-medium transition',
            activeTab === 'snapshots'
              ? 'border-blue-600 text-slate-950 dark:border-blue-400 dark:text-white'
              : 'border-transparent text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-100',
          ]}
          onclick={() => (activeTab = 'snapshots')}
        >
          Snapshots
          <span
            class="rounded-full bg-slate-100 px-2 py-0.5 text-xs text-slate-600 dark:bg-slate-800 dark:text-slate-300"
          >
            {summary.snapshots.length}
          </span>
        </button>
      {/if}
      <button
        type="button"
        class={[
          'inline-flex cursor-pointer items-center gap-2 border-b-2 px-3 py-2 text-sm font-medium transition',
          activeTab === 'logs'
            ? 'border-blue-600 text-slate-950 dark:border-blue-400 dark:text-white'
            : 'border-transparent text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-100',
        ]}
        onclick={() => (activeTab = 'logs')}
      >
        Charging Logs
        <span
          class="rounded-full bg-slate-100 px-2 py-0.5 text-xs text-slate-600 dark:bg-slate-800 dark:text-slate-300"
        >
          {summary ? summary.sessions.length : standalone ? 1 : 0}
        </span>
      </button>
      {#if summary}
        <button
          type="button"
          class={[
            'inline-flex cursor-pointer items-center gap-2 border-b-2 px-3 py-2 text-sm font-medium transition',
            activeTab === 'storage'
              ? 'border-blue-600 text-slate-950 dark:border-blue-400 dark:text-white'
              : 'border-transparent text-slate-500 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-100',
          ]}
          onclick={() => (activeTab = 'storage')}
        >
          Storage
          <span
            class="rounded-full bg-slate-100 px-2 py-0.5 text-xs text-slate-600 dark:bg-slate-800 dark:text-slate-300"
          >
            {summary.free_sectors}/{summary.sector_count} free
          </span>
        </button>
      {/if}
      {#if summary?.tool_commit}
        <span class="ml-auto py-1 font-mono text-xs text-slate-500 dark:text-slate-400">
          renderer {summary.tool_commit}
        </span>
      {/if}
    </nav>

    <main class="flex-1">
      {#if activeTab === 'snapshots' && summary}
        <SnapshotsView
          snapshots={summary.snapshots}
          getWebp={(index, full) => current.getWebp(index, full)}
          getObjectUrl={(index, full) => current.getObjectUrl(index, full)}
        />
      {:else if activeTab === 'logs'}
        <LogsView
          sessions={summary ? summary.sessions : standalone ? [standalone.session] : []}
          getViRows={(session) => current.getViRows(session)}
          getPdPackets={(session) => current.getPdPackets(session)}
          getCsvText={(filename) => current.getCsvText(filename)}
        />
      {:else if activeTab === 'storage' && summary}
        <StorageView {summary} />
      {/if}
    </main>
  {/if}

  {#if dragging}
    <div
      class="pointer-events-none fixed inset-0 z-50 grid place-items-center bg-slate-950/70 text-xl font-semibold text-white backdrop-blur-xs"
    >
      Drop STORAGE.BIN or CSV to open
    </div>
  {/if}
</div>
