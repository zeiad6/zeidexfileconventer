//! Executes plans: probes inputs, runs engines, reports progress, places results beside originals.

use crate::format::{category_of, stem_of, Category};
use crate::ops::{Op, Rect};
use crate::plan::{self, Ctx, ImageInfo, MediaInfo, Step};
use crate::tools::{self, Tool};
use crate::{pdf, subtitle, Error, Result};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

/// Progress of one unit (`index`) of a job. Units can run in parallel, so events of
/// different units interleave.
#[derive(Debug)]
pub enum Event {
    Start { index: usize, total: usize, file: String, bytes: u64 },
    Progress { index: usize, fraction: f32 },
    Done { index: usize, output: PathBuf, bytes: u64 },
    Failed { index: usize, file: String, error: String },
}

/// Runtime pause / resume / cancel handle shared between a batch job and its worker pool.
#[derive(Default)]
pub struct JobControl {
    paused: Mutex<bool>,
    cv: Condvar,
    cancelled: AtomicBool,
}

impl JobControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pause(&self) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }

    pub fn resume(&self) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.cv.notify_all();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.cv.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Blocks while paused; returns `false` if cancelled.
    pub fn wait_gate(&self) -> bool {
        let mut paused = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        while *paused && !self.cancelled.load(Ordering::SeqCst) {
            paused = self.cv.wait(paused).unwrap_or_else(|e| e.into_inner());
        }
        !self.cancelled.load(Ordering::SeqCst)
    }
}

static MAX_PARALLEL: AtomicUsize = AtomicUsize::new(0);

/// Sets the global worker pool cap (`0` = automatic based on CPU cores).
pub fn set_max_parallel(n: usize) {
    MAX_PARALLEL.store(n, Ordering::Relaxed);
}

/// Default number of files processed at once. Engines are multithreaded themselves, so a
/// few parallel units are enough to keep every core busy on batches of small files.
pub fn default_parallelism() -> usize {
    let custom = MAX_PARALLEL.load(Ordering::Relaxed);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if custom > 0 {
        custom.clamp(1, cores.max(1))
    } else {
        cores.div_ceil(2).clamp(1, 4)
    }
}

/// Runs `op` on `inputs`: one output per file, or one for the whole selection for multi ops.
pub fn run(op: &Op, inputs: &[PathBuf], on: impl FnMut(Event) + Send) -> Vec<Result<PathBuf>> {
    run_with(op, inputs, default_parallelism(), on)
}

/// `run` with an explicit number of files processed at the same time.
pub fn run_with(op: &Op, inputs: &[PathBuf], parallel: usize, on: impl FnMut(Event) + Send) -> Vec<Result<PathBuf>> {
    run_with_control(op, inputs, parallel, Arc::new(JobControl::new()), on)
}

/// Runs `op` on `inputs` with explicit concurrency and pause/resume/cancel control.
pub fn run_with_control(
    op: &Op,
    inputs: &[PathBuf],
    parallel: usize,
    control: Arc<JobControl>,
    mut on: impl FnMut(Event) + Send,
) -> Vec<Result<PathBuf>> {
    let had_inputs = !inputs.is_empty();
    let first_input = inputs.first().cloned();
    let raw_inputs: Vec<PathBuf> = if matches!(op, Op::Archive { .. } | Op::Duplicates { .. }) {
        inputs.to_vec()
    } else {
        crate::format::expand_dropped_paths(inputs)
    };
    let inputs: Vec<PathBuf> = raw_inputs
        .iter()
        .map(|p| tools::normalize_engine_path(&std::path::absolute(p).unwrap_or_else(|_| p.clone())))
        .collect();
    // Dropping a folder expands to its files; an empty folder would otherwise "succeed" with
    // no output and no message, which reads as if the app did nothing wrong.
    if inputs.is_empty() {
        let (file, what) = if had_inputs {
            let path = first_input.unwrap_or_default();
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (file, format!("no files found in {}", path.display()))
        } else {
            (String::new(), "no input files".to_string())
        };
        on(Event::Failed { index: 0, file, error: what.clone() });
        return vec![Err(Error::BadOption(what))];
    }
    let mut dirs: Vec<&Path> = inputs.iter().filter_map(|p| p.parent()).collect();
    dirs.sort();
    dirs.dedup();
    dirs.into_iter().for_each(sweep_stale_staging);
    let units: Vec<Vec<PathBuf>> =
        if op.is_multi() { vec![inputs] } else { inputs.into_iter().map(|p| vec![p]).collect() };
    let total = units.len();
    let on = Mutex::new(on);
    let emit = |e: Event| (on.lock().unwrap_or_else(|p| p.into_inner()))(e);
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<PathBuf>>>> = (0..total).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..parallel.clamp(1, total.max(1)) {
            scope.spawn(|| loop {
                if !control.wait_gate() {
                    break;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(unit) = units.get(index) else { break };
                let file = unit[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let bytes = unit.iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum();
                emit(Event::Start { index, total, file: file.clone(), bytes });
                let r = if control.is_cancelled() {
                    Err(Error::Unsupported("cancelled".into()))
                } else {
                    run_unit_controlled(op, unit, Some(&control), &mut |fraction| {
                        emit(Event::Progress { index, fraction })
                    })
                };
                match &r {
                    Ok(p) => {
                        let bytes = output_bytes(p);
                        emit(Event::Done { index, output: p.clone(), bytes });
                    }
                    Err(e) => emit(Event::Failed { index, file, error: e.to_string() }),
                }
                *results[index].lock().unwrap_or_else(|p| p.into_inner()) = Some(r);
            });
        }
    });
    results
        .into_iter()
        .map(|m| {
            m.into_inner()
                .unwrap_or_else(|p| p.into_inner())
                .unwrap_or_else(|| Err(Error::Unsupported("cancelled".into())))
        })
        .collect()
}

static JOB: AtomicUsize = AtomicUsize::new(0);
/// Serialises "pick a free name + rename" so parallel units never claim the same name.
static PLACE: Mutex<()> = Mutex::new(());

/// Bytes of a finished output: the file itself, or every file in a produced folder.
fn output_bytes(output: &Path) -> u64 {
    if output.is_dir() {
        fs::read_dir(output)
            .map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0)
    } else {
        fs::metadata(output).map(|m| m.len()).unwrap_or(0)
    }
}

/// Commits a directory produced by a plan step to a unique sibling of `target`. When
/// `extracted` is set, the staged archive tree is safety-validated FIRST; on failure nothing is
/// renamed and the caller removes the scratch root. Keeping validate-before-rename in one
/// function is what the regression tests lock down.
fn commit_output_dir(output: &Path, target: &Path, extracted: bool) -> Result<PathBuf> {
    if extracted {
        crate::archive_guard::validate_extracted_tree(output).map_err(|g| Error::Failed {
            tool: "archive".into(),
            detail: format!("extraction blocked by safety check: {g}"),
        })?;
    }
    // commit_new takes PLACE itself; only the folder path needs it here.
    let _guard = PLACE.lock().unwrap_or_else(|p| p.into_inner());
    commit_dir_no_replace(output, target)
}

