import type { LogSessionSummary, PdPacket, StorageSummary, ViRow } from '$lib/types';
import { buildZip, bytesToBlob, type ZipEntry } from '$lib/utils/export';
import { StorageViewer, parse_pd_csv_file, parse_vi_csv_file } from '$lib/wasm/web_wasm.js';

export interface StandaloneCsv {
  filename: string;
  stream: 'vi' | 'pd';
  csv: string;
  viRows: ViRow[];
  pdPackets: PdPacket[];
  session: LogSessionSummary;
}

export class LoadedArchive {
  readonly filename: string;
  readonly summary: StorageSummary | null;
  readonly standalone: StandaloneCsv | null;

  private viewer: StorageViewer | null;
  private readonly webpCache = new Map<string, Uint8Array>();
  private readonly urlCache = new Map<string, string>();

  private constructor(
    filename: string,
    viewer: StorageViewer | null,
    summary: StorageSummary | null,
    standalone: StandaloneCsv | null,
  ) {
    this.filename = filename;
    this.viewer = viewer;
    this.summary = summary;
    this.standalone = standalone;
  }

  static async fromFile(file: File): Promise<LoadedArchive> {
    const lower = file.name.toLowerCase();
    if (lower.endsWith('.csv')) {
      const text = await file.text();
      const isPd = text.startsWith('session,elapsed_ms,event_tag') || lower.startsWith('pd');
      const viRows: ViRow[] = isPd ? [] : (parse_vi_csv_file(text) as ViRow[]);
      const pdPackets: PdPacket[] = isPd ? (parse_pd_csv_file(text) as PdPacket[]) : [];
      const durationMs = isPd
        ? (pdPackets.at(-1)?.elapsed_ms ?? 0)
        : (viRows.at(-1)?.elapsed_ms ?? 0);
      const match = file.name.match(/\d{4}/);
      const sessionId = match ? Number.parseInt(match[0], 10) : 1;

      const standalone: StandaloneCsv = {
        filename: file.name,
        stream: isPd ? 'pd' : 'vi',
        csv: text,
        viRows,
        pdPackets,
        session: {
          session: sessionId,
          stream: isPd ? 'pd' : 'vi',
          filename: file.name,
          row_count: isPd ? pdPackets.reduce((n, p) => n + p.words.length, 0) : viRows.length,
          packet_count: pdPackets.length,
          duration_ms: durationMs,
          csv_bytes: text.length,
        },
      };

      return new LoadedArchive(file.name, null, null, standalone);
    }

    const bytes = new Uint8Array(await file.arrayBuffer());
    const viewer = new StorageViewer(bytes);
    try {
      const summary = viewer.summary() as StorageSummary;
      return new LoadedArchive(file.name, viewer, summary, null);
    } catch (err) {
      viewer.free();
      throw err;
    }
  }

  getWebp(index: number, full: boolean): Uint8Array {
    const key = `${index}:${full ? 'f' : 's'}`;
    let bytes = this.webpCache.get(key);
    if (!bytes) {
      if (!this.viewer) throw new Error('No storage archive loaded');
      bytes = this.viewer.snapshot_webp(index, full);
      this.webpCache.set(key, bytes);
    }
    return bytes;
  }

  getObjectUrl(index: number, full: boolean): string {
    const key = `${index}:${full ? 'f' : 's'}`;
    let url = this.urlCache.get(key);
    if (!url) {
      url = URL.createObjectURL(bytesToBlob(this.getWebp(index, full), 'image/webp'));
      this.urlCache.set(key, url);
    }
    return url;
  }

  getViRows(session: number): ViRow[] {
    if (this.standalone) return this.standalone.viRows;
    return this.viewer ? (this.viewer.vi_rows(session) as ViRow[]) : [];
  }

  getPdPackets(session: number): PdPacket[] {
    if (this.standalone) return this.standalone.pdPackets;
    return this.viewer ? (this.viewer.pd_packets(session) as PdPacket[]) : [];
  }

  getCsvText(filename: string): string {
    if (this.standalone) return this.standalone.csv;
    return this.viewer ? this.viewer.csv_text(filename) : '';
  }

  exportBundleZip(): Blob {
    const encoder = new TextEncoder();
    const entries: ZipEntry[] = [];

    if (this.summary) {
      if (this.summary.status_txt) {
        entries.push({
          name: 'STATUS.TXT',
          data: encoder.encode(`${this.summary.status_txt}\r\n`),
        });
      }
      for (const session of this.summary.sessions) {
        entries.push({
          name: session.filename,
          data: encoder.encode(this.getCsvText(session.filename)),
        });
      }
      for (const snap of this.summary.snapshots) {
        if (snap.status !== 'ok') continue;
        entries.push({
          name: `snapshots/${snap.name}.webp`,
          data: this.getWebp(snap.index, false),
        });
        if (snap.has_full) {
          entries.push({
            name: `snapshots/${snap.name}_full.webp`,
            data: this.getWebp(snap.index, true),
          });
        }
        entries.push({
          name: `snapshots/${snap.name}.txt`,
          data: encoder.encode(snap.text),
        });
      }
    } else if (this.standalone) {
      entries.push({
        name: this.standalone.filename,
        data: encoder.encode(this.standalone.csv),
      });
    }

    return buildZip(entries);
  }

  dispose(): void {
    for (const url of this.urlCache.values()) {
      URL.revokeObjectURL(url);
    }
    this.urlCache.clear();
    this.webpCache.clear();
    if (this.viewer) {
      this.viewer.free();
      this.viewer = null;
    }
  }
}
