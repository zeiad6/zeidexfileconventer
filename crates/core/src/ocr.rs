//! Zeidex OCR engine: page-by-page recognition with text-layer reuse and orientation repair.
//!
//! A PDF is rarely uniform: one page is a born-digital invoice, the next is a phone photo of a
//! stamped form lying on its side. This engine treats every page on its own. It reuses a page's
//! own text layer when that layer can be trusted, and rasterises and recognises the rest, keeping
//! each page's outcome — including a failure — separate so one unreadable page cannot sink a
//! document.
//!
//! Why the text layer is not always trusted: PDF has no bidi. A shaping engine writes an Arabic
//! line in visual order, so extracting it hands back the words reversed ("الرحيم الرحمن الله بسم"
//! for "بسم الله الرحمن الرحيم"). Measured with Ghostscript's `txtwrite` on a Tesseract-produced
//! Arabic PDF. Recognising the raster keeps the logical order, so `TextLayer::Auto` only reuses a
//! layer that reads left to right.

use crate::runner;
use crate::tools::Tool;
use crate::{Error, Result};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;

pub const DEFAULT_DPI: u32 = 300;
const MIN_DPI: u32 = 72;
const MAX_DPI: u32 = 600;
/// A page whose text layer carries at least this many letters/digits in this many words is
/// born-digital. Scanned pages normally carry no layer at all, so the bar can stay low.
const TEXT_LAYER_MIN_CHARS: usize = 20;
const TEXT_LAYER_MIN_WORDS: usize = 4;
/// Above this share of right-to-left letters a text layer is treated as visual-order and the
/// page is recognised instead.
const RTL_TRUST_MAX: f32 = 0.05;
/// Tesseract's OSD confidence is a rough 0–20 score; below this the answer is a guess.
const OSD_MIN_CONFIDENCE: f32 = 2.0;
/// Mean word confidence under which a page is retried at another rotation.
const RETRY_BELOW: f32 = 55.0;
/// Pages recognised at once. Capped so a many-core box does not start a Tesseract per core.
const MAX_PARALLEL_PAGES: usize = 4;
/// Page PDFs merged per Ghostscript call, to stay well under the Windows command-line limit.
const PDF_MERGE_BATCH: usize = 64;

/// How a page's existing text layer is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextLayer {
    /// Reuse a layer only when it reads left to right. See the module note.
    Auto,
    /// Reuse any layer that passes the length test, even a right-to-left one.
    Always,
    /// Ignore layers and recognise every page.
    Never,
}

impl TextLayer {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Self::Auto),
            "always" | "prefer" | "on" => Some(Self::Always),
            "never" | "off" => Some(Self::Never),
            _ => None,
        }
    }
}

/// How pages are rotated before recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    /// Ask Tesseract's OSD, and fall back to the most confident of the four angles.
    Auto,
    /// Rotate every page clockwise by this many degrees (0, 90, 180 or 270).
    Fixed(i32),
}

impl Rotation {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        if s.is_empty() || s == "auto" {
            return Some(Self::Auto);
        }
        s.parse::<i32>().ok().map(|d| Self::Fixed(snap_degrees(d)))
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub lang: String,
    /// `txt`, `md`, `json` or `pdf` (searchable).
    pub to: String,
    pub dpi: u32,
    /// Inclusive 1-based page window; the end is open when `None`.
    pub range: Option<(usize, Option<usize>)>,
    pub text_layer: TextLayer,
    pub rotation: Rotation,
    /// The input is a PDF; an image is a one-page document.
    pub is_pdf: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Read from the page's own text layer, not recognised.
    TextLayer,
    /// Rasterised and recognised.
    Ocr,
}

/// One recognised or reconstructed line with its source-image bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// 1-based reading order across the page.
    pub order: usize,
    pub text: String,
    /// Mean word confidence for the line, 0–100.
    pub confidence: f32,
    /// Bounding box in source-image pixels.
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct Page {
    pub number: usize,
    pub source: Source,
    /// Clockwise degrees applied before recognition (0 for a text-layer page).
    pub rotation: i32,
    /// Mean word confidence, 0–100; 0 for a text-layer page.
    pub confidence: f32,
    pub text: String,
    /// Recognised lines with coordinates and reading order (empty for text-layer pages).
    pub lines: Vec<TextLine>,
    /// OCR engine that produced this page, or `pdf-text-layer` when reused.
    pub engine: &'static str,
    /// Requested OCR language string (empty for a text-layer page).
    pub lang: String,
    /// Page PDF, present when the requested output is searchable PDF.
    pub pdf: Option<PathBuf>,
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub pages: usize,
    pub from_text_layer: usize,
    pub recognised: usize,
    pub failed: Vec<(usize, String)>,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} page(s): {} read from text layers, {} recognised",
            self.pages, self.from_text_layer, self.recognised
        );
        if !self.failed.is_empty() {
            let list: Vec<String> = self.failed.iter().map(|(p, e)| format!("page {p}: {e}")).collect();
            s.push_str(&format!(", {} failed ({})", self.failed.len(), list.join("; ")));
        }
        s
    }
}