/// Moves the finished directory `src` to `target`, or `target 2`... when that name is taken,
/// and never knowingly replaces an existing file or directory — not even one another program
/// creates at the same moment.
///
/// Each candidate name is first *claimed* with `create_dir`, which fails if anything already
/// has the name; the empty claim is then exchanged for the staged directory by a rename.
/// Before this, the name was picked with `unique_dir` and renamed onto blindly, so a rival
/// empty directory created in between was silently replaced on Unix. std has no
/// rename-no-replace for directories, so a rival arriving in the brief claim-release/rename
/// gap can still win the name; the rename then fails (or, for an empty rival directory on
/// Unix, replaces it) — when it fails because the name is taken the next candidate is tried
/// instead of failing the job. Files keep the fully atomic hard-link claim in
/// [`move_no_replace`].
pub(crate) fn commit_dir_no_replace(src: &Path, target: &Path) -> Result<PathBuf> {
    let parent = target.parent().unwrap_or(Path::new("."));
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut n = 1u64;
    loop {
        let cand = if n == 1 { target.to_path_buf() } else { parent.join(format!("{name} {n}")) };
        n += 1;
        match fs::create_dir(&cand) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
        // Our own empty claim: exchange it for the staged tree right away.
        if let Err(e) = fs::remove_dir(&cand) {
            return Err(e.into());
        }
        match fs::rename(src, &cand) {
            Ok(()) => return Ok(cand),
            Err(_e) if taken(&cand) => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

fn run_unit_controlled(
    op: &Op,
    inputs: &[PathBuf],
    control: Option<&JobControl>,
    progress: &mut dyn FnMut(f32),
) -> Result<PathBuf> {
    let src = &inputs[0];
    if !src.exists() {
        return Err(Error::BadOption(format!("{} does not exist", src.display())));
    }
    match op {
        Op::Checksum => return checksum(src),
        Op::Rename { .. } | Op::Duplicates { .. } | Op::QrRead => {
            return Err(Error::Unsupported("this tool reports text: use runner::text_tool".into()))
        }
        _ => {}
    }
    let dest = src.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    // Scratch dir beside the output so the final rename never crosses filesystems. Created
    // exclusively: a pre-existing file or symlink at the staging name is never followed or
    // written through (see `create_staging_dir`).
    let tmp = create_staging_dir(&dest)?;
    let result = (|| {
        let steps: Vec<&Op> = match op {
            Op::Recipe(steps) => steps.iter().collect(),
            single => vec![single],
        };
        let mut input = inputs.to_vec();
        let mut last = None;
        // Only archive extraction commits a whole produced directory. Other directory-shaped
        // outputs (frame strips, ...) are generated by our own commands and need no archive guard.
        let mut last_step_extract = false;
        for (k, step) in steps.iter().enumerate() {
            last_step_extract = matches!(step, Op::Extract { .. });
            let stage = tmp.join(format!("stage{k}"));
            fs::create_dir_all(&stage)?;
            let mut ctx = probe(step, &input);
            let mut plan = plan::plan(step, &input, &ctx, &stage)?;
            let run_stage = |plan: &plan::Plan, progress: &mut dyn FnMut(f32)| -> Result<()> {
                let n = (plan.steps.len().max(1) * steps.len()) as f32;
                let base = (k * plan.steps.len().max(1)) as f32;
                for (i, s) in plan.steps.iter().enumerate() {
                    if let Some(ctrl) = control {
                        if !ctrl.wait_gate() {
                            return Err(Error::Unsupported("cancelled".into()));
                        }
                    }
                    exec_controlled(s, control, &mut |f| progress((base + i as f32 + f) / n))?;
                }
                Ok(())
            };
            if let Err(err) = run_stage(&plan, progress) {
                if ctx.hw_encoder.is_some() && !control.is_some_and(|c| c.is_cancelled()) {
                    // Graceful CPU fallback when a GPU encoder fails at runtime (driver/codec mismatch).
                    let _ = fs::remove_dir_all(&stage);
                    fs::create_dir_all(&stage)?;
                    ctx.hw_encoder = None;
                    plan = plan::plan(step, &input, &ctx, &stage)?;
                    run_stage(&plan, progress)?;
                } else {
                    return Err(err);
                }
            }
            if !plan.output.exists() {
                return Err(Error::Failed { tool: "engine".into(), detail: "no output file was produced".into() });
            }
            if k + 1 < steps.len() {
                if plan.output.is_dir() {
                    return Err(Error::Unsupported("recipe steps must produce one file".into()));
                }
                // Keep the original stem so the next step (and the final name) build on it.
                let ext = plan.output.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let carried = stage.join(format!("{}.{ext}", stem_of(src)));
                fs::rename(&plan.output, &carried)?;
                input = vec![carried];
            }
            last = Some(plan);
        }
        let plan = last.ok_or_else(|| Error::Unsupported("empty recipe".into()))?;
        let target = dest.join(&plan.name);
        if plan.output.is_dir() {
            commit_output_dir(&plan.output, &target, last_step_extract)
        } else {
            commit_new(&plan.output, &target)
        }
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Writes `<file>.sha256` (sha256sum format) beside the file and returns its path.
fn checksum(src: &Path) -> Result<PathBuf> {
    if src.is_dir() {
        return Err(Error::Unsupported("checksums are for files".into()));
    }
    let digest = crate::sha256::of_reader(fs::File::open(src)?)?;
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    write_new(&src.with_file_name(format!("{name}.sha256")), format!("{digest}  {name}\n").as_bytes())
}

/// Tools whose result is a report rather than a file (QR contents, duplicate groups, renames).
pub fn is_text_tool(op: &Op) -> bool {
    matches!(op, Op::Info | Op::QrRead | Op::Duplicates { .. } | Op::Rename { .. })
}

/// Runs a text tool over the whole selection and returns its report.
pub fn text_tool(op: &Op, inputs: &[PathBuf]) -> Result<String> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match op {
        Op::Info => {
            let mut out = String::new();
            for p in inputs {
                out += &format!("== {}\n{}\n", name(p), info(p).unwrap_or_else(|e| e.to_string()));
            }
            Ok(out)
        }
        Op::QrRead => {
            let mut out = String::new();
            for p in inputs {
                out += &format!("== {}\n{}\n", name(p), qr_read(p).unwrap_or_else(|e| e.to_string()));
            }
            Ok(out)
        }
        Op::Rename { .. } => {
            let pairs = rename(op, inputs)?;
            Ok(pairs.iter().map(|(a, b)| format!("{} -> {}\n", name(a), name(b))).collect())
        }
        Op::Duplicates { move_dupes } => duplicates(inputs, *move_dupes),
        _ => Err(Error::Unsupported("not a text tool".into())),
    }
}

/// Decoded QR codes / barcodes in an image, one per line (ZBar).
pub fn qr_read(src: &Path) -> Result<String> {
    let out =
        command(&tools::require(Tool::Zbar)?).args(["--quiet", "--raw"]).arg(src).stdin(Stdio::null()).output()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // zbarimg exits 4 when the image simply has no code in it.
    match (out.status.code(), text.is_empty()) {
        (Some(0), false) => Ok(text),
        (Some(0 | 4), _) => Err(Error::Unsupported("no QR code or barcode found".into())),
        _ => Err(Error::Failed { tool: "ZBar".into(), detail: String::from_utf8_lossy(&out.stderr).trim().into() }),
    }
}

/// Files under `inputs` (folders are walked) grouped by identical content. With `move_dupes`,
/// every copy but the first of each group is moved into a `Duplicates` folder beside it.
pub fn duplicates(inputs: &[PathBuf], move_dupes: bool) -> Result<String> {
    use std::collections::HashMap;
    let mut files = Vec::new();
    let mut skipped_links = 0usize;
    // Explicit symlink policy: a walk never descends into a symlinked directory found inside
    // a walked tree and never hashes or moves through a symlinked file found there. The old
    // `Path::is_dir()` walk followed links, so a cycle (`dir/loop -> ..`) expanded into
    // hundreds of phantom paths and a link to a folder outside the selection pulled that
    // folder's files into the report — with `move_dupes`, files would have been moved out
    // of a tree the user never chose. Descent is now into real directories only, which
    // makes cycles impossible. An explicitly selected top-level symlink is the user's own
    // choice: a link to a folder is walked once (links inside it are still not followed)
    // and a link to a file is reported but never moved. Unreadable entries are skipped
    // instead of aborting the whole report.
    let mut stack: Vec<(PathBuf, bool)> = inputs.iter().map(|p| (p.clone(), true)).collect();
    while let Some((p, explicit)) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        let ft = meta.file_type();
        if ft.is_symlink() && !explicit {
            skipped_links += 1;
            continue;
        }
        let is_dir = if ft.is_symlink() { p.is_dir() } else { ft.is_dir() };
        if is_dir {
            let Ok(rd) = fs::read_dir(&p) else { continue };
            for e in rd.flatten() {
                let name = e.file_name();
                // Skip hidden entries and our own Duplicates folders so reruns are stable.
                if !name.to_string_lossy().starts_with('.') && name != "Duplicates" {
                    stack.push((e.path(), false));
                }
            }
        } else if ft.is_file() || (explicit && ft.is_symlink() && p.is_file()) {
            files.push(p);
        } else if ft.is_symlink() {
            skipped_links += 1;
        }
    }
    files.sort();
    files.dedup();
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for f in files {
        if let Ok(m) = fs::metadata(&f) {
            by_size.entry(m.len()).or_default().push(f);
        }
    }
    let mut groups: Vec<Vec<PathBuf>> = Vec::new();
    for (size, same) in by_size {
        if same.len() < 2 || size == 0 {
            continue;
        }
        let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for f in same {
            if let Ok(file) = fs::File::open(&f) {
                if let Ok(digest) = crate::sha256::of_reader(file) {
                    by_hash.entry(digest).or_default().push(f);
                }
            }
        }
        groups.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    for g in &mut groups {
        g.sort();
    }
    groups.sort();
    if groups.is_empty() {
        let mut report = "no duplicates found\n".to_string();
        if skipped_links > 0 {
            report += &format!("{skipped_links} symbolic link(s) inside the selection were not followed\n");
        }
        return Ok(report);
    }
    let mut report = String::new();
    let mut wasted = 0u64;
    for g in &groups {
        let size = fs::metadata(&g[0]).map_or(0, |m| m.len());
        wasted += size * (g.len() as u64 - 1);
        report += &format!("{} copies, {} bytes each:\n", g.len(), size);
        for (i, f) in g.iter().enumerate() {
            let mut line = format!("  {}", f.display());
            if move_dupes && i > 0 {
                // An explicitly selected link to a file is reported above but never moved:
                // moving the path with a hard link would act on the target's content while
                // removing the link, which is not what "move the duplicate" means.
                let is_link = fs::symlink_metadata(f).is_ok_and(|m| m.file_type().is_symlink());
                if is_link {
                    line += "  (symbolic link kept in place)";
                } else {
                    let dir = f.parent().unwrap_or(Path::new(".")).join("Duplicates");
                    fs::create_dir_all(&dir)?;
                    let dst = commit_new(f, &dir.join(f.file_name().unwrap_or_default()))?;
                    line += &format!("  -> {}", dst.display());
                }
            }
            report += &line;
            report.push('\n');
        }
    }
    report += &format!("{} groups, {wasted} bytes in extra copies\n", groups.len());
    if skipped_links > 0 {
        report += &format!("{skipped_links} symbolic link(s) inside the selection were not followed\n");
    }
    Ok(report)
}

/// Batch rename in place; returns (old, new) pairs.
pub fn rename(op: &Op, inputs: &[PathBuf]) -> Result<Vec<(PathBuf, PathBuf)>> {
    let Op::Rename { pattern, start } = op else { return Err(Error::Unsupported("not a rename".into())) };
    let plan = crate::rename::plan(inputs, pattern, *start)?;
    crate::rename::apply(&plan)?;
    Ok(plan)
}

#[cfg(test)]
fn exec(step: &Step, report: &mut dyn FnMut(f32)) -> Result<()> {
    exec_controlled(step, None, report)
}

fn exec_controlled(step: &Step, control: Option<&JobControl>, report: &mut dyn FnMut(f32)) -> Result<()> {
    if control.is_some_and(|c| c.is_cancelled()) {
        return Err(Error::Unsupported("cancelled".into()));
    }
    match step {
        Step::Run { tool, args, cwd, progress_secs } => {
            run_tool_controlled(*tool, args, cwd.as_deref(), *progress_secs, control, report)
        }
        Step::MkDir(p) => Ok(fs::create_dir_all(p)?),
        Step::Copy { src, dst } => Ok(fs::copy(src, dst).map(|_| ())?),
        Step::WriteFile { path, contents } => Ok(fs::write(path, contents)?),
        Step::Subtitle { src, dst, shift_ms } => {
            let text = subtitle::decode(&fs::read(src)?);
            let to = dst.extension().and_then(|e| e.to_str()).unwrap_or("srt");
            let mut cues = subtitle::parse(&text);
            if cues.is_empty() {
                return Err(Error::Failed {
                    tool: "Subtitle".into(),
                    detail: "no subtitle cues were found: the file is empty or not SRT/WebVTT".into(),
                });
            }
            subtitle::shift(&mut cues, *shift_ms);
            Ok(fs::write(dst, subtitle::write(&cues, to))?)
        }
        Step::Dehaze { src, dst, strength } => {
            let (w, h, mut px) = crate::dehaze::read_ppm(&fs::read(src)?).ok_or_else(|| Error::Failed {
                tool: "dehaze".into(),
                detail: "could not read the decoded image".into(),
            })?;
            crate::dehaze::dehaze(&mut px, w, h, *strength);
            Ok(fs::write(dst, crate::dehaze::write_ppm(w, h, &px))?)
        }
        Step::Ico { pngs, dst } => {
            let data = pngs.iter().map(|(s, p)| Ok((*s, fs::read(p)?))).collect::<std::io::Result<Vec<_>>>()?;
            Ok(crate::ico::write_ico(&data, &mut fs::File::create(dst)?)?)
        }
        Step::JpegsToPdf { jpegs, dst } => {
            let data = jpegs.iter().map(fs::read).collect::<std::io::Result<Vec<_>>>()?;
            let mut out = fs::File::create(dst)?;
            Ok(pdf::jpegs_to_pdf(&data, &mut out)?)
        }
        Step::OcrDocument { src, out, work, cfg } => {
            let report = crate::ocr::run_document(src, out, work, cfg, report)?;
            if !report.failed.is_empty() {
                eprintln!("OCR: {}", report.summary());
            }
            Ok(())
        }
        Step::ExtractMotion { src, dst } => crate::motion::extract_motion_video(src, dst),
        Step::ArchivePreflight { archive, password } => preflight_archive(archive, password.as_deref(), control),
        Step::SmallestUnder { target, candidates, dst } => {
            let mut best: Option<(u64, &PathBuf)> = None;
            let mut last_err = None;
            for (steps, out) in candidates {
                if control.is_some_and(|c| c.is_cancelled()) {
                    return Err(Error::Unsupported("cancelled".into()));
                }
                // A candidate can fail on its own (an encoder option the engine lacks);
                // try the others before giving up.
                if let Err(e) = steps.iter().try_for_each(|st| exec_controlled(st, control, &mut |_| {})) {
                    last_err = Some(e);
                    continue;
                }
                let Ok(meta) = fs::metadata(out) else { continue };
                let size = meta.len();
                if best.map_or(true, |(b, _)| size < b) {
                    best = Some((size, out));
                }
                if size <= *target {
                    break;
                }
            }
            let (_, out) =
                best.ok_or_else(|| last_err.unwrap_or_else(|| Error::Unsupported("no candidates".into())))?;
            Ok(fs::rename(out, dst)?)
        }
    }
}

/// Bound on the `7z l -slt` output the preflight will read. The entry cap (200k) already
/// bounds a well-formed listing; this bound stops a hostile archive from making the
/// *listing itself* the memory problem.
const MAX_LISTING_BYTES: usize = 128 * 1024 * 1024;

/// Runs `7z l -slt` on `archive` and refuses to extract when the declared expansion
/// breaks the archive guard's budgets. Stderr is drained on its own thread (bounded
/// storage, unbounded draining) so a chatty 7-Zip can never deadlock against a full
/// pipe while its stdout is being read.
fn preflight_archive(archive: &Path, password: Option<&str>, control: Option<&JobControl>) -> Result<()> {
    let seven = tools::require(Tool::SevenZip)?;
    let pw = format!("-p{}", password.unwrap_or(""));
    let mut cmd = command(&seven);
    cmd.args(["l", "-slt", "-y"])
        .arg(&pw)
        .arg("--")
        .arg(archive)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| Error::Failed {
        tool: "archive".into(),
        detail: format!("could not list the archive before extraction: {e}"),
    })?;
    let mut stderr_pipe = child.stderr.take();
    let err_thread = thread::spawn(move || {
        let mut text = String::new();
        if let Some(pipe) = stderr_pipe.as_mut() {
            let mut buf = [0u8; 8192];
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if text.len() < 64 * 1024 {
                            let take = (64 * 1024 - text.len()).min(n);
                            text.push_str(&String::from_utf8_lossy(&buf[..take]));
                        }
                    }
                }
            }
        }
        text
    });

    let mut stdout = child.stdout.take().ok_or_else(|| Error::Failed {
        tool: "archive".into(),
        detail: "the archive listing stream was unavailable".into(),
    })?;
    let mut listing = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    let mut failure: Option<String> = None;
    loop {
        if control.is_some_and(|c| c.is_cancelled()) {
            let _ = child.kill();
            failure = Some("cancelled".into());
            break;
        }
        match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if listing.len() + n > MAX_LISTING_BYTES {
                    let _ = child.kill();
                    failure = Some("the archive listing is too large to verify safely".into());
                    break;
                }
                listing.extend_from_slice(&chunk[..n]);
            }
            Err(e) => {
                let _ = child.kill();
                failure = Some(format!("could not read the archive listing: {e}"));
                break;
            }
        }
    }
    drop(stdout);
    let status = child.wait();
    let stderr = err_thread.join().unwrap_or_default();
    if let Some(f) = failure {
        return Err(if f == "cancelled" {
            Error::Unsupported("cancelled".into())
        } else {
            Error::Failed { tool: "archive".into(), detail: f }
        });
    }
    let status = status.map_err(|e| Error::Failed {
        tool: "archive".into(),
        detail: format!("could not list the archive before extraction: {e}"),
    })?;
    if !status.success() {
        let detail = stderr.trim().to_string();
        return Err(Error::Failed {
            tool: "archive".into(),
            detail: if detail.is_empty() {
                format!("could not list the archive before extraction ({status})")
            } else {
                detail
            },
        });
    }
    crate::archive_guard::parse_7z_listing(&String::from_utf8_lossy(&listing)).map_err(|g| Error::Failed {
        tool: "archive".into(),
        detail: format!("extraction blocked by safety check: {g}"),
    })?;
    Ok(())
}

