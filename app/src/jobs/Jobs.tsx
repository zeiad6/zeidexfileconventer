/**
 * Progress window: one row per file of each job, newest first. Rows are keyed by job and file
 * index, so a progress event updates the row a start event created instead of appending one.
 */

import { useEffect, useReducer, useState } from 'react';
import { ErrorReportModal } from '../components/ErrorReportModal';
import {
  cancelAllJobs,
  cancelJob,
  diagnosticReport,
  localdropCancel,
  openOutputFolder,
  pauseJob,
  resumeJob,
  retryJob,
  reveal,
  safeListen,
} from '../lib/api';
import { formatBytes, formatElapsed } from '../lib/format';
import { useI18n } from '../lib/i18n';
import type { DiagnosticsReport, JobEvent } from '../lib/types';

interface Row {
  key: string;
  job: number;
  name: string;
  /** The operation as the backend titled it (`→ WEBM`, `OCR`, `LocalDrop`). */
  title: string;
  meta: string;
  /** Input bytes, from the start event. */
  bytes?: number;
  /** Output bytes, from the done event; a directory sums its files. */
  outputBytes?: number;
  startedAt?: number;
  elapsedMs?: number;
  fraction: number;
  state: 'run' | 'paused' | 'done' | 'failed';
  output?: string;
  error?: string;
  text?: string;
  /** LocalDrop pairing code (SVG markup) while it waits for the phone. */
  qr?: string;
  address?: string;
  pair?: boolean;
  sent?: { device: string; files: number; declined: boolean };
}

type Action =
  | { type: 'event'; event: JobEvent }
  | { type: 'dismiss'; key: string }
  | { type: 'clear' };

function upsert(rows: Row[], key: string, patch: (row: Row) => Row, seed: Row): Row[] {
  const at = rows.findIndex((r) => r.key === key);
  if (at < 0) return [...rows, patch(seed)];
  return rows.map((r, i) => (i === at ? patch(r) : r));
}

function reduce(rows: Row[], action: Action): Row[] {
  if (action.type === 'clear') return [];
  if (action.type === 'dismiss') return rows.filter((r) => r.key !== action.key);
  const e = action.event;
  const now = Date.now();
  if (e.type === 'paused') {
    return rows.map((r) => (r.job === e.job && r.state === 'run' ? { ...r, state: 'paused' } : r));
  }
  if (e.type === 'resumed') {
    return rows.map((r) => (r.job === e.job && r.state === 'paused' ? { ...r, state: 'run' } : r));
  }
  if (e.type === 'cancelled') {
    return rows.map((r) =>
      r.job === e.job && (r.state === 'run' || r.state === 'paused')
        ? { ...r, state: 'failed', fraction: 1, error: 'Cancelled' }
        : r,
    );
  }
  const base: Row = { key: '', job: e.job, name: '', title: '', meta: '', fraction: 0, state: 'run' };
  if (e.type === 'text') {
    const key = `${e.job}:${e.title}`;
    return upsert(rows, key, (r) => ({ ...r, state: 'done', text: e.text }), {
      ...base,
      key,
      name: e.title,
    });
  }
  if (e.type === 'pair') {
    const key = `${e.job}:0`;
    const seed: Row = { ...base, key, name: e.file, meta: e.title, pair: true, qr: e.svg, address: e.address };
    return upsert(rows, key, (r) => ({ ...r, ...seed }), seed);
  }
  if (e.type === 'sent') {
    const key = `${e.job}:0`;
    const done = (r: Row): Row => ({ ...r, state: e.declined ? 'failed' : 'done', fraction: 1, qr: undefined, sent: e });
    return upsert(rows, key, done, { ...base, key, pair: true });
  }
  const key = `${e.job}:${e.index ?? 0}`;
  if (e.type === 'start') {
    const started = { title: e.title, bytes: e.bytes, startedAt: now, elapsedMs: undefined, outputBytes: undefined };
    return upsert(
      rows,
      key,
      (r) => ({ ...r, ...started, name: e.file, meta: `${e.title} · ${e.index + 1}/${e.total}` }),
      { ...base, ...started, key, name: e.file, meta: `${e.title} · ${e.index + 1}/${e.total}` },
    );
  }
  if (e.type === 'progress') {
    // Once the phone connects, the code has done its job.
    return upsert(rows, key, (r) => ({ ...r, fraction: e.fraction, qr: undefined }), { ...base, key, fraction: e.fraction });
  }
  if (e.type === 'done') {
    const outName = `→ ${e.output.split(/[\\/]/).pop()}`;
    const finish = (r: Row): Row => ({
      ...r,
      state: 'done',
      fraction: 1,
      output: e.output,
      outputBytes: e.bytes,
      elapsedMs: r.startedAt ? now - r.startedAt : r.elapsedMs,
      meta: outName,
    });
    return upsert(rows, key, finish, {
      ...base,
      key,
      state: 'done',
      fraction: 1,
      output: e.output,
      outputBytes: e.bytes,
      meta: outName,
    });
  }
  const failed = (r: Row): Row => ({
    ...r,
    state: 'failed',
    fraction: 1,
    error: e.error,
    qr: undefined,
    elapsedMs: r.startedAt ? now - r.startedAt : r.elapsedMs,
  });
  return upsert(rows, key, failed, { ...base, key, state: 'failed', fraction: 1, error: e.error });
}