// ---------------------------------------------------------------- pure helpers

/// `90`, `-90`, `450` → `90`, `270`, `90`. Anything not a right angle snaps to the nearest.
pub fn snap_degrees(deg: i32) -> i32 {
    let d = deg.rem_euclid(360);
    match d {
        0..=44 => 0,
        45..=134 => 90,
        135..=224 => 180,
        _ => 270,
    }
}

/// True when a page's text layer holds enough real text to stand in for recognition.
pub fn has_text_layer(text: &str) -> bool {
    let chars = text.chars().filter(|c| c.is_alphanumeric()).count();
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    chars >= TEXT_LAYER_MIN_CHARS && words >= TEXT_LAYER_MIN_WORDS
}

/// Share of letters that are right-to-left (Arabic, Hebrew and their presentation forms).
pub fn rtl_share(text: &str) -> f32 {
    let (mut rtl, mut ltr) = (0u32, 0u32);
    for c in text.chars() {
        let u = c as u32;
        let is_rtl = (0x0590..=0x08FF).contains(&u) || (0xFB1D..=0xFDFF).contains(&u) || (0xFE70..=0xFEFF).contains(&u);
        if is_rtl {
            rtl += 1;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    let total = rtl + ltr;
    if total == 0 {
        0.0
    } else {
        rtl as f32 / total as f32
    }
}

/// A text layer is worth reusing only when it is long enough and reads left to right.
pub fn text_layer_is_trustworthy(text: &str) -> bool {
    has_text_layer(text) && rtl_share(text) < RTL_TRUST_MAX
}

/// Whether a page's existing text layer should be reused under `mode`.
///
/// `Always` relaxes the direction rule, not the length rule: an empty layer holds nothing to
/// reuse, and copying it would turn a scanned page into a blank one.
pub fn reuse_layer(text: &str, mode: TextLayer) -> bool {
    match mode {
        TextLayer::Never => false,
        TextLayer::Always => has_text_layer(text),
        TextLayer::Auto => text_layer_is_trustworthy(text),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Osd {
    pub rotate: i32,
    pub confidence: f32,
    pub script: String,
}

/// Reads Tesseract's `--psm 0` report. Returns `None` when OSD skipped the page
/// ("Too few characters. Skipping this page").
pub fn parse_osd(text: &str) -> Option<Osd> {
    let mut rotate = None;
    let mut confidence = 0.0;
    let mut script = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("Rotate:") {
            rotate = v.trim().parse::<i32>().ok();
        } else if let Some(v) = line.strip_prefix("Orientation confidence:") {
            confidence = v.trim().parse::<f32>().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("Script:") {
            script = v.trim().to_string();
        }
    }
    rotate.map(|rotate| Osd { rotate: snap_degrees(rotate), confidence, script })
}

/// Mean confidence of the word rows in a Tesseract TSV report.
pub fn mean_confidence(tsv: &str) -> Option<f32> {
    let mut sum = 0.0;
    let mut n = 0u32;
    for line in tsv.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 12 || f[0] != "5" {
            continue;
        }
        if let Ok(c) = f[10].parse::<f32>() {
            if c >= 0.0 {
                sum += c;
                n += 1;
            }
        }
    }
    if n > 0 {
        Some(sum / n as f32)
    } else {
        None
    }
}

/// Parses Tesseract TSV word rows into ordered lines with bounding boxes.
///
/// Tesseract emits one row per token. Grouping by `(page, block, paragraph, line)` keeps its
/// reading order while preserving the per-line box and mean confidence the UI and structured
/// export need. Rows with no text or non-word levels are ignored; Arabic is not reordered.
pub fn parse_tsv_lines(tsv: &str) -> Vec<TextLine> {
    struct Acc {
        key: (u32, u32, u32, u32),
        text: String,
        sum_conf: f32,
        /// Words with a usable confidence; Tesseract writes `-1` for tokens it did not score.
        scored_words: u32,
        left: u32,
        top: u32,
        right: u32,
        bottom: u32,
    }

    let mut acc: Vec<Acc> = Vec::new();
    for raw in tsv.lines().skip(1) {
        let line = raw.trim_end_matches('\r');
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 12 || f[0] != "5" {
            continue;
        }
        let word = f[11..].join("\t");
        let word = word.trim();
        if word.is_empty() {
            continue;
        }
        let (Ok(page), Ok(block), Ok(par), Ok(line_no)) =
            (f[1].parse::<u32>(), f[2].parse::<u32>(), f[3].parse::<u32>(), f[4].parse::<u32>())
        else {
            continue;
        };
        let (Ok(left), Ok(top), Ok(width), Ok(height)) =
            (f[6].parse::<u32>(), f[7].parse::<u32>(), f[8].parse::<u32>(), f[9].parse::<u32>())
        else {
            continue;
        };
        // Match `mean_confidence`: an unscored token still contributes its text and box, but not
        // a zero to the line's confidence average.
        let conf = f[10].parse::<f32>().ok().filter(|c| c.is_finite() && *c >= 0.0);
        let key = (page, block, par, line_no);
        let right = left.saturating_add(width);
        let bottom = top.saturating_add(height);
        if let Some(a) = acc.iter_mut().find(|a| a.key == key) {
            if !a.text.is_empty() {
                a.text.push(' ');
            }
            a.text.push_str(word);
            if let Some(c) = conf {
                a.sum_conf += c;
                a.scored_words += 1;
            }
            a.left = a.left.min(left);
            a.top = a.top.min(top);
            a.right = a.right.max(right);
            a.bottom = a.bottom.max(bottom);
        } else {
            acc.push(Acc {
                key,
                text: word.to_string(),
                sum_conf: conf.unwrap_or(0.0),
                scored_words: u32::from(conf.is_some()),
                left,
                top,
                right,
                bottom,
            });
        }
    }

    acc.into_iter()
        .enumerate()
        .map(|(i, a)| TextLine {
            order: i + 1,
            text: a.text,
            confidence: if a.scored_words == 0 { 0.0 } else { a.sum_conf / a.scored_words as f32 },
            left: a.left,
            top: a.top,
            width: a.right.saturating_sub(a.left),
            height: a.bottom.saturating_sub(a.top),
        })
        .collect()
}

/// Conservative clean-up: whitespace and control characters only. Letters, harakat, tatweel,
/// Arabic-Indic digits and directional marks are left exactly as the engine produced them —
/// reversing or normalising them by hand is how Arabic text gets corrupted.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank_run = 0usize;
    for line in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let mut cleaned = String::with_capacity(line.len());
        let mut space_run = 0usize;
        for c in line.chars() {
            match c {
                '\t' => {
                    space_run = 0;
                    cleaned.push('\t');
                }
                c if c.is_whitespace() => space_run += 1,
                c if (c as u32) < 0x20 || c == '\u{feff}' || c == '\u{200b}' => {}
                c => {
                    if space_run > 0 {
                        cleaned.push(' ');
                        space_run = 0;
                    }
                    cleaned.push(c);
                }
            }
        }
        if cleaned.trim().is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
            out.push('\n');
        } else {
            blank_run = 0;
            out.push_str(cleaned.trim_end());
            out.push('\n');
        }
    }
    out.trim_matches('\n').trim_end().to_string()
}