/// Strips Windows `\\?\` verbatim prefixes from an argument before passing it to an external
/// engine (handles bare paths and `-prefix=\\?\...` flags like `-sOutputFile=\\?\...` or `-o\\?\...`).
fn normalize_arg(arg: &OsString) -> OsString {
    #[cfg(windows)]
    {
        let s = arg.to_string_lossy();
        if let Some(pos) = s.find(r"\\?\") {
            let (prefix, rest) = s.split_at(pos);
            let mut out = String::with_capacity(s.len());
            out.push_str(prefix);
            out.push_str(&tools::normalize_windows_path_str(rest));
            return OsString::from(out);
        }
    }
    arg.clone()
}

/// Inserts `--tessdata-dir <dir>` into a Tesseract invocation so both `TESSDATA_PREFIX` and
/// `--tessdata-dir` point cleanly at the normalized bundled `tessdata` directory.
fn append_tessdata_dir(args: &[OsString], dir: &Path) -> Vec<OsString> {
    if args.iter().any(|a| a == "--tessdata-dir") {
        return args.to_vec();
    }
    let dir_os = tools::normalize_engine_path(dir).into_os_string();
    let mut out = Vec::with_capacity(args.len() + 2);
    // Tesseract expects `input outputbase [options...] [configfile...]`. Inserting right after
    // the two positional args keeps `--tessdata-dir` before any trailing config like `pdf`/`tsv`.
    let insert_at = args.len().min(2);
    out.extend_from_slice(&args[..insert_at]);
    out.push(OsString::from("--tessdata-dir"));
    out.push(dir_os);
    out.extend_from_slice(&args[insert_at..]);
    out
}

pub(crate) fn command(bin: &Path) -> Command {
    let bin = tools::normalize_engine_path(bin);
    #[allow(unused_mut)]
    let mut cmd = Command::new(&bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if let Some((key, dir)) = tools::bundled_env(&bin) {
        cmd.env(key, tools::normalize_engine_path(&dir));
    }
    cmd
}

fn run_tool(
    tool: Tool,
    args: &[OsString],
    cwd: Option<&Path>,
    progress_secs: Option<f64>,
    report: &mut dyn FnMut(f32),
) -> Result<()> {
    run_tool_controlled(tool, args, cwd, progress_secs, None, report)
}

/// Resolves a tool and prepares its arguments exactly as the runner does: Windows verbatim
/// prefixes stripped, and Tesseract pointed at a bundled `tessdata` directory. Shared with
/// [`crate::ocr`], which drives the same engines page by page.
pub(crate) fn engine_args(tool: Tool, args: &[OsString]) -> Result<(PathBuf, Vec<OsString>)> {
    let bin = tools::normalize_engine_path(&tools::require(tool)?);
    let mut normalized_args: Vec<OsString> = args.iter().map(normalize_arg).collect();
    if tool == Tool::Tesseract {
        if let Some(("TESSDATA_PREFIX", dir)) = tools::bundled_env(&bin) {
            normalized_args = append_tessdata_dir(&normalized_args, &dir);
        }
    }
    Ok((bin, normalized_args))
}

fn run_tool_controlled(
    tool: Tool,
    args: &[OsString],
    cwd: Option<&Path>,
    progress_secs: Option<f64>,
    control: Option<&JobControl>,
    report: &mut dyn FnMut(f32),
) -> Result<()> {
    let (bin, normalized_args) = engine_args(tool, args)?;
    let mut cmd = command(&bin);
    cmd.args(&normalized_args).stdin(Stdio::null()).stderr(Stdio::piped());
    cmd.stdout(if progress_secs.is_some() { Stdio::piped() } else { Stdio::null() });
    if let Some(dir) = cwd {
        cmd.current_dir(tools::normalize_engine_path(dir));
    }
    let mut child = cmd.spawn().map_err(|e| Error::Failed { tool: tool.label().into(), detail: e.to_string() })?;
    let mut stderr = child.stderr.take().expect("piped");
    let err_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let out_reader = if let (Some(total), Some(out)) = (progress_secs.filter(|t| *t > 0.0), child.stdout.take()) {
        let (tx, rx) = std::sync::mpsc::channel();
        let h = thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(std::result::Result::ok) {
                let v = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="));
                if let Some(us) = v.and_then(|v| v.trim().parse::<f64>().ok()) {
                    let _ = tx.send((us / 1e6 / total).clamp(0.0, 1.0) as f32);
                }
            }
        });
        Some((h, rx))
    } else {
        None
    };

    let status = loop {
        if let Some((_, ref rx)) = out_reader {
            while let Ok(f) = rx.try_recv() {
                report(f);
            }
        }
        if control.is_some_and(|c| c.is_cancelled()) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some((h, _)) = out_reader {
                let _ = h.join();
            }
            let _ = err_reader.join();
            return Err(Error::Unsupported("cancelled".into()));
        }
        if let Some(st) = child.try_wait()? {
            break st;
        }
        thread::sleep(std::time::Duration::from_millis(35));
    };

    if let Some((h, rx)) = out_reader {
        while let Ok(f) = rx.try_recv() {
            report(f);
        }
        let _ = h.join();
    }
    let err = err_reader.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        let note = format!("exit {:?}", status.code());
        Err(Error::Failed {
            tool: tool.label().into(),
            detail: crate::diagnostics::format_failure(tool.label(), &note, &err),
        })
    }
}