export function Jobs() {
  const { t } = useI18n();
  const [rows, dispatch] = useReducer(reduce, []);
  const [reportOpen, setReportOpen] = useState(false);
  const [reportLoading, setReportLoading] = useState(false);
  const [report, setReport] = useState<DiagnosticsReport | null>(null);
  /** A command that failed on its own (retry refused), kept apart from job rows. */
  const [actionError, setActionError] = useState<string | null>(null);
  const failAction = (e: unknown) => setActionError(e instanceof Error ? e.message : String(e));

  useEffect(() => safeListen<JobEvent>('job', (event) => dispatch({ type: 'event', event })), []);

  const failedJobs = rows
    .filter((r) => r.state === 'failed' && r.error)
    .map((r) => ({ name: r.name || `#${r.job}`, error: r.error! }));

  return (
    <main className="p-4">
      <h1 className="m-0 mb-2 flex flex-wrap items-center justify-between gap-2 text-[15px] font-semibold">
        <span>{t('jobs')}</span>
        <div className="flex flex-wrap gap-1.5">
          <button
            type="button"
            onClick={() => {
              void cancelAllJobs().catch(failAction);
              dispatch({ type: 'clear' });
            }}
          >
            {t('clear')}
          </button>
          <button
            type="button"
            id="viewJobsReportBtn"
            className={failedJobs.length ? 'border-destructive/60 bad' : undefined}
            onClick={async () => {
              setReportOpen(true);
              try {
                setReportLoading(true);
                const rep = await diagnosticReport(failedJobs);
                setReport(rep);
              } catch {
                /* fallback handled inside modal */
              } finally {
                setReportLoading(false);
              }
            }}
          >
            {t('viewErrorReport')}
          </button>
        </div>
      </h1>
      {actionError && (
        <div className="mb-2 rounded-md border border-destructive/40 bg-destructive/10 px-2 py-1.5 text-xs text-destructive" role="alert">
          {actionError}
        </div>
      )}
      {rows.length === 0 && <p className="m-0 py-6 text-center text-xs text-muted-foreground">{t('noJobs')}</p>}
      <div id="list" aria-live="polite">
        {[...rows].reverse().map((row) => (
          <div
            key={row.key}
            className={`job border-t border-border py-2 ${row.state === 'done' ? 'done' : ''}${row.state === 'failed' ? 'failed' : ''}`}
          >
            {/* File names are mostly Latin: dir="auto" keeps "3 · 48.2 MB" from reversing under RTL. */}
            {row.name && (
              <div className="name font-semibold break-words" dir="auto">
                {row.name}
              </div>
            )}
            {row.meta && (
              <div className="meta text-xs text-muted-foreground" dir="auto">
                {row.meta}
              </div>
            )}
            {(row.bytes || row.outputBytes || row.elapsedMs) && (
              <div className="mt-0.5 flex flex-wrap gap-x-2 gap-y-0.5 text-xs text-muted-foreground" dir="ltr">
                {row.bytes ? <span>{formatBytes(row.bytes)}</span> : null}
                {row.outputBytes ? (
                  <span>
                    → {formatBytes(row.outputBytes)}
                    {row.bytes && row.outputBytes ? ` (${Math.round((row.outputBytes / row.bytes) * 100)}%)` : ''}
                  </span>
                ) : null}
                {row.elapsedMs !== undefined ? <span>{formatElapsed(row.elapsedMs)}</span> : null}
              </div>
            )}
            <div className="bar my-1.5 h-1.5 overflow-hidden rounded-sm bg-border">
              <i
                className="block h-full transition-[width] duration-200"
                style={{
                  width: `${Math.round(row.fraction * 100)}%`,
                  background:
                    row.state === 'failed' ? 'var(--destructive)' : row.state === 'done' ? 'var(--ok)' : 'var(--primary)',
                }}
              />
            </div>
            {!row.pair && (row.state === 'run' || row.state === 'paused') && (
              <div className="mt-1 flex flex-wrap gap-1.5">
                {row.state === 'run' ? (
                  <button type="button" onClick={() => void pauseJob(row.job).catch(failAction)}>
                    {t('pause')}
                  </button>
                ) : (
                  <button type="button" onClick={() => void resumeJob(row.job).catch(failAction)}>
                    {t('resume')}
                  </button>
                )}
                <button type="button" onClick={() => void cancelJob(row.job).catch(failAction)}>
                  {t('cancel')}
                </button>
                {row.state === 'paused' && <span className="self-center text-xs text-muted-foreground">{t('paused')}</span>}
              </div>
            )}
            {row.state === 'done' && row.output && (
              <div className="mt-1 flex flex-wrap gap-1.5">
                <button type="button" onClick={() => void reveal(row.output!).catch(failAction)}>
                  {t('show')}
                </button>
                <button type="button" onClick={() => void openOutputFolder(row.output!).catch(failAction)}>
                  {t('openOutputFolder')}
                </button>
                <button type="button" onClick={() => dispatch({ type: 'dismiss', key: row.key })}>
                  {t('dismissJob')}
                </button>
              </div>
            )}
            {row.state === 'failed' && !row.pair && (
              <div className="mt-1 flex flex-wrap gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    // The retry is a new job with new events; drop the failed row once it starts.
                    void retryJob(row.job)
                      .then(() => dispatch({ type: 'dismiss', key: row.key }))
                      .catch(failAction);
                  }}
                >
                  {t('retryJob')}
                </button>
                <button type="button" onClick={() => dispatch({ type: 'dismiss', key: row.key })}>
                  {t('dismissJob')}
                </button>
              </div>
            )}
            {row.qr && (
              <figure className="pair m-0 my-2 flex flex-col items-center gap-1.5">
                {/* As an <img>, the SVG cannot run script even if its markup were hostile. */}
                <img
                  src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(row.qr)}`}
                  alt={t('pairCode')}
                  width={200}
                  height={200}
                  className="rounded-md bg-white p-1"
                />
                <figcaption className="text-center text-xs text-muted-foreground">
                  {t('scanToReceive')} <bdi dir="ltr">{row.address}</bdi>
                </figcaption>
              </figure>
            )}
            {row.pair && row.state === 'run' && (
              <button type="button" onClick={() => void localdropCancel().catch(failAction)}>
                {t('cancel')}
              </button>
            )}
            {row.sent && (
              <div className="text-xs">
                {t(row.sent.declined ? 'declinedBy' : 'sentTo')
                  .replace('{n}', String(row.sent.files))
                  .replace('{device}', row.sent.device)}
              </div>
            )}
            {row.error && (
              <>
                <div className="text-xs break-words text-destructive" dir="auto">
                  {row.error}
                </div>
                <details className="mt-0.5 text-xs text-muted-foreground">
                  <summary className="cursor-pointer select-none">{t('technicalDetails')}</summary>
                  <pre className="m-0 mt-1 overflow-auto rounded-sm bg-background p-1.5 text-[11px]" dir="ltr">
                    {`job #${row.job}${row.title ? ` · ${row.title}` : ''}${
                      row.bytes ? ` · in ${formatBytes(row.bytes)}` : ''
                    }${row.elapsedMs !== undefined ? ` · ${formatElapsed(row.elapsedMs)}` : ''}`}
                  </pre>
                </details>
              </>
            )}
            {row.text && (
              <pre className="max-h-[220px] overflow-auto rounded-md bg-background p-2 text-xs whitespace-pre-wrap">
                {row.text}
              </pre>
            )}
          </div>
        ))}
      </div>
      <ErrorReportModal
        open={reportOpen}
        onClose={() => setReportOpen(false)}
        report={report}
        loading={reportLoading}
        failedJobs={failedJobs}
      />
    </main>
  );
}