/// Joins pages with a form feed, the conventional page separator for extracted text.
pub fn assemble(pages: &[Page]) -> String {
    let mut out = String::new();
    for (i, p) in pages.iter().enumerate() {
        if i > 0 {
            out.push('\n');
            out.push('\u{0c}');
            out.push('\n');
        }
        out.push_str(p.text.trim_end());
        out.push('\n');
    }
    out
}

/// Markdown with one heading per page, so a reader keeps the page boundaries.
pub fn assemble_markdown(pages: &[Page]) -> String {
    let mut out = String::new();
    for p in pages {
        out.push_str(&format!("## Page {}\n\n", p.number));
        if !p.text.trim().is_empty() {
            out.push_str(p.text.trim_end());
            out.push_str("\n\n");
        }
    }
    out.trim_end().to_string() + "\n"
}

fn json_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

/// Machine-readable result: one object per page, failures included.
pub fn assemble_json(pages: &[Page], report: &Report) -> String {
    let mut out = String::from("{\n  \"pages\": [\n");
    for (i, p) in pages.iter().enumerate() {
        let source = match p.source {
            Source::TextLayer => "text_layer",
            Source::Ocr => "ocr",
        };
        let mut lines = String::new();
        for (j, line) in p.lines.iter().enumerate() {
            if j > 0 {
                lines.push(',');
            }
            lines.push_str(&format!(
                "{{\"order\": {}, \"text\": \"{}\", \"confidence\": {:.1}, \"bbox\": {{\"x\": {}, \"y\": {}, \"w\": {}, \"h\": {}}}}}",
                line.order,
                json_escape(&line.text),
                line.confidence,
                line.left,
                line.top,
                line.width,
                line.height
            ));
        }
        out.push_str(&format!(
            "    {{\"page\": {}, \"source\": \"{}\", \"engine\": \"{}\", \"lang\": \"{}\", \"rotation\": {}, \"confidence\": {:.1}, \"text\": \"{}\", \"lines\": [{}]}}{}\n",
            p.number,
            source,
            json_escape(p.engine),
            json_escape(&p.lang),
            p.rotation,
            p.confidence,
            json_escape(&p.text),
            lines,
            if i + 1 == pages.len() { "" } else { "," }
        ));
    }
    out.push_str("  ],\n  \"failed\": [\n");
    for (i, (page, error)) in report.failed.iter().enumerate() {
        out.push_str(&format!(
            "    {{\"page\": {}, \"error\": \"{}\"}}{}\n",
            page,
            json_escape(error),
            if i + 1 == report.failed.len() { "" } else { "," }
        ));
    }
    out.push_str("  ]\n}\n");
    out
}