/// Runs a tool and returns its stdout.
pub fn capture(tool: Tool, args: &[&str], path: &Path) -> Result<String> {
    let path = tools::normalize_engine_path(path);
    let out = command(&tools::require(tool)?).args(args).arg(&path).stdin(Stdio::null()).output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Failed {
            tool: tool.label().into(),
            detail: crate::diagnostics::format_failure(tool.label(), "", &stderr),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn probe(op: &Op, inputs: &[PathBuf]) -> Ctx {
    let src = &inputs[0];
    let size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let mut ctx = Ctx { size, ..Ctx::default() };
    ctx.vips = tools::locate(Tool::Vips).is_some();
    match category_of(src) {
        Some(Category::Video | Category::Audio) => {
            ctx.media = probe_media(src);
            if matches!(op, Op::Join) {
                ctx.inputs = inputs.iter().map_while(|p| probe_media(p)).collect();
            }
        }
        Some(Category::Image) if matches!(op, Op::Crop(_) | Op::Background { .. }) => {
            // libvips reads the exact size and band count; without it FFprobe still supplies the
            // pixel size, which is all a ratio crop or a padding calculation needs.
            ctx.image = probe_image(src)
                .or_else(|| probe_media(src).map(|m| ImageInfo { width: m.width, height: m.height, bands: 3 }))
        }
        // Full-size render (the preview never upscales), so OCR boxes are already in source pixels.
        Some(Category::Image) => {
            if let Op::Redact { auto: Some(what), .. } = op {
                ctx.detected = if what == crate::ops::FACES {
                    detect_faces(src).unwrap_or_default()
                } else {
                    detect_text_file(src, what)
                        .or_else(|_| preview_png(src, 32767).and_then(|png| detect_text_png(&png, what)))
                        .unwrap_or_default()
                };
            }
        }
        _ => {}
    }
    if matches!(op, Op::StripMetadata) && category_of(src) == Some(Category::Image) {
        ctx.exiftool = tools::locate(Tool::ExifTool).is_some();
    }
    if matches!(op, Op::Watermark { .. } | Op::Slideshow { .. } | Op::WebSet) {
        ctx.dims = dimensions(src);
    }
    if matches!(op, Op::Transcribe { .. }) {
        ctx.whisper_model = tools::whisper_model();
    }
    if matches!(op, Op::Upscale { .. }) {
        ctx.esrgan_models = tools::esrgan_models();
    }
    if matches!(op, Op::RemoveBackground { .. }) {
        ctx.rembg_model = tools::rembg_model();
    }
    if crate::hwaccel::mode() != crate::hwaccel::HwAccelMode::Off
        && category_of(src) == Some(Category::Video)
        && matches!(op, Op::Convert { .. } | Op::Compress { .. })
    {
        ctx.hw_encoder = tools::locate(Tool::Ffmpeg).and_then(|bin| crate::hwaccel::detect_for_ffmpeg(&bin));
    }
    ctx
}

pub fn probe_media(src: &Path) -> Option<MediaInfo> {
    let out = capture(
        Tool::Ffprobe,
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,width,height,avg_frame_rate",
            "-of",
            "default=noprint_wrappers=1",
        ],
        src,
    )
    .ok()?;
    Some(parse_ffprobe(&out))
}

fn parse_ffprobe(out: &str) -> MediaInfo {
    let mut m = MediaInfo::default();
    // Stream fields follow their codec_type line; only the first video stream sets the canvas.
    let mut in_video = false;
    for line in out.lines() {
        match line.trim().split_once('=') {
            Some(("duration", v)) => m.duration = v.parse().unwrap_or(m.duration),
            Some(("codec_type", t)) => {
                in_video = t == "video" && !m.has_video;
                m.has_video |= t == "video";
                m.has_audio |= t == "audio";
                m.has_subs |= t == "subtitle";
            }
            Some(("width", v)) if in_video => m.width = v.parse().unwrap_or(0),
            Some(("height", v)) if in_video => m.height = v.parse().unwrap_or(0),
            Some(("avg_frame_rate", v)) if in_video => {
                if let Some((n, d)) = v.split_once('/') {
                    if let (Ok(n), Ok(d)) = (n.parse::<f64>(), d.parse::<f64>()) {
                        m.fps = if d > 0.0 { n / d } else { 0.0 };
                    }
                }
            }
            _ => {}
        }
    }
    m
}

pub fn probe_image(src: &Path) -> Option<ImageInfo> {
    let field = |f: &str| capture(Tool::VipsHeader, &["-f", f], src).ok()?.trim().parse::<u32>().ok();
    Some(ImageInfo { width: field("width")?, height: field("height")?, bands: field("bands")? })
}

/// Pixel size of an image or video (libvips first, FFprobe as fallback).
pub fn dimensions(src: &Path) -> Option<(u32, u32)> {
    if category_of(src) == Some(Category::Image) {
        if let Some(i) = probe_image(src) {
            return Some((i.width, i.height));
        }
    }
    probe_media(src).filter(|m| m.width > 0).map(|m| (m.width, m.height))
}

/// One video frame at `at` seconds as PNG, at most `max` px. Seeking before `-i` is fast and
/// lands on the exact frame because FFmpeg decodes forward from the previous keyframe.
pub fn frame_png(src: &Path, at: f64, max: u32) -> Result<Vec<u8>> {
    let out = scratch_file("frame", "png");
    let scale = format!("scale='min({max},iw)':'min({max},ih)':force_original_aspect_ratio=decrease");
    let seek = format!("{:.3}", at.max(0.0));
    let args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-ss", &seek, "-i"]
        .iter()
        .map(OsString::from)
        .chain([src.as_os_str().to_owned()])
        .chain(["-frames:v", "1", "-vf", &scale].iter().map(OsString::from))
        .chain([out.as_os_str().to_owned()])
        .collect();
    let r = run_tool(Tool::Ffmpeg, &args, None, None, &mut |_| {}).and_then(|_| Ok(fs::read(&out)?));
    let _ = fs::remove_file(&out);
    r
}

/// Waveform picture of an audio (or video soundtrack) file for the trim timeline.
pub fn waveform_png(src: &Path, width: u32, height: u32) -> Result<Vec<u8>> {
    let out = scratch_file("wave", "png");
    let graph = format!("[0:a]aformat=channel_layouts=mono,showwavespic=s={width}x{height}:colors=0xF07B1D[v]");
    let args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]
        .iter()
        .map(OsString::from)
        .chain([src.as_os_str().to_owned()])
        .chain(["-filter_complex", &graph, "-map", "[v]", "-frames:v", "1"].iter().map(OsString::from))
        .chain([out.as_os_str().to_owned()])
        .collect();
    let r = run_tool(Tool::Ffmpeg, &args, None, None, &mut |_| {}).and_then(|_| Ok(fs::read(&out)?));
    let _ = fs::remove_file(&out);
    r
}

/// PNG preview no larger than `max` px: the image itself, or a frame from a video.
pub fn preview_png(src: &Path, max: u32) -> Result<Vec<u8>> {
    let max = max.clamp(16, 32767);
    let out = std::env::temp_dir().join(format!(
        "zeidex-preview-{}-{}.png",
        std::process::id(),
        JOB.fetch_add(1, Ordering::Relaxed)
    ));
    let m = max.to_string();
    let via_ffmpeg = |seek: &str| -> Result<()> {
        let scale = format!("scale='min({max},iw)':'min({max},ih)':force_original_aspect_ratio=decrease");
        let args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-ss", seek, "-i"]
            .iter()
            .map(OsString::from)
            .chain([src.as_os_str().to_owned()])
            .chain(["-frames:v", "1", "-vf", &scale].iter().map(OsString::from))
            .chain([out.as_os_str().to_owned()])
            .collect();
        run_tool(Tool::Ffmpeg, &args, None, None, &mut |_| {})
    };
    let made = match category_of(src) {
        Some(Category::Video) => {
            let at = probe_media(src).map_or(0.0, |m| (m.duration / 3.0).min(5.0));
            via_ffmpeg(&format!("{at:.2}"))
        }
        Some(Category::Image)
            if tools::locate(Tool::Vips).is_some() && crate::format::ext_of(src).as_deref() != Some("bmp") =>
        {
            let args: Vec<OsString> = vec![
                "thumbnail".into(),
                src.as_os_str().to_owned(),
                out.as_os_str().to_owned(),
                m.clone().into(),
                "--height".into(),
                m.into(),
                "--size".into(),
                "down".into(),
            ];
            run_tool(Tool::Vips, &args, None, None, &mut |_| {})
        }
        Some(Category::Image) => via_ffmpeg("0"),
        _ => Err(Error::Unsupported("no preview for this file type".into())),
    };
    let data = made.and_then(|_| Ok(fs::read(&out)?));
    let _ = fs::remove_file(&out);
    data
}

fn scratch_file(tag: &str, ext: &str) -> PathBuf {
    tools::normalize_engine_path(&std::env::temp_dir().join(format!(
        "zeidex-{tag}-{}-{}.{ext}",
        std::process::id(),
        JOB.fetch_add(1, Ordering::Relaxed)
    )))
}

/// Text lines found by Tesseract in an image file, as boxes in that image's pixels.
/// A `pii:` language prefix keeps only personal data (see [`parse_tsv_pii`]).
pub fn detect_text_file(src: &Path, lang: &str) -> Result<Vec<Rect>> {
    let (pii, lang) = match lang.strip_prefix(crate::ops::PII_PREFIX) {
        Some(l) => (true, l),
        None => (false, lang),
    };
    if !lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '_') {
        return Err(Error::BadOption(format!("lang={lang}")));
    }
    let bin = tools::require(Tool::Tesseract)?;
    let src = tools::normalize_engine_path(src);
    let mut cmd = command(&bin);
    cmd.arg(&src).args(["stdout", "-l", lang]);
    if let Some(("TESSDATA_PREFIX", dir)) = tools::bundled_env(&bin) {
        cmd.arg("--tessdata-dir").arg(dir);
    }
    let out = cmd.arg("tsv").stdin(Stdio::null()).output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Failed {
            tool: "Tesseract".into(),
            detail: crate::diagnostics::format_failure("Tesseract", "", &stderr),
        });
    }
    let tsv = String::from_utf8_lossy(&out.stdout);
    Ok(if pii { parse_tsv_pii(&tsv) } else { parse_tsv(&tsv) })
}

