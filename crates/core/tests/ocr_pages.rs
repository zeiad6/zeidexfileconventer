//! The page-by-page reader must reuse a page's own text layer instead of recognising it again,
//! keep the pages in order, and honour a page window.
//!
//! The fixture is a digital PDF built here with Ghostscript from a PostScript file, so every
//! page carries real text and the test needs no engine beyond Ghostscript and no download.
//! Tesseract is not exercised on purpose: CI installs `tesseract-ocr` with the English data
//! only, and a test that silently skipped the interesting half would be worse than this one.
//!
//! Without Ghostscript on the host the test prints why and does nothing, like the packaged
//! engine checks in `bundle.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zeidex_core::ocr::{self, Config, Rotation, TextLayer};
use zeidex_core::tools::{self, Tool};

const PAGES: [&str; 3] = [
    "Zeidex page one, invoice ZX-2026-0042, total 1250.75 SAR",
    "Zeidex page two, invoice ZX-2026-0043, total 980.00 SAR",
    "Zeidex page three, invoice ZX-2026-0044, total 415.50 SAR",
];

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zeidex-ocr-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// A three-page PDF whose text is real text, not a picture of text.
fn digital_pdf(dir: &Path) -> PathBuf {
    let gs = tools::locate(Tool::Ghostscript).expect("checked by the caller");
    let ps = dir.join("doc.ps");
    let mut src = String::from("%!PS\n/Times-Roman findfont 16 scalefont setfont\n");
    for line in PAGES {
        src.push_str(&format!("72 720 moveto ({line}) show showpage\n"));
    }
    fs::write(&ps, src).expect("write the PostScript fixture");

    let pdf = dir.join("doc.pdf");
    let out = Command::new(&gs)
        .args(["-q", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-sDEVICE=pdfwrite"])
        .arg(format!("-sOutputFile={}", pdf.display()))
        .arg(&ps)
        .output()
        .expect("run Ghostscript");
    assert!(out.status.success(), "pdfwrite failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(pdf.is_file(), "no PDF was written");
    pdf
}

fn config(range: Option<(usize, Option<usize>)>) -> Config {
    Config {
        lang: "eng".into(),
        to: "txt".into(),
        dpi: 300,
        range,
        text_layer: TextLayer::Auto,
        rotation: Rotation::Fixed(0),
        is_pdf: true,
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn a_digital_page_keeps_its_own_text() {
    if tools::locate(Tool::Ghostscript).is_none() {
        eprintln!("ghostscript not found: skipping the page-by-page reader check");
        return;
    }
    let dir = scratch("digital");
    let pdf = digital_pdf(&dir);

    let out = dir.join("out.txt");
    let cfg = config(None);
    let report =
        ocr::run_document(&pdf, &out, &dir.join("work"), &cfg, &mut |_| {}).expect("recognise the digital document");

    assert_eq!(report.pages, 3, "three pages in, three pages out");
    assert_eq!(report.from_text_layer, 3, "every page had a layer worth reusing");
    assert_eq!(report.recognised, 0, "no page should have been recognised again");
    assert!(report.failed.is_empty(), "failed pages: {:?}", report.failed);

    let text = read(&out);
    // One form feed between pages, so a reader can split the file back into pages.
    let parts: Vec<&str> = text.split('\u{c}').collect();
    assert_eq!(parts.len(), PAGES.len(), "one form feed between pages: {text:?}");
    for (part, line) in parts.iter().zip(PAGES) {
        assert!(part.contains(line), "page {line:?} is out of order or missing: {text:?}");
    }

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_page_window_reads_only_those_pages() {
    if tools::locate(Tool::Ghostscript).is_none() {
        eprintln!("ghostscript not found: skipping the page window check");
        return;
    }
    let dir = scratch("window");
    let pdf = digital_pdf(&dir);

    let out = dir.join("one.txt");
    let cfg = config(Some((2, Some(2))));
    let report = ocr::run_document(&pdf, &out, &dir.join("work"), &cfg, &mut |_| {}).expect("recognise page two alone");

    assert_eq!(report.pages, 1, "a one-page window reports one page");
    assert_eq!(report.from_text_layer, 1);
    let text = read(&out);
    assert!(text.contains("Zeidex page two"), "{text:?}");
    assert!(!text.contains("Zeidex page one"), "page one is outside the window: {text:?}");
    assert!(!text.contains("Zeidex page three"), "page three is outside the window: {text:?}");

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_window_past_the_end_is_refused() {
    if tools::locate(Tool::Ghostscript).is_none() {
        eprintln!("ghostscript not found: skipping the page range guard");
        return;
    }
    let dir = scratch("past-end");
    let pdf = digital_pdf(&dir);

    let cfg = config(Some((9, Some(10))));
    let err = ocr::run_document(&pdf, &dir.join("out.txt"), &dir.join("work"), &cfg, &mut |_| {})
        .expect_err("a window outside the document must fail, not produce an empty file");
    let msg = format!("{err:?}");
    assert!(msg.contains("outside"), "the error should name the range: {msg}");

    fs::remove_dir_all(&dir).ok();
}