/// `1-5`, `3`, `2-`, empty. `None` means the whole document.
pub fn parse_range(s: &str) -> Option<(usize, Option<usize>)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    match s.split_once('-') {
        None => {
            let n = s.parse::<usize>().ok()?;
            (n > 0).then_some((n, Some(n)))
        }
        Some((a, b)) => {
            let start = if a.trim().is_empty() { 1 } else { a.trim().parse().ok()? };
            let end = if b.trim().is_empty() { None } else { Some(b.trim().parse().ok()?) };
            if start == 0 || end.is_some_and(|e| e < start) {
                return None;
            }
            Some((start, end))
        }
    }
}

// ---------------------------------------------------------------- engine calls

fn prefixed(prefix: &str, p: &Path) -> OsString {
    let mut s = OsString::from(prefix);
    s.push(p.as_os_str());
    s
}

fn engine(tool: Tool, args: &[OsString]) -> Result<Vec<u8>> {
    let (bin, args) = runner::engine_args(tool, args)?;
    let out = runner::command(&bin)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::Failed { tool: tool.label().into(), detail: e.to_string() })?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let detail = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("the engine gave no diagnostic")
        .trim()
        .to_string();
    Err(Error::Failed { tool: tool.label().into(), detail })
}

fn gs_text_pages(src: &Path, dir: &Path) -> Result<usize> {
    fs::create_dir_all(dir)?;
    let args = vec![
        "-q".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        "-sDEVICE=txtwrite".into(),
        prefixed("-sOutputFile=", &dir.join("text-%04d.txt")),
        src.as_os_str().to_owned(),
    ];
    engine(Tool::Ghostscript, &args)?;
    let mut max = 0;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(n) = name.strip_prefix("text-").and_then(|r| r.strip_suffix(".txt")).and_then(|d| d.parse().ok()) {
            max = usize::max(max, n);
        }
    }
    Ok(max)
}

/// Rasterises every page in one pass. Used only when the text probe itself fails, so a
/// document that cannot be read for text can still be recognised.
fn gs_render_all(src: &Path, dir: &Path, dpi: u32) -> Result<usize> {
    fs::create_dir_all(dir)?;
    let args = vec![
        "-q".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        "-sDEVICE=pnggray".into(),
        format!("-r{dpi}").into(),
        prefixed("-sOutputFile=", &dir.join("page-%04d.png")),
        src.as_os_str().to_owned(),
    ];
    engine(Tool::Ghostscript, &args)?;
    let mut max = 0;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(n) = name.strip_prefix("page-").and_then(|r| r.strip_suffix(".png")).and_then(|d| d.parse().ok()) {
            max = usize::max(max, n);
        }
    }
    Ok(max)
}

fn gs_render_page(src: &Path, page: usize, dpi: u32, out: &Path) -> Result<()> {
    let args = vec![
        "-q".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        "-sDEVICE=pnggray".into(),
        format!("-r{dpi}").into(),
        format!("-dFirstPage={page}").into(),
        format!("-dLastPage={page}").into(),
        prefixed("-sOutputFile=", out),
        src.as_os_str().to_owned(),
    ];
    engine(Tool::Ghostscript, &args)?;
    if out.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        Ok(())
    } else {
        Err(Error::Failed { tool: "Ghostscript".into(), detail: format!("page {page} produced no image") })
    }
}

/// Keeps one page of a PDF as its own PDF, text layer intact.
fn gs_page_pdf(src: &Path, page: usize, out: &Path) -> Result<()> {
    let args = vec![
        "-q".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        "-sDEVICE=pdfwrite".into(),
        format!("-dFirstPage={page}").into(),
        format!("-dLastPage={page}").into(),
        prefixed("-sOutputFile=", out),
        src.as_os_str().to_owned(),
    ];
    engine(Tool::Ghostscript, &args)?;
    Ok(())
}

fn detect_rotation(img: &Path) -> Option<Osd> {
    let args = vec![img.as_os_str().to_owned(), "-".into(), "--psm".into(), "0".into()];
    let out = engine(Tool::Tesseract, &args).ok()?;
    parse_osd(&String::from_utf8_lossy(&out))
}

fn rotate_image(img: &Path, degrees: i32, out: &Path) -> Result<()> {
    let filter = match snap_degrees(degrees) {
        90 => "transpose=1",
        180 => "hflip,vflip",
        270 => "transpose=2",
        _ => return fs::copy(img, out).map(|_| ()).map_err(Error::Io),
    };
    let args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        img.as_os_str().to_owned(),
        "-vf".into(),
        filter.into(),
        "-frames:v".into(),
        "1".into(),
        out.as_os_str().to_owned(),
    ];
    engine(Tool::Ffmpeg, &args)?;
    Ok(())
}