/// Text lines found by Tesseract in a PNG, as boxes in that PNG's pixels (for auto-redact).
pub fn detect_text_png(png: &[u8], lang: &str) -> Result<Vec<Rect>> {
    let (pii, lang) = match lang.strip_prefix(crate::ops::PII_PREFIX) {
        Some(l) => (true, l),
        None => (false, lang),
    };
    if !lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '_') {
        return Err(Error::BadOption(format!("lang={lang}")));
    }
    let input = scratch_file("ocr", "png");
    fs::write(&input, png)?;
    let bin = tools::require(Tool::Tesseract)?;
    let mut cmd = command(&bin);
    cmd.arg(&input).args(["stdout", "-l", lang]);
    if let Some(("TESSDATA_PREFIX", dir)) = tools::bundled_env(&bin) {
        cmd.arg("--tessdata-dir").arg(dir);
    }
    let out = cmd.arg("tsv").stdin(Stdio::null()).output();
    let _ = fs::remove_file(&input);
    let out = out?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Error::Failed {
            tool: "Tesseract".into(),
            detail: crate::diagnostics::format_failure("Tesseract", "", &stderr),
        });
    }
    let tsv = String::from_utf8_lossy(&out.stdout);
    Ok(if pii { parse_tsv_pii(&tsv) } else { parse_tsv(&tsv) })
}

/// Merges confident words of each Tesseract line into one padded box.
fn parse_tsv(tsv: &str) -> Vec<Rect> {
    /// Minimum word confidence (0-100) worth hiding.
    const MIN_CONF: f64 = 40.0;
    const PAD: u32 = 4;
    // (block, paragraph, line) -> bounding box as (x0, y0, x1, y1)
    type LineKey = (u32, u32, u32);
    type Bounds = (u32, u32, u32, u32);
    let mut lines: Vec<(LineKey, Bounds)> = Vec::new();
    for row in tsv.lines().skip(1) {
        let c: Vec<&str> = row.split('\t').collect();
        if c.len() < 12 || c[0] != "5" || c[11].trim().is_empty() {
            continue;
        }
        let n = |i: usize| c[i].parse::<u32>().unwrap_or(0);
        if c[10].parse::<f64>().unwrap_or(-1.0) < MIN_CONF {
            continue;
        }
        let key = (n(2), n(3), n(4));
        let (x0, y0, x1, y1) = (n(6), n(7), n(6) + n(8), n(7) + n(9));
        match lines.iter_mut().find(|(k, _)| *k == key) {
            Some((_, b)) => *b = (b.0.min(x0), b.1.min(y0), b.2.max(x1), b.3.max(y1)),
            None => lines.push((key, (x0, y0, x1, y1))),
        }
    }
    lines
        .into_iter()
        .map(|(_, (x0, y0, x1, y1))| {
            let (x, y) = (x0.saturating_sub(PAD), y0.saturating_sub(PAD));
            Rect { x, y, w: x1 + PAD - x, h: y1 + PAD - y }
        })
        .collect()
}

/// Boxes around personal data in Tesseract TSV: e-mail addresses, and runs of number-like
/// words holding at least [`PII_MIN_DIGITS`] digits (phone, card, IBAN and ID numbers, which
/// OCR often splits at spaces or dashes). Other text stays visible.
fn parse_tsv_pii(tsv: &str) -> Vec<Rect> {
    const MIN_CONF: f64 = 40.0;
    const PAD: u32 = 4;
    type LineKey = (u32, u32, u32);
    type Bounds = (u32, u32, u32, u32);
    let mut lines: Vec<(LineKey, Vec<(String, Bounds)>)> = Vec::new();
    for row in tsv.lines().skip(1) {
        let c: Vec<&str> = row.split('\t').collect();
        if c.len() < 12 || c[0] != "5" || c[11].trim().is_empty() {
            continue;
        }
        if c[10].parse::<f64>().unwrap_or(-1.0) < MIN_CONF {
            continue;
        }
        let n = |i: usize| c[i].parse::<u32>().unwrap_or(0);
        let key = (n(2), n(3), n(4));
        let word = (c[11].trim().to_string(), (n(6), n(7), n(6) + n(8), n(7) + n(9)));
        match lines.iter_mut().find(|(k, _)| *k == key) {
            Some((_, words)) => words.push(word),
            None => lines.push((key, vec![word])),
        }
    }
    let mut hits: Vec<Bounds> = Vec::new();
    for (_, words) in &lines {
        let mut run: Option<(Bounds, usize)> = None;
        for (text, b) in words {
            if is_email(text) {
                hits.push(*b);
            }
            let numeric = text.chars().all(|ch| ch.is_numeric() || "+-()./".contains(ch));
            let digits = text.chars().filter(|ch| ch.is_numeric()).count();
            if numeric && digits > 0 {
                run = Some(match run {
                    Some((r, d)) => ((r.0.min(b.0), r.1.min(b.1), r.2.max(b.2), r.3.max(b.3)), d + digits),
                    None => (*b, digits),
                });
            } else if let Some((r, d)) = run.take() {
                if d >= PII_MIN_DIGITS {
                    hits.push(r);
                }
            }
        }
        if let Some((r, d)) = run {
            if d >= PII_MIN_DIGITS {
                hits.push(r);
            }
        }
    }
    hits.into_iter()
        .map(|(x0, y0, x1, y1)| {
            let (x, y) = (x0.saturating_sub(PAD), y0.saturating_sub(PAD));
            Rect { x, y, w: x1 + PAD - x, h: y1 + PAD - y }
        })
        .collect()
}

/// Shortest digit run treated as personal data: 7 covers local phone numbers without
/// catching years, prices or page numbers.
const PII_MIN_DIGITS: usize = 7;

fn is_email(word: &str) -> bool {
    // Sentence punctuation sticks to the address in OCR output ("mail me at a@b.com.").
    let w = word.trim_matches(|c: char| ".,;:()<>[]\"'".contains(c));
    match w.split_once('@') {
        Some((user, host)) => {
            !user.is_empty()
                && !host.contains('@')
                && host.contains('.')
                && !host.ends_with('.')
                && !host.starts_with('.')
        }
        None => false,
    }
}

/// Longest side the face detector works at; boxes are scaled back to the original.
const FACE_DETECT_MAX: u32 = 800;
/// Grow detected faces so hair line and chin are covered too.
const FACE_PAD: f64 = 0.15;

/// Faces in an image file, as boxes in its own pixels (padded for redaction).
pub fn detect_faces(src: &Path) -> Result<Vec<Rect>> {
    static CASCADE: std::sync::OnceLock<crate::faces::Cascade> = std::sync::OnceLock::new();
    let (full_w, full_h) = dimensions(src).ok_or_else(|| Error::Unsupported("could not read the image size".into()))?;
    let pgm = scratch_file("faces", "pgm");
    let scale = format!("scale='min({FACE_DETECT_MAX},iw)':-2,format=gray");
    let args: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]
        .iter()
        .map(OsString::from)
        .chain([src.as_os_str().to_owned()])
        .chain(["-frames:v", "1", "-vf", &scale].iter().map(OsString::from))
        .chain([pgm.as_os_str().to_owned()])
        .collect();
    let made = run_tool(Tool::Ffmpeg, &args, None, None, &mut |_| {});
    let data = made.and_then(|_| Ok(fs::read(&pgm)?));
    let _ = fs::remove_file(&pgm);
    let (w, h, gray) = crate::dehaze::read_pgm(&data?)
        .ok_or_else(|| Error::Failed { tool: "faces".into(), detail: "could not decode the image".into() })?;
    let k = full_w as f64 / w as f64;
    let faces = CASCADE.get_or_init(crate::faces::Cascade::frontal_face).detect(&gray, w, h);
    Ok(faces
        .into_iter()
        .map(|r| {
            let pad = r.w as f64 * FACE_PAD;
            let x = ((r.x as f64 - pad) * k).max(0.0) as u32;
            let y = ((r.y as f64 - pad) * k).max(0.0) as u32;
            let w = ((r.w as f64 + 2.0 * pad) * k) as u32;
            let h = ((r.h as f64 + 2.0 * pad) * k) as u32;
            Rect { x, y, w: w.min(full_w.saturating_sub(x)).max(1), h: h.min(full_h.saturating_sub(y)).max(1) }
        })
        .collect())
}

/// Faces in a PNG (the editor preview), in that PNG's pixels.
pub fn detect_faces_png(png: &[u8]) -> Result<Vec<Rect>> {
    let file = scratch_file("faces-in", "png");
    fs::write(&file, png)?;
    let r = detect_faces(&file);
    let _ = fs::remove_file(&file);
    r
}

/// Small PNG per PDF page for the page organizer (Ghostscript at `dpi`).
pub fn pdf_thumbnails(src: &Path, dpi: u32) -> Result<Vec<Vec<u8>>> {
    let dir = scratch_file("thumbs", "d");
    fs::create_dir_all(&dir)?;
    let mut out_arg = OsString::from("-sOutputFile=");
    out_arg.push(dir.join("p-%04d.png").as_os_str());
    let args: Vec<OsString> = vec![
        "-dSAFER".into(),
        "-dBATCH".into(),
        "-dNOPAUSE".into(),
        "-dQUIET".into(),
        "-sDEVICE=png16m".into(),
        format!("-r{dpi}").into(),
        out_arg,
        src.as_os_str().to_owned(),
    ];
    let result = run_tool(Tool::Ghostscript, &args, None, None, &mut |_| {}).and_then(|_| {
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)?.flatten().map(|e| e.path()).collect();
        files.sort();
        Ok(files.iter().map(fs::read).collect::<std::io::Result<Vec<_>>>()?)
    });
    let _ = fs::remove_dir_all(&dir);
    result
}

/// Human-readable metadata dump for the Info tool.
pub fn info(src: &Path) -> Result<String> {
    match category_of(src) {
        // ExifTool knows camera, lens and GPS tags; vipsheader is the fallback.
        Some(Category::Image) if tools::locate(Tool::ExifTool).is_some() => {
            capture(Tool::ExifTool, &["-G1", "-s"], src)
        }
        Some(Category::Image) => capture(Tool::VipsHeader, &["-a"], src),
        Some(Category::Video | Category::Audio) => {
            capture(Tool::Ffprobe, &["-hide_banner", "-show_format", "-show_streams"], src)
        }
        Some(Category::Pdf) => {
            let pages = capture(Tool::Qpdf, &["--show-npages"], src)?;
            let check = capture(Tool::Qpdf, &["--check"], src).unwrap_or_default();
            Ok(format!("pages: {}\n{check}", pages.trim()))
        }
        _ => Err(Error::Unsupported("no metadata reader for this file type".into())),
    }
}

