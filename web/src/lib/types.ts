export interface SectorInfo {
  index: number;
  kind: 'FREE' | 'SNAPSHT' | 'PD SEL2' | 'VI SEL2' | 'PD OLD' | 'UNKNOWN';
  first_session: number;
  slots: number;
  free: boolean;
}

export interface ViRow {
  elapsed_ms: number;
  avg_mv: number;
  avg_ma: number;
  min_mv: number;
  peak_ma: number;
}

export interface PdPacket {
  elapsed_ms: number;
  packet_id: number;
  sop: string;
  message: string;
  summary: string;
  words: number[];
}

export interface LogSessionSummary {
  session: number;
  stream: 'vi' | 'pd';
  filename: string;
  row_count: number;
  packet_count: number;
  duration_ms: number;
  csv_bytes: number;
}

export interface SnapshotSummary {
  index: number;
  name: string;
  status: 'ok' | 'damaged';
  page_name: string;
  version: string;
  commit: string | null;
  version_matches: boolean;
  warning: string | null;
  uptime_s: number;
  truncated: boolean;
  has_full: boolean;
  width: number;
  height: number;
  full_width: number | null;
  full_height: number | null;
  text: string;
}

export interface StorageSummary {
  firmware_version: string;
  tool_commit: string;
  bytes: number;
  sector_count: number;
  free_sectors: number;
  latest_session: number;
  max_sessions: number;
  status_txt: string;
  sectors: SectorInfo[];
  snapshots: SnapshotSummary[];
  sessions: LogSessionSummary[];
}
