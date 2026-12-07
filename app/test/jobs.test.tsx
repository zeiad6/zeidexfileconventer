/**
 * The progress window contract: one row per file, progress fills the bar, completion and failure
 * are marked on the row they belong to, and the newest job stays on top.
 */

import { afterEach, describe, expect, it } from 'vitest';
import { cleanup } from '@testing-library/react';
import { Jobs } from '../src/jobs/Jobs';
import { installTauri, mount } from './harness';

const rows = () => [...document.getElementById('list')!.children] as HTMLElement[];

describe('jobs', () => {
  afterEach(() => {
    cleanup();
    delete (window as unknown as { __TAURI__?: unknown }).__TAURI__;
  });

  it('tracks each file of a job, newest first', async () => {
    const h = installTauri();
    mount(<Jobs />);

    await h.emit('job', { type: 'start', job: 1, index: 0, total: 2, file: 'clip.mp4', title: '→ WEBM' });
    await h.emit('job', { type: 'progress', job: 1, index: 0, fraction: 0.6 });
    await h.emit('job', { type: 'start', job: 1, index: 1, total: 2, file: 'b.mov', title: '→ WEBM' });
    await h.emit('job', { type: 'failed', job: 1, index: 1, error: 'FFmpeg failed' });
    await h.emit('job', { type: 'done', job: 1, index: 0, output: '/x/clip.webm' });

    const list = rows();
    expect(list).toHaveLength(2);
    expect(list[1].className).toContain('done');
    // A finished row reads 100% (the previous build froze the bar at the last progress event).
    expect((list[1].querySelector('.bar')!.children[0] as HTMLElement).style.width).toBe('100%');
    expect(list[0].className).toContain('failed');
    expect(list[0].textContent).toContain('FFmpeg failed');
  });

  it('appends log text to the row it belongs to', async () => {
    const h = installTauri();
    mount(<Jobs />);

    await h.emit('job', { type: 'start', job: 2, index: 0, total: 1, file: 'a.png', title: '→ WEBP' });
    await h.emit('job', { type: 'text', job: 2, title: '→ WEBP', text: 'line one\nline two' });

    const row = rows()[0];
    expect(row.querySelector('pre')!.textContent).toContain('line one');
  });

  it('shows the LocalDrop code until the phone connects, then the result', async () => {
    const h = installTauri();
    mount(<Jobs />);
    const svg = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>';
    await h.emit('job', { type: 'pair', job: 7, title: 'LocalDrop', file: '2 · 3.1 MB', svg, address: '192.168.1.5:50000' });

    let row = rows()[0];
    const img = row.querySelector('img')!;
    expect(img.getAttribute('src')).toMatch(/^data:image\/svg\+xml/);
    expect(row.querySelector('script')).toBeNull();
    expect(row.textContent).toContain('192.168.1.5:50000');
    await h.click(row.querySelector('button'));
    expect(h.calls.some((c) => c.cmd === 'localdrop_cancel')).toBe(true);

    await h.emit('job', { type: 'progress', job: 7, index: 0, fraction: 0.5 });
    row = rows()[0];
    expect(row.querySelector('img')).toBeNull();

    await h.emit('job', { type: 'sent', job: 7, device: 'Pixel-8', files: 2, declined: false });
    row = rows()[0];
    expect(row.className).toContain('done');
    expect(row.textContent).toContain('Sent 2 file(s) to Pixel-8');
    expect(row.querySelector('button')).toBeNull();
  });

  it('can be cleared and cancels active background jobs', async () => {
    const h = installTauri();
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 3, index: 0, total: 1, file: 'c.mov', title: '→ MP4' });
    expect(rows()).toHaveLength(1);

    await h.click(document.querySelector('button'));
    expect(rows()).toHaveLength(0);
    expect(h.calls.some((c) => c.cmd === 'cancel_all_jobs')).toBe(true);
  });

  it('supports pause, resume, cancel and open output folder quick actions', async () => {
    const h = installTauri();
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 9, index: 0, total: 1, file: 'v.mp4', title: '→ MKV' });

    let row = rows()[0];
    const pauseBtn = [...row.querySelectorAll('button')].find((b) => b.textContent === 'Pause')!;
    await h.click(pauseBtn);
    expect(h.calls.some((c) => c.cmd === 'pause_job' && c.args.job === 9)).toBe(true);

    await h.emit('job', { type: 'paused', job: 9 });
    row = rows()[0];
    const resumeBtn = [...row.querySelectorAll('button')].find((b) => b.textContent === 'Resume')!;
    await h.click(resumeBtn);
    expect(h.calls.some((c) => c.cmd === 'resume_job' && c.args.job === 9)).toBe(true);

    await h.emit('job', { type: 'done', job: 9, index: 0, output: '/out/v.mkv' });
    row = rows()[0];
    const folderBtn = [...row.querySelectorAll('button')].find((b) => b.textContent === 'Open Folder')!;
    await h.click(folderBtn);
    expect(h.calls.some((c) => c.cmd === 'open_output_folder' && c.args.path === '/out/v.mkv')).toBe(true);
  });

  it('shows the input and output size and the elapsed time of a finished job', async () => {
    const h = installTauri();
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 4, index: 0, total: 1, file: 'photo.png', title: '→ JPG', bytes: 48200000 });
    await h.emit('job', { type: 'done', job: 4, index: 0, output: '/out/photo.jpg', bytes: 12000000 });

    const row = rows()[0];
    expect(row.textContent).toContain('48.2 MB');
    expect(row.textContent).toContain('→ 12.0 MB (25%)');
    // Elapsed is formatted, never left as a raw millisecond count.
    expect(row.textContent).toMatch(/\d+s/);
  });

  it('retries a failed job through the backend and drops the stale row', async () => {
    const h = installTauri({ retry_job: 21 });
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 5, index: 0, total: 1, file: 'a.pdf', title: '→ DOCX' });
    await h.emit('job', { type: 'failed', job: 5, index: 0, error: 'LibreOffice is missing' });

    const retry = [...rows()[0].querySelectorAll('button')].find((b) => b.textContent === 'Retry')!;
    await h.click(retry);

    expect(h.calls.some((c) => c.cmd === 'retry_job' && c.args.job === 5)).toBe(true);
    expect(rows()).toHaveLength(0);
  });

  it('removes one row without touching the others or the output file', async () => {
    const h = installTauri();
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 6, index: 0, total: 2, file: 'a.png', title: '→ JPG' });
    await h.emit('job', { type: 'done', job: 6, index: 0, output: '/out/a.jpg', bytes: 900 });
    await h.emit('job', { type: 'start', job: 6, index: 1, total: 2, file: 'b.png', title: '→ JPG' });
    await h.emit('job', { type: 'done', job: 6, index: 1, output: '/out/b.jpg', bytes: 800 });
    expect(rows()).toHaveLength(2);

    const dismiss = [...rows()[0].querySelectorAll('button')].find((b) => b.textContent === 'Remove from list')!;
    await h.click(dismiss);

    expect(rows()).toHaveLength(1);
    // Dismissing is a UI action only: nothing on disk is deleted and no command is sent.
    expect(h.calls.some((c) => c.cmd === 'delete' || c.cmd === 'remove_file')).toBe(false);
  });

  it('explains the empty list instead of showing a blank window', () => {
    installTauri();
    mount(<Jobs />);
    expect(document.querySelector('main')!.textContent).toContain('No jobs yet');
  });

  it('opens the Error Report modal with failed job details from Jobs window', async () => {
    const h = installTauri();
    mount(<Jobs />);
    await h.emit('job', { type: 'start', job: 12, index: 0, total: 1, file: 'scan.pdf', title: '→ OCR' });
    await h.emit('job', { type: 'failed', job: 12, index: 0, error: "Failed loading language 'ara'" });

    const btn = document.getElementById('viewJobsReportBtn') as HTMLButtonElement;
    expect(btn.className).toContain('bad');
    await h.click(btn);

    const call = h.calls.find((c) => c.cmd === 'diagnostic_report');
    expect(call?.args.failed_jobs).toEqual([{ name: 'scan.pdf', error: "Failed loading language 'ara'" }]);
    expect(document.getElementById('errorReportModal')).not.toBeNull();
    expect(document.getElementById('diagnosticReportLog')?.getAttribute('dir')).toBe('ltr');
  });
});