/// `name`, then `name 2`, `name 3`... for folders, whose names may contain dots.
pub fn unique_dir(p: &Path) -> PathBuf {
    if !taken(p) {
        return p.to_path_buf();
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = p.parent().unwrap_or(Path::new("."));
    (2..).map(|n| parent.join(format!("{name} {n}"))).find(|c| !taken(c)).expect("unbounded range")
}

/// `name.ext`, then `name 2.ext`, `name 3.ext`... until free (the Android app's scheme too).
pub fn unique_path(p: &Path) -> PathBuf {
    candidates(p).find(|c| !taken(c)).expect("unbounded range")
}

/// `p`, then `stem 2.ext`, `stem 3.ext`...
fn candidates(p: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let parent = p.parent().unwrap_or(Path::new(".")).to_path_buf();
    let (stem, rest) = split_name(p);
    std::iter::once(p.to_path_buf()).chain((2..).map(move |n| {
        let mut name = stem.clone();
        name.push(format!(" {n}"));
        name.push(&rest);
        parent.join(name)
    }))
}

/// Splits a file name where the counter goes: `a.tar.gz` -> (`a`, `.tar.gz`).
///
/// Names are not guaranteed to be UTF-8 (a Latin-1 name copied off an old disk, an archive
/// entry), and `stem_of` answers `"file"` for those. Splitting on the byte offset of that
/// fallback would slice a lossy string mid-character (a panic) or mangle the name, so a name
/// that is not valid text is split losslessly at its extension instead, keeping every byte.
fn split_name(p: &Path) -> (OsString, OsString) {
    let Some(name) = p.file_name() else {
        return (OsString::from("file"), OsString::new());
    };
    if let Some(text) = name.to_str() {
        let stem = stem_of(p);
        if let Some(rest) = text.strip_prefix(stem.as_str()) {
            return (OsString::from(stem), OsString::from(rest));
        }
    }
    let stem = p.file_stem().unwrap_or(name).to_os_string();
    let mut rest = OsString::new();
    if let Some(ext) = p.extension() {
        rest.push(".");
        rest.push(ext);
    }
    (stem, rest)
}

/// A name is taken by anything at all, including a dangling symlink.
fn taken(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Prefix of every staging file and folder; a crash can leave them behind (see
/// [`sweep_stale_staging`]).
pub const STAGING_PREFIX: &str = ".zeidex-";

/// A fresh hidden name in `dir` for work in progress (`ext` may be empty).
pub fn staging_path(dir: &Path, ext: &str) -> PathBuf {
    let n = JOB.fetch_add(1, Ordering::Relaxed);
    let dot = if ext.is_empty() { "" } else { "." };
    dir.join(format!("{STAGING_PREFIX}{}-{n}{dot}{ext}", std::process::id()))
}

/// Creates a staging directory at a fresh [`staging_path`] name with `create_dir`, which
/// refuses an existing file, directory or symlink instead of following it. The plain
/// `create_dir_all` used before would happily write a job's scratch tree through a symlink
/// someone planted at the predictable staging name. Collisions just draw the next name.
pub fn create_staging_dir(dir: &Path) -> Result<PathBuf> {
    for _ in 0..1024 {
        let cand = staging_path(dir, "");
        match fs::create_dir(&cand) {
            Ok(()) => return Ok(cand),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Unsupported("could not allocate a staging folder name".into()))
}

/// Like [`create_staging_dir`] for a file: `create_new` (O_EXCL) refuses to follow or
/// truncate anything already at the staging name, including a dangling symlink.
pub fn create_staging_file(dir: &Path, ext: &str) -> Result<(PathBuf, fs::File)> {
    for _ in 0..1024 {
        let cand = staging_path(dir, ext);
        match fs::OpenOptions::new().write(true).create_new(true).open(&cand) {
            Ok(f) => return Ok((cand, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Unsupported("could not allocate a staging file name".into()))
}

/// Moves the finished file `src` to `target`, or `target 2.ext`... when that name exists, and
/// never replaces an existing file — not even one another program creates at the same moment.
///
/// The commit is a hard link, which the OS refuses when the name exists, followed by removing
/// the staging name. Filesystems without hard links (FAT, exFAT, some network shares) fall
/// back to a checked rename, serialised with every other commit in this process.
pub fn commit_new(src: &Path, target: &Path) -> Result<PathBuf> {
    // Flush the data before the name appears, so a power cut cannot leave a named but empty file.
    if let Ok(f) = fs::OpenOptions::new().write(true).open(src) {
        let _ = f.sync_all();
    }
    let _guard = PLACE.lock().unwrap_or_else(|p| p.into_inner());
    for cand in candidates(target) {
        match move_no_replace(src, &cand) {
            Ok(()) => return Ok(cand),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!("unbounded candidates")
}

/// Renames the file `src` to exactly `dst`, failing with `AlreadyExists` instead of replacing
/// whatever is there. A hard link is the exclusive step; without hard-link support the name is
/// checked right before a plain rename.
pub fn move_no_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    if taken(dst) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    // Directories cannot be hard-linked, and the copy fallback below would mangle one into
    // a regular file, so a real directory moves by rename. The destination was just checked
    // free. Honest residual for directories only: std exposes no rename-no-replace, so on
    // Unix a rival *empty* directory created at `dst` in between would be replaced by the
    // rename (a rival file or non-empty directory makes it fail, mapped to AlreadyExists
    // below). Files — the overwhelmingly common case — keep the atomic hard-link claim.
    if fs::symlink_metadata(src)?.is_dir() {
        return match fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(_e) if taken(dst) => Err(std::io::ErrorKind::AlreadyExists.into()),
            Err(e) => Err(e),
        };
    }
    match fs::hard_link(src, dst) {
        Ok(()) => fs::remove_file(src),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) if taken(dst) => Err(std::io::ErrorKind::AlreadyExists.into()),
        Err(_) => {
            // No hard links on this filesystem (FAT, exFAT, some network shares). `rename`
            // replaces an existing destination on Unix, so claiming the name with `create_new`
            // first is what keeps another program's file from being overwritten. The bytes are
            // copied into the claimed name; a failed copy removes it again.
            let mut out = match fs::OpenOptions::new().write(true).create_new(true).open(dst) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(e),
                Err(e) => return Err(e),
            };
            let copied = (|| -> std::io::Result<()> {
                let mut input = fs::File::open(src)?;
                std::io::copy(&mut input, &mut out)?;
                out.sync_all()
            })();
            drop(out);
            if let Err(e) = copied {
                let _ = fs::remove_file(dst);
                return Err(e);
            }
            fs::remove_file(src)
        }
    }
}

/// Writes `data` to a staging file beside `target` and commits it with [`commit_new`]. The
/// staging file is created exclusively (`create_new`), so a file or symlink planted at the
/// predictable staging name is neither followed nor truncated — before, `fs::write` happily
/// overwrote through such a symlink.
pub fn write_new(target: &Path, data: &[u8]) -> Result<PathBuf> {
    use std::io::Write as _;
    let dir = target.parent().unwrap_or(Path::new("."));
    let (staged, mut file) = create_staging_file(dir, "part")?;
    let written = file.write_all(data).and_then(|()| file.flush());
    drop(file);
    let committed = written.map_err(Error::from).and_then(|_| commit_new(&staged, target));
    if committed.is_err() {
        let _ = fs::remove_file(&staged);
    }
    committed
}

/// Staging older than this belongs to a run that was killed: no job writes for two days.
const STALE_STAGING: std::time::Duration = std::time::Duration::from_secs(2 * 24 * 60 * 60);

/// Removes staging files and folders a killed run left in `dir` (cancel and failure already
/// clean up after themselves; only a crash or power cut can leave these).
pub fn sweep_stale_staging(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if !is_staging_name(&e.file_name().to_string_lossy()) {
            continue;
        }
        // Inspect the entry itself, never through a link: a planted symlink at a staging
        // name is left alone (removing our own leftover never needs to follow it), and a
        // merely prefix-sharing name of the user's is not ours to delete.
        let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        let stale = meta.modified().ok().and_then(|t| t.elapsed().ok());
        if stale.is_some_and(|age| age > STALE_STAGING) {
            let p = e.path();
            let _ = if meta.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
        }
    }
}

/// Whether `name` has the exact shape our staging names take: `.zeidex-<pid>-<counter>` with
/// an optional `.<ext>`, or the batch-rename flavour `.zeidex-rename-<stamp>-<i>`. The sweep
/// deletes by name, so it must recognise its own names precisely rather than anything that
/// merely starts with the prefix.
fn is_staging_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(STAGING_PREFIX) else { return false };
    let rest = rest.strip_prefix("rename-").unwrap_or(rest);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((pid, tail)) = rest.split_once('-') else { return false };
    if !digits(pid) {
        return false;
    }
    let counter = tail.split('.').next().unwrap_or("");
    digits(counter)
        && tail[counter.len()..]
            .strip_prefix('.')
            .map_or(true, |ext| !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zeidex-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn tesseract_tsv_lines() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   4\t1\t1\t1\t1\t0\t10\t20\t200\t30\t-1\t\n\
                   5\t1\t1\t1\t1\t1\t10\t20\t50\t30\t95.1\tHello\n\
                   5\t1\t1\t1\t1\t2\t70\t22\t60\t26\t90\tworld\n\
                   5\t1\t1\t1\t2\t1\t10\t80\t40\t20\t12\tnoise\n\
                   5\t1\t2\t1\t1\t1\t2\t2\t30\t10\t88\tTop\n";
        assert_eq!(parse_tsv(tsv), vec![Rect { x: 6, y: 16, w: 128, h: 38 }, Rect { x: 0, y: 0, w: 36, h: 16 }]);
    }

    #[test]
    fn tesseract_tsv_pii_only() {
        let h = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";
        let w = |line: u32, word: u32, x: u32, text: &str| {
            format!("5\t1\t1\t1\t{line}\t{word}\t{x}\t10\t20\t10\t90\t{text}\n")
        };
        let tsv = [
            h.to_string(),
            // "Call +966 55 123 4567 now" -> one box over the four number words
            w(1, 1, 0, "Call"),
            w(1, 2, 30, "+966"),
            w(1, 3, 60, "55"),
            w(1, 4, 90, "123"),
            w(1, 5, 120, "4567"),
            w(1, 6, 150, "now"),
            // "mail: a.b@example.com." -> the address only
            w(2, 1, 0, "mail:"),
            w(2, 2, 40, "a.b@example.com."),
            // "Invoice 2024 total 350" -> nothing personal
            w(3, 1, 0, "Invoice"),
            w(3, 2, 40, "2024"),
            w(3, 3, 70, "total"),
            w(3, 4, 100, "350"),
        ]
        .concat();
        assert_eq!(parse_tsv_pii(&tsv), vec![Rect { x: 26, y: 6, w: 118, h: 18 }, Rect { x: 36, y: 6, w: 28, h: 18 }]);
        assert!(!is_email("@handle") && !is_email("a@b") && is_email("<x@y.org>"));
    }

    /// Needs FFmpeg; skipped when it is missing.
    #[test]
    fn frames_and_waveforms_with_real_engines() {
        let Some(ff) = tools::locate(Tool::Ffmpeg) else { return };
        let d = scratch("frames");
        let clip = d.join("c.mp4");
        let ok = Command::new(&ff)
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=10", "-f", "lavfi", "-i"])
            .args(["sine=frequency=440", "-t", "2", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(ok.success());
        let a = frame_png(&clip, 0.0, 160).unwrap();
        let b = frame_png(&clip, 1.5, 160).unwrap();
        assert!(a.starts_with(b"\x89PNG") && b.starts_with(b"\x89PNG") && a != b, "different frames");
        assert!(waveform_png(&clip, 400, 60).unwrap().starts_with(b"\x89PNG"));
        fs::remove_dir_all(&d).unwrap();
    }

    /// Needs Ghostscript (and Tesseract for the OCR half); skipped when they are missing.
    #[test]
    fn thumbnails_and_text_detection_with_real_engines() {
        let Some(gs) = tools::locate(Tool::Ghostscript) else { return };
        let d = scratch("engines");
        let ps = d.join("t.ps");
        fs::write(&ps, "%!PS\n/Helvetica findfont 40 scalefont setfont\n60 700 moveto (Hello Zeidex 2026) show\nshowpage\nshowpage\n").unwrap();
        let pdf = d.join("t.pdf");
        let made = Command::new(&gs)
            .args(["-q", "-dSAFER", "-dBATCH", "-dNOPAUSE", "-sDEVICE=pdfwrite"])
            .arg(format!("-sOutputFile={}", pdf.display()))
            .arg(&ps)
            .status()
            .unwrap();
        assert!(made.success());
        let thumbs = pdf_thumbnails(&pdf, 20).unwrap();
        assert_eq!(thumbs.len(), 2);
        assert!(thumbs.iter().all(|t| t.starts_with(b"\x89PNG")));
        if tools::locate(Tool::Tesseract).is_some() {
            let page = pdf_thumbnails(&pdf, 72).unwrap().remove(0);
            let boxes = detect_text_png(&page, "eng").unwrap();
            assert_eq!(boxes.len(), 1, "{boxes:?}");
            assert!(boxes[0].w > 200 && boxes[0].y < 150, "{boxes:?}");
        }
        fs::remove_dir_all(&d).unwrap();
    }

    /// A legacy name that is not UTF-8 must not panic the commit (it used to slice the lossy
    /// text mid-character) and must keep every byte of the name.
    #[test]
    #[cfg(unix)]
    fn commit_new_survives_a_non_utf8_name() {
        use std::os::unix::ffi::OsStringExt;
        let d = scratch("nonutf8");
        // Two ASCII bytes then a raw 0xFF: the lossy replacement char covers bytes 2..5, so an
        // offset-based split of the lossy text lands inside it.
        let name = OsString::from_vec(vec![b'a', b'b', 0xFF, b'.', b'j', b'p', b'g']);
        fs::write(d.join("stage"), b"x").unwrap();
        let out = commit_new(&d.join("stage"), &d.join(&name)).expect("commit must not panic");
        assert_eq!(out.file_name(), Some(name.as_os_str()), "the name is preserved byte for byte");
        assert_eq!(fs::read(&out).unwrap(), b"x");

        // A second commit of the same target gets a numbered sibling that is still valid bytes.
        fs::write(d.join("stage2"), b"y").unwrap();
        let second = commit_new(&d.join("stage2"), &d.join(&name)).unwrap();
        assert_ne!(second, out);
        assert!(second.file_name().is_some_and(|n| n.to_string_lossy().contains('2')));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unique_names() {
        let d = scratch("unique");
        let a = d.join("a.tar.gz");
        assert_eq!(unique_path(&a), a);
        fs::write(&a, "").unwrap();
        assert_eq!(unique_path(&a), d.join("a 2.tar.gz"));
        fs::write(d.join("a 2.tar.gz"), "").unwrap();
        assert_eq!(unique_path(&a), d.join("a 3.tar.gz"));
        fs::create_dir(d.join("folder")).unwrap();
        assert_eq!(unique_dir(&d.join("folder")), d.join("folder 2"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn commit_never_replaces_an_existing_file() {
        let d = scratch("commit");
        let target = d.join("photo.png");
        fs::write(&target, "original").unwrap();
        fs::write(d.join("photo 2.png"), "second").unwrap();

        let staged = staging_path(&d, "part");
        fs::write(&staged, "new").unwrap();
        let out = commit_new(&staged, &target).unwrap();
        assert_eq!(out, d.join("photo 3.png"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
        assert_eq!(fs::read_to_string(d.join("photo 2.png")).unwrap(), "second");
        assert_eq!(fs::read_to_string(&out).unwrap(), "new");
        assert!(!staged.exists(), "the staging name is gone after the commit");

        let written = write_new(&target, b"bytes").unwrap();
        assert_eq!(written, d.join("photo 4.png"));
        let left: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(STAGING_PREFIX))
            .collect();
        assert!(left.is_empty(), "no staging file survives: {left:?}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn commit_extracted_dir_commits_a_clean_tree() {
        let d = scratch("commit-extract-ok");
        let stage = d.join("extracted");
        fs::create_dir_all(stage.join("sub")).unwrap();
        fs::write(stage.join("a.txt"), b"a").unwrap();
        fs::write(stage.join("sub/b.txt"), b"b").unwrap();

        let target = d.join("archive");
        let fin = commit_output_dir(&stage, &target, true).expect("clean extracted tree commits");
        assert_eq!(fin, d.join("archive"));
        assert!(fin.join("a.txt").is_file());
        assert!(fin.join("sub/b.txt").is_file());
        assert!(!stage.exists(), "the staged dir is renamed into place");
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn commit_extracted_dir_rejects_escape_before_any_rename() {
        use std::os::unix::fs::symlink;
        let d = scratch("commit-extract-bad");
        let stage = d.join("extracted");
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("ok.txt"), b"ok").unwrap();
        // Resolves to a sibling of the extraction root, i.e. outside it.
        symlink("../zeidex-commit-escape-target", stage.join("evil")).unwrap();

        let target = d.join("archive");
        let err = commit_output_dir(&stage, &target, true).unwrap_err();
        assert!(matches!(err, Error::Failed { .. }), "{err:?}");
        assert!(stage.exists(), "an unsafe tree is left in staging for the caller to remove");
        assert!(stage.join("ok.txt").is_file(), "regular entries are untouched");
        assert!(!d.join("archive").exists(), "nothing is committed under the destination name");
        let committed: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("archive"))
            .collect();
        assert!(committed.is_empty(), "no archive* destination may appear: {committed:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn parallel_commits_get_distinct_names() {
        let d = scratch("race");
        let target = d.join("out.txt");
        let outs: Vec<PathBuf> = thread::scope(|s| {
            let jobs: Vec<_> = (0..8)
                .map(|i| {
                    let target = &target;
                    s.spawn(move || write_new(target, format!("{i}").as_bytes()).unwrap())
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        let mut names = outs.clone();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 8, "{outs:?}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn stale_staging_is_swept_and_fresh_staging_kept() {
        let d = scratch("sweep");
        let fresh = staging_path(&d, "");
        fs::create_dir(&fresh).unwrap();
        let old = staging_path(&d, "part");
        fs::write(&old, "partial").unwrap();
        let two_days_ago = std::time::SystemTime::now() - STALE_STAGING - std::time::Duration::from_secs(60);
        fs::File::options().write(true).open(&old).unwrap().set_modified(two_days_ago).unwrap();
        fs::write(d.join("keep.txt"), "user file").unwrap();

        sweep_stale_staging(&d);
        assert!(!old.exists(), "a crash leftover is removed");
        assert!(fresh.exists(), "a running job's staging stays");
        assert!(d.join("keep.txt").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sweep_leaves_foreign_prefix_names_and_planted_symlinks_alone() {
        let d = scratch("sweep-names");
        // Stale, but not one of our names: the user's own `.zeidex-` file stays.
        let foreign = d.join(".zeidex-notes");
        fs::write(&foreign, "mine").unwrap();
        // Stale and exactly our shape, but a symlink: never followed or deleted.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let victim = d.join("victim.txt");
            fs::write(&victim, "keep me").unwrap();
            let link = d.join(".zeidex-4242-7.part");
            symlink(&victim, &link).unwrap();
            sweep_stale_staging(&d);
            assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
            assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the planted link is left in place");
        }
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "mine");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn duplicates_never_follow_symlinks_inside_the_selection() {
        use std::os::unix::fs::symlink;
        let d = scratch("dup-links");
        let root = d.join("root");
        let outside = d.join("outside");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("a.txt"), "same-content").unwrap();
        fs::write(root.join("sub/c.txt"), "same-content").unwrap();
        fs::write(outside.join("b.txt"), "same-content").unwrap();
        // A cycle back to the selection root, a link out of the selection, a file link.
        symlink("..", root.join("sub/uplink")).unwrap();
        symlink("../outside", root.join("extlink")).unwrap();
        symlink("a.txt", root.join("filelink.txt")).unwrap();

        // Before the fix this reported 162 phantom copies through the cycle (and exit 0);
        // with move_dupes it would also have moved the outside file.
        let report = duplicates(std::slice::from_ref(&root), false).unwrap();
        assert!(report.contains("a.txt"), "{report}");
        assert!(report.contains("sub/c.txt"), "{report}");
        assert!(!report.contains("outside"), "files outside the selection are never scanned: {report}");
        assert!(!report.contains("uplink"), "the cycle is not traversed: {report}");
        assert!(!report.contains("filelink"), "link targets are not hashed as copies: {report}");
        assert!(report.contains("were not followed"), "{report}");

        let report = duplicates(std::slice::from_ref(&root), true).unwrap();
        assert!(outside.join("b.txt").exists(), "an outside file is never moved");
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "same-content");
        assert!(report.contains("Duplicates"), "{report}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn staging_creation_refuses_planted_symlinks() {
        use std::os::unix::fs::symlink;
        let d = scratch("staging-plant");
        let victim = d.join("victim.txt");
        fs::write(&victim, "precious").unwrap();

        // Plant symlinks at the next staging file names; write_new must not write through.
        let probe = staging_path(&d, "part");
        let base: usize = probe
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(STAGING_PREFIX)
            .split(['-', '.'])
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        for k in 1..=300usize {
            let planted = d.join(format!("{STAGING_PREFIX}{}-{}", std::process::id(), base + k));
            // staging names carry the counter then the dot-ext; rebuild exactly:
            let planted = planted.with_extension("part");
            let _ = symlink(&victim, &planted);
        }
        let out = write_new(&d.join("result.txt"), b"payload").unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"payload");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "precious", "the symlink target was never written through");

        // Same for the staging directory a job writes its scratch tree into.
        let probe = staging_path(&d, "");
        let base: usize = probe
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(STAGING_PREFIX)
            .split('-')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let victim_dir = d.join("victim-dir");
        fs::create_dir(&victim_dir).unwrap();
        for k in 1..=300usize {
            let planted = d.join(format!("{STAGING_PREFIX}{}-{}", std::process::id(), base + k));
            let _ = symlink(&victim_dir, &planted);
        }
        let tmp = create_staging_dir(&d).unwrap();
        assert!(!fs::symlink_metadata(&tmp).unwrap().file_type().is_symlink(), "a real directory was created");
        assert!(fs::read_dir(&victim_dir).unwrap().next().is_none(), "nothing was written through the planted link");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn committing_a_directory_never_replaces_the_occupant() {
        let d = scratch("commit-dir");
        let staged = d.join("staged-out");
        fs::create_dir_all(staged.join("inner")).unwrap();
        fs::write(staged.join("inner/data.txt"), "payload").unwrap();
        // A rival empty directory holds the target name, a rival file the next one.
        let target = d.join("result");
        fs::create_dir(&target).unwrap();
        fs::write(d.join("result 2"), "rival").unwrap();

        let fin = commit_dir_no_replace(&staged, &target).unwrap();
        assert_eq!(fin, d.join("result 3"));
        assert_eq!(fs::read_to_string(fin.join("inner/data.txt")).unwrap(), "payload");
        assert!(target.is_dir() && fs::read_dir(&target).unwrap().next().is_none(), "the rival empty folder survives");
        assert_eq!(fs::read_to_string(d.join("result 2")).unwrap(), "rival");

        // move_no_replace on a directory with the destination taken fails cleanly too.
        let dir2 = d.join("another");
        fs::create_dir(&dir2).unwrap();
        assert_eq!(move_no_replace(&dir2, &target).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert!(dir2.is_dir(), "the source directory is untouched");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn ffprobe_output() {
        let m = parse_ffprobe("codec_type=video\nwidth=640\nheight=360\navg_frame_rate=30000/1001\ncodec_type=audio\nwidth=N/A\nduration=12.5\n");
        assert!(m.has_video && m.has_audio && m.duration == 12.5);
        assert_eq!((m.width, m.height), (640, 360));
        assert!((m.fps - 29.97).abs() < 0.01);
        assert!(!parse_ffprobe("duration=N/A").has_audio);
        assert!(parse_ffprobe("codec_type=video\ncodec_type=subtitle\n").has_subs);
        assert!(!m.has_subs);
    }

    /// End to end without engines: subtitle conversion is built in.
    #[test]
    fn an_empty_folder_is_an_error_not_a_silent_success() {
        let d = scratch("empty-dir");
        let r = run(&Op::Convert { to: "jpg".into(), quality: None }, std::slice::from_ref(&d), |_| {});
        assert_eq!(r.len(), 1);
        assert!(r[0].as_ref().unwrap_err().to_string().contains("no files found"), "got {:?}", r);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn subtitle_job_writes_beside_original_and_cleans_up() {
        let d = scratch("sub");
        let src = d.join("talk.srt");
        fs::write(&src, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
        fs::write(d.join("talk.vtt"), "taken").unwrap();
        let mut events = Vec::new();
        let r = run(&Op::Convert { to: "vtt".into(), quality: None }, std::slice::from_ref(&src), |e| {
            events.push(format!("{e:?}"))
        });
        assert!(events.iter().all(|e| e.contains("index: 0")));
        let out = r[0].as_ref().unwrap();
        assert_eq!(out, &d.join("talk 2.vtt"));
        assert!(fs::read_to_string(out).unwrap().starts_with("WEBVTT"));
        assert!(fs::read_to_string(&src).unwrap().contains("00:00:01,000"), "original untouched");
        let leftovers: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".zeidex"))
            .collect();
        assert!(leftovers.is_empty());
        assert!(events.first().unwrap().starts_with("Start") && events.last().unwrap().starts_with("Done"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_without_cues_fails_instead_of_writing_an_empty_subtitle() {
        let d = scratch("sub-empty");
        let src = d.join("notes.srt");
        fs::write(&src, "this is not a subtitle\n").unwrap();
        let r = run(&Op::Convert { to: "vtt".into(), quality: None }, std::slice::from_ref(&src), |_| {});
        assert!(r[0].is_err(), "a text file renamed to .srt must not become an empty subtitle");
        assert!(r[0].as_ref().unwrap_err().to_string().contains("no subtitle cues"));
        assert!(!d.join("notes.vtt").exists());
        let leftovers = fs::read_dir(&d).unwrap().flatten().count();
        assert_eq!(leftovers, 1, "only the source remains");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn parallel_batch_recipe_checksum_rename() {
        let d = scratch("batch");
        let files: Vec<PathBuf> = (0..6).map(|i| d.join(format!("s{i}.srt"))).collect();
        for f in &files {
            fs::write(f, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
        }
        let seen = Mutex::new(Vec::new());
        let r = run_with(&Op::Convert { to: "vtt".into(), quality: None }, &files, 3, |e| {
            if let Event::Done { index, .. } = e {
                seen.lock().unwrap().push(index);
            }
        });
        assert!(r.iter().all(|x| x.is_ok()));
        assert_eq!(r[4].as_ref().unwrap(), &d.join("s4.vtt"), "results keep input order");
        let mut idx = seen.into_inner().unwrap();
        idx.sort();
        assert_eq!(idx, vec![0, 1, 2, 3, 4, 5]);

        // recipe: shift then convert, name built on the original stem
        let recipe = crate::ops::parse_recipe("shift-subs seconds=2 | convert to=vtt").unwrap();
        let out = run(&Op::Recipe(recipe), &files[..1], |_| {}).remove(0).unwrap();
        assert_eq!(out, d.join("s0 2.vtt"));
        assert!(fs::read_to_string(&out).unwrap().contains("00:00:03.000 --> 00:00:04.000"));

        let sum = run(&Op::Checksum, &files[..1], |_| {}).remove(0).unwrap();
        let text = fs::read_to_string(&sum).unwrap();
        assert!(text.ends_with("  s0.srt\n") && text.len() == 64 + 2 + 6 + 1);

        let pairs = rename(&Op::Rename { pattern: "clip-{n:2}".into(), start: 1 }, &files[..2]).unwrap();
        assert_eq!(pairs[1].1, d.join("clip-02.srt"));
        assert!(d.join("clip-01.srt").exists() && !files[0].exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn smallest_under_skips_failing_candidates() {
        let d = scratch("smallest");
        let good = d.join("good.txt");
        let dst = d.join("dst.txt");
        let step = Step::SmallestUnder {
            target: 1,
            candidates: vec![
                (vec![Step::Copy { src: d.join("missing"), dst: d.join("x") }], d.join("x")),
                (vec![Step::WriteFile { path: good.clone(), contents: "ok".into() }], good.clone()),
            ],
            dst: dst.clone(),
        };
        exec(&step, &mut |_| {}).unwrap();
        assert_eq!(fs::read_to_string(&dst).unwrap(), "ok");
        let all_bad = Step::SmallestUnder {
            target: 1,
            candidates: vec![(vec![Step::Copy { src: d.join("missing"), dst: d.join("y") }], d.join("y"))],
            dst: d.join("z"),
        };
        assert!(exec(&all_bad, &mut |_| {}).is_err(), "real error surfaces when nothing works");
        fs::create_dir_all(d.join("my.trip pages")).unwrap();
        assert_eq!(unique_dir(&d.join("my.trip pages")), d.join("my.trip pages 2"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn duplicate_groups() {
        let d = scratch("dupes");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("a.txt"), "same").unwrap();
        fs::write(d.join("sub/b.txt"), "same").unwrap();
        fs::write(d.join("c.txt"), "diff").unwrap();
        fs::write(d.join("d.txt"), "same").unwrap();
        let report = duplicates(std::slice::from_ref(&d), true).unwrap();
        assert!(report.contains("3 copies, 4 bytes each") && report.contains("8 bytes in extra copies"), "{report}");
        assert!(
            d.join("a.txt").exists() && d.join("Duplicates/d.txt").exists() && d.join("sub/Duplicates/b.txt").exists()
        );
        assert_eq!(
            duplicates(std::slice::from_ref(&d), false).unwrap(),
            "no duplicates found\n",
            "Duplicates folders skipped"
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn missing_input_fails_cleanly() {
        let r = run(&Op::Convert { to: "vtt".into(), quality: None }, &[PathBuf::from("/nope/x.srt")], |_| {});
        assert!(r[0].is_err());
    }

    #[test]
    fn tesseract_args_insert_tessdata_dir_with_spaces_before_config() {
        let args = vec![
            OsString::from("input.png"),
            OsString::from("ocr"),
            OsString::from("-l"),
            OsString::from("ara+eng"),
            OsString::from("pdf"),
        ];
        let dir = Path::new(r"C:\Users\ace\AppData\Local\Zeidex Convert\engines\ocr\Library\share\tessdata");
        let got = append_tessdata_dir(&args, dir);
        let strs: Vec<_> = got.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(
            strs,
            vec![
                "input.png",
                "ocr",
                "--tessdata-dir",
                r"C:\Users\ace\AppData\Local\Zeidex Convert\engines\ocr\Library\share\tessdata",
                "-l",
                "ara+eng",
                "pdf",
            ]
        );
        // Does not duplicate if already specified.
        assert_eq!(append_tessdata_dir(&got, dir), got);
    }
}