/// One recognition pass. Asking for `txt` and `tsv` together costs one run and yields both the
/// text Tesseract lays out and the per-word confidence/boxes.
fn recognise(img: &Path, lang: &str, base: &Path, want_pdf: bool) -> Result<(String, f32, Vec<TextLine>)> {
    let mut args: Vec<OsString> = vec![
        img.as_os_str().to_owned(),
        base.as_os_str().to_owned(),
        "-l".into(),
        lang.into(),
        "--psm".into(),
        "3".into(),
        "tsv".into(),
        "txt".into(),
    ];
    if want_pdf {
        args.push("pdf".into());
    }
    engine(Tool::Tesseract, &args)?;
    let text = fs::read_to_string(base.with_extension("txt")).unwrap_or_default();
    let tsv = fs::read_to_string(base.with_extension("tsv")).unwrap_or_default();
    let lines = parse_tsv_lines(&tsv);
    Ok((text, mean_confidence(&tsv).unwrap_or(0.0), lines))
}

struct Job<'a> {
    src: &'a Path,
    dpi: u32,
    lang: &'a str,
    rotation: Rotation,
    img_dir: &'a Path,
    page_dir: &'a Path,
    want_pdf: bool,
    is_pdf: bool,
    /// Images already produced by the fallback pass, keyed by page.
    pre_rendered: bool,
}

fn recognise_page(job: &Job, page: usize) -> Result<Page> {
    let img = if job.is_pdf {
        let p = job.img_dir.join(format!("page-{page:04}.png"));
        if !(job.pre_rendered && p.exists()) {
            gs_render_page(job.src, page, job.dpi, &p)?;
        }
        p
    } else {
        // An image is already the page; there is nothing to rasterise.
        job.src.to_path_buf()
    };

    let mut rotation = match job.rotation {
        Rotation::Fixed(d) => snap_degrees(d),
        Rotation::Auto => {
            detect_rotation(&img).filter(|osd| osd.confidence >= OSD_MIN_CONFIDENCE).map(|osd| osd.rotate).unwrap_or(0)
        }
    };
    let mut upright = img.clone();
    if rotation != 0 {
        upright = job.img_dir.join(format!("page-{page:04}-r{rotation}.png"));
        rotate_image(&img, rotation, &upright)?;
    }

    let base = job.page_dir.join(format!("page-{page:04}"));
    let (mut text, mut confidence, mut lines) = recognise(&upright, job.lang, &base, job.want_pdf)?;

    // OSD cannot read a sparse page ("Too few characters"), and a page photographed sideways
    // often has little text. When the first pass is unsure, let the four angles vote.
    if job.rotation == Rotation::Auto && rotation == 0 && confidence < RETRY_BELOW {
        for degrees in [90, 180, 270] {
            let candidate = job.img_dir.join(format!("page-{page:04}-r{degrees}.png"));
            if rotate_image(&img, degrees, &candidate).is_err() {
                continue;
            }
            let trial_base = job.page_dir.join(format!("page-{page:04}-try{degrees}"));
            if let Ok((trial_text, trial_conf, trial_lines)) = recognise(&candidate, job.lang, &trial_base, false) {
                if trial_conf > confidence {
                    text = trial_text;
                    confidence = trial_conf;
                    lines = trial_lines;
                    rotation = degrees;
                    if job.want_pdf {
                        // The chosen angle must be the one written into the page PDF.
                        let _ = recognise(&candidate, job.lang, &base, true);
                    }
                }
            }
        }
    }

    Ok(Page {
        number: page,
        source: Source::Ocr,
        rotation,
        confidence,
        text: normalize(&text),
        lines,
        engine: "tesseract",
        lang: job.lang.to_string(),
        pdf: job.want_pdf.then(|| base.with_extension("pdf")),
    })
}

fn merge_pdfs(parts: &[PathBuf], out: &Path, work: &Path) -> Result<()> {
    if parts.is_empty() {
        return Err(Error::Unsupported("no page could be rendered into a PDF".into()));
    }
    let mut current: Vec<PathBuf> = parts.to_vec();
    let mut round = 0;
    while current.len() > PDF_MERGE_BATCH {
        let mut next = Vec::new();
        for (i, batch) in current.chunks(PDF_MERGE_BATCH).enumerate() {
            if batch.len() == 1 {
                next.push(batch[0].clone());
                continue;
            }
            let merged = work.join(format!("merge-{round}-{i}.pdf"));
            let mut args: Vec<OsString> = vec![
                "-q".into(),
                "-dNOPAUSE".into(),
                "-dBATCH".into(),
                "-dSAFER".into(),
                "-sDEVICE=pdfwrite".into(),
                prefixed("-sOutputFile=", &merged),
            ];
            args.extend(batch.iter().map(|p| p.as_os_str().to_owned()));
            engine(Tool::Ghostscript, &args)?;
            next.push(merged);
        }
        current = next;
        round += 1;
    }
    let mut args: Vec<OsString> = vec![
        "-q".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dSAFER".into(),
        "-sDEVICE=pdfwrite".into(),
        prefixed("-sOutputFile=", out),
    ];
    args.extend(current.iter().map(|p| p.as_os_str().to_owned()));
    engine(Tool::Ghostscript, &args).map(|_| ())
}

// ---------------------------------------------------------------- document

