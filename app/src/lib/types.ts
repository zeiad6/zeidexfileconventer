/** Shapes the Rust side sends to the UI. Keep in sync with `app/src-tauri/src/lib.rs`. */

export type Mode = 'convert' | 'tools' | 'actions';

export interface Sub {
  key: string;
  value: string;
  label: string;
  label_ar: string;
  custom: boolean;
}

export interface Param {
  key: string;
  label: string;
  label_ar: string;
  default: string;
}

export interface Choice {
  kind: string;
  id: string;
  label: string;
  label_ar: string;
  params: Param[];
  editor: boolean;
  children: Sub[];
  preset?: Record<string, string>;
  compatible?: boolean;
  pinned?: boolean;
}

export interface Desc {
  category: string;
  mixed: boolean;
  convert: Choice[];
  tools: Choice[];
  actions: Choice[];
}

export interface Engine {
  id: string;
  name: string;
  path: string | null;
  hint: string;
  tier?: 'core' | 'optional';
  downloadable?: boolean;
  size_bytes?: number | null;
  source?: 'bundled' | 'local' | 'system' | 'missing';
  version?: string | null;
  disk_bytes?: number | null;
  health?: 'healthy' | 'installed' | 'missing' | 'broken';
  health_detail?: string | null;
  exit_code?: number | null;
  stderr?: string | null;
}

export interface ModelStatus {
  id: string;
  label: string;
  label_ar: string;
  present: boolean;
  path: string | null;
  disk_bytes?: number | null;
}

export interface DiagnosticsReport {
  os: string;
  arch: string;
  app_version: string;
  profile: 'lite' | 'full';
  engines: Engine[];
  models: ModelStatus[];
  report_text: string;
}

export interface EngineDownloadProgress {
  id: string;
  stage: 'downloading' | 'extracting' | 'done' | 'failed';
  percent?: number | null;
  downloaded_bytes?: number | null;
  total_bytes?: number | null;
  speed_bps?: number | null;
  detail?: string | null;
}

export interface Recipe {
  name: string;
  steps: string;
}

export interface WatchRule {
  dir: string;
  exts: string;
  steps: string;
  enabled: boolean;
}

export interface Settings {
  convert: string;
  tools: string;
  actions: string;
  reveal: boolean;
  hotkey: boolean;
  tray: boolean;
  orb: boolean;
  background?: boolean;
  hwaccel?: 'auto' | 'on' | 'off';
  favorites?: string[];
  category_favorites?: Record<string, string[]>;
  max_parallel?: number | null;
  recipes: Recipe[];
  watch: WatchRule[];
}

/** One file of one job, as emitted by the runner. */
export type JobEvent =
  | { type: 'start'; job: number; index: number; total: number; file: string; title: string; bytes?: number }
  | { type: 'progress'; job: number; index: number; fraction: number }
  | { type: 'done'; job: number; index: number; output: string; bytes?: number }
  | { type: 'failed'; job: number; index: number; error: string }
  | { type: 'paused'; job: number }
  | { type: 'resumed'; job: number }
  | { type: 'cancelled'; job: number }
  | { type: 'text'; job: number; title: string; text: string }
  | { type: 'pair'; job: number; title: string; file: string; svg: string; address: string }
  | { type: 'sent'; job: number; device: string; files: number; declined: boolean };

/** One page of a PDF, or one clip of a join, as the editor needs it. */
export interface PageRef {
  t: number;
  f: number;
  n: number;
  rot: number;
}

export interface Clip {
  path: string;
  name: string;
  duration: number;
  thumb: string;
}

export interface EditorState {
  paths: string[];
  tool: string;
  video: boolean;
  width: number;
  height: number;
  duration: number;
  preview?: string;
  pages: string[];
  page_refs: [number, number][];
  fps?: number;
  waveform?: string;
  clips?: Clip[];
}

export interface Point {
  x: number;
  y: number;
}

export type DragPayload =
  | { type: 'enter'; paths: string[]; position: Point }
  | { type: 'over'; position: Point }
  | { type: 'drop'; paths: string[]; position: Point }
  | { type: 'leave' };