pub fn run_document(
    src: &Path,
    out: &Path,
    work: &Path,
    cfg: &Config,
    progress: &mut dyn FnMut(f32),
) -> Result<Report> {
    let dpi = cfg.dpi.clamp(MIN_DPI, MAX_DPI);
    let text_dir = work.join("text");
    let img_dir = work.join("img");
    let page_dir = work.join("pages");
    fs::create_dir_all(&text_dir)?;
    fs::create_dir_all(&img_dir)?;
    fs::create_dir_all(&page_dir)?;

    // 1. Probe the document once for its real page count and any existing text layers.
    let mut pre_rendered = false;
    let (count, texts) = if cfg.is_pdf {
        match gs_text_pages(src, &text_dir) {
            Ok(n) if n > 0 => {
                let texts = (1..=n)
                    .map(|p| fs::read_to_string(text_dir.join(format!("text-{p:04}.txt"))).unwrap_or_default())
                    .collect::<Vec<_>>();
                (n, texts)
            }
            // Ghostscript can read a page's pictures but not its text (odd fonts, damaged
            // tables). Rasterise once and recognise every page instead of giving up.
            _ => {
                let n = gs_render_all(src, &img_dir, dpi)?;
                pre_rendered = true;
                (n, vec![String::new(); n])
            }
        }
    } else {
        (1, vec![String::new()])
    };
    if count == 0 {
        return Err(Error::Unsupported("the document has no pages".into()));
    }

    // 2. Decide which pages to process, and which need recognition.
    let (first, last) = match cfg.range {
        // A start past the end is a mistake worth reporting: clamping it would quietly read a
        // page the user did not ask for. An end past the last page is clamped instead, because
        // "2-" and "2-99" on a three-page file both mean "from page two to the end".
        Some((start, end)) => {
            if start < 1 || start > count || end.is_some_and(|e| e < start) {
                let shown = match end {
                    Some(e) => format!("{start}-{e}"),
                    None => format!("{start}-"),
                };
                return Err(Error::Unsupported(format!("page range {shown} is outside 1-{count}")));
            }
            (start, end.unwrap_or(count).min(count))
        }
        None => (1, count),
    };
    let total = last - first + 1;

    let mut pages: Vec<Option<Page>> = vec![None; total];
    let mut pending: Vec<usize> = Vec::new();
    for page in first..=last {
        let layer = &texts[page - 1];
        let reusable = cfg.is_pdf && reuse_layer(layer, cfg.text_layer);
        if reusable {
            let pdf = if cfg.to == "pdf" {
                let p = page_dir.join(format!("page-{page:04}.pdf"));
                match gs_page_pdf(src, page, &p) {
                    Ok(()) => Some(p),
                    // A page that cannot be copied as a PDF is recognised instead of dropped.
                    Err(_) => {
                        pending.push(page);
                        continue;
                    }
                }
            } else {
                None
            };
            pages[page - first] = Some(Page {
                number: page,
                source: Source::TextLayer,
                rotation: 0,
                confidence: 0.0,
                text: normalize(layer),
                lines: Vec::new(),
                engine: "pdf-text-layer",
                lang: String::new(),
                pdf,
            });
        } else {
            pending.push(page);
        }
    }

    // 3. Recognise the rest, a bounded number of pages at a time.
    let job = Job {
        src,
        dpi,
        lang: &cfg.lang,
        rotation: cfg.rotation,
        img_dir: &img_dir,
        page_dir: &page_dir,
        want_pdf: cfg.to == "pdf",
        is_pdf: cfg.is_pdf,
        pre_rendered,
    };
    let workers = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_PARALLEL_PAGES)
        .min(pending.len().max(1));

    let mut report = Report { pages: total, ..Report::default() };
    let mut done = 0usize;
    let job_ref = &job;
    for chunk in pending.chunks(workers) {
        let results: Vec<(usize, Result<Page>)> = thread::scope(|scope| {
            let handles: Vec<_> =
                chunk.iter().map(|&page| scope.spawn(move || (page, recognise_page(job_ref, page)))).collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join().unwrap_or_else(|_| {
                        (0, Err(Error::Failed { tool: "OCR".into(), detail: "the page worker panicked".into() }))
                    })
                })
                .collect()
        });
        for (page, result) in results {
            match result {
                Ok(p) => {
                    let slot = p.number - first;
                    report.recognised += 1;
                    pages[slot] = Some(p);
                }
                Err(e) => {
                    let page = if page == 0 { first + done } else { page };
                    report.failed.push((page, e.to_string()));
                }
            }
            done += 1;
        }
        progress((done as f32 / total as f32).clamp(0.0, 1.0));
    }
    report.from_text_layer = pages.iter().filter(|p| matches!(p, Some(p) if p.source == Source::TextLayer)).count();

    let ordered: Vec<Page> = pages
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            p.unwrap_or_else(|| Page {
                // A failed page keeps its slot as an empty page, so numbering never shifts.
                number: first + i,
                source: Source::Ocr,
                rotation: 0,
                confidence: 0.0,
                text: String::new(),
                lines: Vec::new(),
                engine: "none",
                lang: String::new(),
                pdf: None,
            })
        })
        .collect();

    if report.recognised == 0 && report.from_text_layer == 0 {
        let detail = report
            .failed
            .first()
            .map(|(p, e)| format!("page {p}: {e}"))
            .unwrap_or_else(|| "no page produced text".into());
        return Err(Error::Failed { tool: "OCR".into(), detail });
    }

    // 4. Write the requested shape.
    match cfg.to.as_str() {
        "pdf" => {
            let parts: Vec<PathBuf> = ordered.iter().filter_map(|p| p.pdf.clone()).collect();
            if parts.len() != ordered.len() {
                return Err(Error::Failed {
                    tool: "OCR".into(),
                    detail: format!("{} of {} pages have no PDF page", ordered.len() - parts.len(), ordered.len()),
                });
            }
            merge_pdfs(&parts, out, work)?;
        }
        "md" => fs::write(out, assemble_markdown(&ordered))?,
        "json" => fs::write(out, assemble_json(&ordered, &report))?,
        _ => fs::write(out, assemble(&ordered))?,
    }
    progress(1.0);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(n: usize, text: &str) -> Page {
        Page {
            number: n,
            source: Source::Ocr,
            rotation: 0,
            confidence: 80.0,
            text: text.into(),
            lines: Vec::new(),
            engine: "tesseract",
            lang: "eng".into(),
            pdf: None,
        }
    }

    #[test]
    fn text_layer_needs_real_words() {
        assert!(has_text_layer("Zeidex page one\nHello world, this is a scanned invoice."));
        assert!(!has_text_layer(""));
        assert!(!has_text_layer("   \n \n"));
        assert!(!has_text_layer("Page 3"), "a bare folio is not a document layer");
        assert!(!has_text_layer("1234567890"), "digits alone are not enough");
    }

    #[test]
    fn arabic_layers_are_not_trusted_in_auto_mode() {
        // A PDF stores Arabic in visual order, so the layer reads back reversed.
        let reversed = "الرحيم الرحمن الله بسم وزارة التربية والتعليم إدارة الاختبارات";
        assert!(has_text_layer(reversed));
        assert!(rtl_share(reversed) > 0.9);
        assert!(!text_layer_is_trustworthy(reversed));
        assert!(text_layer_is_trustworthy("Invoice ZX-2026-0042 total 1250.75 SAR"));
    }

    #[test]
    fn always_reuses_an_arabic_layer_but_never_an_empty_one() {
        let arabic = "بسم الله الرحمن الرحيم وزارة التربية والتعليم إدارة الاختبارات";
        assert!(reuse_layer(arabic, TextLayer::Always));
        assert!(!reuse_layer(arabic, TextLayer::Auto), "visual order is not reused by default");
        assert!(!reuse_layer(arabic, TextLayer::Never));
        assert!(!reuse_layer("   \n", TextLayer::Always), "an empty layer has nothing to reuse");
        assert!(!reuse_layer("Page 4", TextLayer::Always), "a bare folio is not a page of text");
        assert!(!reuse_layer("Invoice ZX-2026-0042 total 1250.75 SAR", TextLayer::Never));
    }

    #[test]
    fn osd_report_parses_and_skips() {
        let report = "Estimating resolution as 313\nPage number: 0\nOrientation in degrees: 0\nRotate: 90\nOrientation confidence: 8.39\nScript: Arabic\nScript confidence: 1.76";
        let osd = parse_osd(report).unwrap();
        assert_eq!(osd.rotate, 90);
        assert!((osd.confidence - 8.39).abs() < 0.01);
        assert_eq!(osd.script, "Arabic");
        assert!(parse_osd("Too few characters. Skipping this page\nError during processing.").is_none());
    }

    #[test]
    fn confidence_is_the_mean_of_word_rows() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   5\t1\t1\t1\t1\t1\t0\t0\t10\t10\t90\tHello\n\
                   5\t1\t1\t1\t1\t2\t0\t0\t10\t10\t70\tworld\n\
                   5\t1\t1\t1\t1\t3\t0\t0\t10\t10\t-1\t\n";
        assert_eq!(mean_confidence(tsv), Some(80.0));
        assert_eq!(mean_confidence("no rows"), None);
    }

    #[test]
    fn tsv_lines_group_words_with_boxes_and_reading_order() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   5\t1\t1\t1\t1\t1\t10\t20\t30\t12\t90\tHello\n\
                   5\t1\t1\t1\t1\t2\t42\t20\t25\t12\t70\tworld\n\
                   5\t1\t1\t1\t2\t1\t10\t50\t60\t12\t80\tSecond\tline\n\
                   4\t1\t1\t1\t1\t0\t10\t20\t57\t12\t80\t\n";
        let lines = parse_tsv_lines(tsv);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].order, 1);
        assert_eq!(lines[0].text, "Hello world");
        assert_eq!(lines[0].confidence, 80.0);
        assert_eq!((lines[0].left, lines[0].top, lines[0].width, lines[0].height), (10, 20, 57, 12));
        assert_eq!(lines[1].order, 2);
        assert_eq!(lines[1].text, "Second\tline");
        assert_eq!((lines[1].left, lines[1].top), (10, 50));
    }

    #[test]
    fn tsv_lines_preserve_arabic_logical_order() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   5\t1\t1\t1\t1\t1\t0\t0\t40\t20\t95\tبسم\n\
                   5\t1\t1\t1\t1\t2\t45\t0\t40\t20\t90\tالله\n";
        let lines = parse_tsv_lines(tsv);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "بسم الله");
        assert!(lines[0].confidence > 92.0);
    }

    #[test]
    fn tsv_lines_exclude_unscored_negative_confidence() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   5\t1\t1\t1\t1\t1\t10\t20\t30\t12\t90\tHello\n\
                   5\t1\t1\t1\t1\t2\t42\t20\t25\t12\t-1\tworld\n";
        let lines = parse_tsv_lines(tsv);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Hello world");
        assert_eq!(lines[0].confidence, 90.0);
        assert_eq!(mean_confidence(tsv), Some(90.0));
    }

    #[test]
    fn tsv_lines_keep_text_when_every_word_is_unscored() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   5\t1\t1\t1\t1\t1\t0\t0\t10\t10\t-1\tword\n";
        let lines = parse_tsv_lines(tsv);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "word");
        assert_eq!(lines[0].confidence, 0.0);
        assert_eq!(mean_confidence(tsv), None);
    }

    #[test]
    fn tsv_lines_handles_header_only_and_crlf() {
        let header = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";
        assert!(parse_tsv_lines(header).is_empty());
        let crlf = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\r\n5\t1\t1\t1\t1\t1\t1\t2\t3\t4\t80\tab\r\n5\t1\t1\t1\t1\t2\t5\t2\t3\t4\t60\tcd\r\n";
        let lines = parse_tsv_lines(crlf);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "ab cd");
        assert_eq!((lines[0].left, lines[0].top, lines[0].width, lines[0].height), (1, 2, 7, 4));
    }

    #[test]
    fn json_includes_engine_language_and_structured_lines() {
        let mut p = page(1, "Hello world");
        p.lines = vec![TextLine {
            order: 1,
            text: "Hello world".into(),
            confidence: 80.0,
            left: 10,
            top: 20,
            width: 57,
            height: 12,
        }];
        p.lang = "ara+eng".into();
        let json = assemble_json(&[p], &Report { pages: 1, ..Report::default() });
        assert!(json.contains("\"engine\": \"tesseract\""));
        assert!(json.contains("\"lang\": \"ara+eng\""));
        assert!(json.contains("\"lines\": ["));
        assert!(json.contains("\"order\": 1"));
        assert!(json.contains("\"bbox\": {\"x\": 10, \"y\": 20, \"w\": 57, \"h\": 12}"));
    }

    #[test]
    fn assembly_keeps_page_boundaries() {
        let pages = vec![page(1, "one\n"), page(2, "two"), page(3, "")];
        let text = assemble(&pages);
        assert_eq!(text, "one\n\n\u{0c}\ntwo\n\n\u{0c}\n\n");
        assert_eq!(text.split('\u{0c}').count(), 3);
        let md = assemble_markdown(&pages);
        assert!(md.contains("## Page 2") && md.contains("two"));
        let json = assemble_json(&pages, &Report { pages: 3, failed: vec![(3, "boom".into())], ..Report::default() });
        assert!(json.contains("\"page\": 2") && json.contains("\"error\": \"boom\""));
        assert!(json.starts_with('{') && json.trim_end().ends_with('}'));
    }

    #[test]
    fn normalize_leaves_arabic_alone() {
        // Harakat, tatweel and Arabic-Indic digits must survive untouched.
        let raw = "مُحَمَّد عبـد الرحمن ١٢٣\r\n\r\n\r\nnext   line\t \n";
        let out = normalize(raw);
        assert!(out.contains("مُحَمَّد عبـد الرحمن ١٢٣"));
        assert!(out.contains("next line"));
        assert!(!out.contains("\r"));
        assert!(!out.contains("\u{feff}"));
        assert_eq!(out.matches('\n').count(), 2, "one blank line survives, runs collapse: {out:?}");
    }

    #[test]
    fn ranges_parse() {
        assert_eq!(parse_range(""), None);
        assert_eq!(parse_range("3"), Some((3, Some(3))));
        assert_eq!(parse_range("2-5"), Some((2, Some(5))));
        assert_eq!(parse_range("2-"), Some((2, None)));
        assert_eq!(parse_range("1-"), Some((1, None)));
        assert_eq!(parse_range("0"), None);
        assert_eq!(parse_range("5-2"), None);
        assert_eq!(parse_range("x"), None);
    }

    #[test]
    fn degrees_snap_to_right_angles() {
        assert_eq!(snap_degrees(0), 0);
        assert_eq!(snap_degrees(90), 90);
        assert_eq!(snap_degrees(-90), 270);
        assert_eq!(snap_degrees(450), 90);
        assert_eq!(snap_degrees(4), 0);
        assert_eq!(snap_degrees(100), 90);
        assert_eq!(snap_degrees(200), 180);
    }
}
