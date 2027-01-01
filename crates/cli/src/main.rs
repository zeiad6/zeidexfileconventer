//! `zeidex-convert` — scriptable front end over zeidex-core.

use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use zeidex_core::format::{common_category, common_targets};
use zeidex_core::ops::{parse_quality, parse_step, tools_for_paths, Op, TOOLS};
use zeidex_core::runner::{self, Event};
use zeidex_core::tools::{locate, Tool};
use zeidex_core::{actions, integrate, Error};

const USAGE: &str = r#"
zeidex-convert — local file converter (images, video, audio, PDF, office, ebooks, archives)

USAGE:
  zeidex-convert targets <files...>                 formats and tools available for the files
  zeidex-convert convert --to <ext> [--quality 1-100] <files...>
  zeidex-convert tool <id> [--key value]... <files...>
  zeidex-convert recipe "<step> | <step> ..." <files...>   chain tools, e.g. "resize max=1600 | compress percent=60 | strip"
  zeidex-convert watch <dir> --do "<step or recipe>" [--ext heic,png]   process files as they arrive (Ctrl+C stops)
  zeidex-convert info <file>                        print metadata
  zeidex-convert qr-make "<text>" [--out qr.png]    make a QR code image (needs qrencode)
  zeidex-convert tools                              list tool ids and their options
  zeidex-convert doctor                             show which engines were found
  zeidex-convert integrate                          add "Open with Zeidex" to the file manager
  zeidex-convert shred --yes <files...>             overwrite 3 times, then delete (cannot be undone;
                                                    SSDs and phones may keep old copies elsewhere)
  zeidex-convert update [--manifest PATH]           list packages in the bundled manifest, or an explicitly
                                                    supplied external one (no download/install)

EXAMPLES:
  zeidex-convert convert --to webp *.png --quality 85
  zeidex-convert convert --to jpg *.heic
  zeidex-convert tool strip-exif *.jpg
  zeidex-convert tool compress --target 8MB clip.mov
  zeidex-convert tool ocr --lang ara+eng --to pdf scan.pdf
  zeidex-convert tool merge-pdf a.pdf b.pdf
  zeidex-convert tool motion photo.jpg
  zeidex-convert tool upscale --scale 4 old-photo.jpg        (AI, needs realesrgan-ncnn-vulkan)
  zeidex-convert tool remove-bg --to webp portrait.jpg      (AI, needs rembg + a local u2net.onnx)
  zeidex-convert tool rename --pattern "trip-{n:3}" *.jpg
  zeidex-convert watch ~/Downloads --ext heic --do "convert to=jpg"

OPTIONS:
  --jobs N              files processed at the same time (default: half the CPU cores, max 4)
  --quality 1-100       encoder quality for lossy images and for video/audio re-encodes
  --hwaccel auto|on|off GPU hardware encoding mode for FFmpeg video jobs (default: auto)
"#;

fn main() -> ExitCode {
    // `args()` panics on any argument that is not UTF-8, and on Unix a file name is arbitrary
    // bytes: a legacy Latin-1 name would crash the CLI before it could even report an error.
    // Keep the OS strings and only insist on UTF-8 for options and operation ids.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match real_main(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

/// One argument as text, for the places that need an option value or an operation id.
fn text(a: &std::ffi::OsStr) -> Result<&str, Error> {
    a.to_str().ok_or_else(|| Error::BadOption(format!("`{}` is not valid UTF-8", a.to_string_lossy())))
}

/// Splits `--key value` pairs from positional file arguments.
fn split_args(args: &[std::ffi::OsString]) -> Result<(HashMap<String, String>, Vec<PathBuf>), Error> {
    let (mut opts, mut files) = (HashMap::new(), Vec::new());
    let mut it = args.iter();
    let mut only_files = false;
    while let Some(a) = it.next() {
        if only_files {
            files.push(PathBuf::from(a));
            continue;
        }
        match a.to_str() {
            Some("--") => only_files = true,
            Some(flag) if flag.starts_with("--") => {
                let body = &flag[2..];
                // Accept both `--key value` and `--key=value`; the inline form must not consume
                // the next positional argument as its value.
                if let Some((key, value)) = body.split_once('=') {
                    if key.is_empty() {
                        return Err(Error::BadOption("empty option name in --=value".into()));
                    }
                    opts.insert(key.to_string(), value.to_string());
                } else {
                    let val = it.next().ok_or_else(|| Error::BadOption(format!("--{body} needs a value")))?;
                    opts.insert(body.to_string(), text(val)?.to_string());
                }
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    Ok((opts, files))
}

fn real_main(args: &[std::ffi::OsString]) -> Result<bool, Error> {
    let Some((cmd, rest)) = args.split_first() else {
        print!("{}", USAGE.trim_start());
        return Ok(true);
    };
    // `zeidex-convert <command> --help` should print usage instead of treating `--help` as an
    // option that expects a value.
    if rest.iter().any(|a| matches!(a.to_str(), Some("-h" | "--help"))) {
        print!("{}", USAGE.trim_start());
        return Ok(true);
    }
    match cmd.to_str().unwrap_or_default() {
        "targets" => {
            let (_, files) = split_args(rest)?;
            let cat = common_category(&files);
            println!("category: {}", cat.map_or("mixed", |c| c.name()));
            println!("convert:  {}", common_targets(&files).join(" "));
            let ids: Vec<&str> = zeidex_core::ops::available(tools_for_paths(&files)).iter().map(|t| t.id).collect();
            println!("tools:    {}", ids.join(" "));
            Ok(true)
        }
        "convert" => {
            let (opts, files) = split_args(rest)?;
            let to = opts.get("to").ok_or_else(|| Error::BadOption("--to <ext> is required".into()))?;
            let quality = parse_quality(opts.get("quality"))?;
            run(&Op::Convert { to: to.to_ascii_lowercase(), quality }, &files, &opts)
        }
        "recipe" => {
            let (spec, rest) = rest.split_first().ok_or_else(|| Error::BadOption("recipe steps required".into()))?;
            let spec = text(spec)?;
            let (opts, files) = split_args(rest)?;
            run(&Op::Recipe(zeidex_core::ops::parse_recipe(spec)?), &files, &opts)
        }
        "watch" => {
            let (opts, dirs) = split_args(rest)?;
            let dir = dirs.first().ok_or_else(|| Error::BadOption("folder required".into()))?;
            let op = parse_step(opts.get("do").ok_or_else(|| Error::BadOption("--do \"<step>\" is required".into()))?)?;
            let exts: Vec<String> =
                opts.get("ext").map_or(vec![], |e| e.split(',').map(|x| x.trim().to_ascii_lowercase()).collect());
            watch(dir, &exts, &op)
        }
        "tool" => {
            let (id, rest) = rest.split_first().ok_or_else(|| Error::BadOption("tool id required".into()))?;
            let id = text(id)?;
            let (opts, files) = split_args(rest)?;
            let op = Op::parse(id, &opts)?;
            if runner::is_text_tool(&op) {
                print!("{}", runner::text_tool(&op, &files)?);
                return Ok(true);
            }
            run(&op, &files, &opts)
        }
        "info" => {
            print!("{}", runner::text_tool(&Op::Info, &split_args(rest)?.1)?);
            Ok(true)
        }
        "qr-make" => {
            let (text_arg, rest) = rest.split_first().ok_or_else(|| Error::BadOption("text required".into()))?;
            let qr_text = text(text_arg)?;
            let (opts, _) = split_args(rest)?;
            let out = PathBuf::from(opts.get("out").map_or("qr.png", String::as_str));
            let out = zeidex_core::tools::normalize_engine_path(&std::path::absolute(&out)?);
            let staged = runner::staging_path(out.parent().unwrap_or(std::path::Path::new(".")), "png");
            let ok = std::process::Command::new(zeidex_core::tools::require(Tool::Qrencode)?)
                .args(["-s", "10", "-m", "2", "-l", "M", "-o"])
                .arg(&staged)
                .arg("--")
                .arg(qr_text)
                .status()?
                .success();
            let out = if ok { runner::commit_new(&staged, &out).map(Some) } else { Ok(None) };
            let _ = std::fs::remove_file(&staged);
            match out? {
                Some(out) => {
                    println!("{}", out.display());
                    Ok(true)
                }
                None => Ok(false),
            }
        }
        "tools" => {
            for t in TOOLS {
                let cats: Vec<&str> = t.cats.iter().map(|c| c.name()).collect();
                let params: Vec<String> = t.params.iter().map(|p| format!("--{} {:?}", p.key, p.default)).collect();
                println!(
                    "{:<14} {:<22} [{}]{}{} {}",
                    t.id,
                    t.label,
                    cats.join(","),
                    if t.multi { " (2+ files)" } else { "" },
                    if zeidex_core::ops::ready(t) { "" } else { " (engine missing)" },
                    params.join(" ")
                );
            }
            Ok(true)
        }
        "doctor" => {
            let verify = rest.iter().any(|a| a.to_str() == Some("--verify"));
            let mut all = true;
            println!("profile: {}", zeidex_core::tools::build_profile());
            if verify {
                let summary = zeidex_core::health::test_all_engines();
                for e in &summary.engines {
                    let tag = match e.state {
                        zeidex_core::health::EngineHealthState::Healthy => "healthy ",
                        zeidex_core::health::EngineHealthState::Missing => {
                            all = false;
                            "missing "
                        }
                        zeidex_core::health::EngineHealthState::Broken => {
                            all = false;
                            "broken  "
                        }
                    };
                    let info = e.version.as_deref().unwrap_or(&e.note);
                    let path = e.path.as_deref().unwrap_or("-");
                    println!("  {tag} {:<24} {} ({info})", e.name, path);
                    if !e.stderr.is_empty() && e.state == zeidex_core::health::EngineHealthState::Broken {
                        println!("           stderr: {}", e.stderr.replace('\n', " "));
                    }
                }
            } else {
                for t in Tool::ALL {
                    match locate(t) {
                        Some(p) => println!("  ok       {:<14} {}", t.label(), p.display()),
                        None => {
                            all = false;
                            println!("  missing  {:<14} {}", t.label(), t.install_hint());
                        }
                    }
                }
            }
            let hw = locate(Tool::Ffmpeg)
                .and_then(|bin| zeidex_core::hwaccel::detect_for_ffmpeg(&bin))
                .map_or("CPU fallback (libx264)", |e| e.label());
            println!("  hwaccel  {:<14} {hw}", "FFmpeg GPU");
            for m in zeidex_core::health::scan_models() {
                if m.present {
                    println!("  ok       {:<24} {}", m.id, m.path.as_deref().unwrap_or("-"));
                } else {
                    println!("  missing  {:<24} {}", m.id, m.label);
                }
            }
            Ok(all)
        }
        "update" => {
            let (opts, _files) = split_args(rest)?;
            // The default listing is the compile-time bundled registry. The command used to
            // silently prefer a CWD-relative packaging/updates/manifest.json while still printing
            // the "Bundled zeidexsoft.com" heading, so a local tree could masquerade as the
            // published registry. External manifests now require an explicit --manifest and are
            // labelled as external/unverified.
            let (manifest_str, heading) = match opts.get("manifest") {
                Some(path) => {
                    let text = std::fs::read_to_string(path)
                        .map_err(|e| Error::BadOption(format!("cannot read --manifest {path}: {e}")))?;
                    (text, format!("EXTERNAL manifest from {path} (not the bundled registry; not signature-verified)"))
                }
                None => (
                    include_str!("../../../packaging/updates/manifest.json").to_string(),
                    "Bundled release manifest (zeidexsoft.com); nothing is downloaded from this command".to_string(),
                ),
            };
            let pkgs = zeidex_core::update::parse_manifest(&manifest_str);
            println!("{heading}:");
            println!("{:-<76}", "");
            for p in &pkgs {
                println!("• Package:   {} [{}]", p.name, p.platform);
                println!("  Version:   v{} (Code: {})", p.version, p.version_code);
                println!("  SHA-256:   {}", p.sha256);
                if !p.signature.is_empty() {
                    // Printed for release tooling only: this build has no verifier for it and
                    // saying "signature" without that caveat reads as a security guarantee.
                    println!("  Signature: {} ({}) — informational, not verified here", p.signature, p.signing_key_id);
                }
                println!("  URL:       {}", p.url);
                println!("{:-<76}", "");
            }
            Ok(true)
        }
        "shred" => {
            let mut flags: Vec<&str> = Vec::new();
            let mut files: Vec<&std::ffi::OsString> = Vec::new();
            for a in rest {
                match a.to_str() {
                    Some(flag) if flag.starts_with("--") => flags.push(flag),
                    _ => files.push(a),
                }
            }
            if let Some(f) = flags.iter().find(|f| **f != "--yes") {
                return Err(Error::BadOption(format!("unknown option {f}")));
            }
            if files.is_empty() {
                return Err(Error::BadOption("files required".into()));
            }
            if flags.is_empty() {
                return Err(Error::BadOption("shred destroys the files for good: add --yes to confirm".into()));
            }
            let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let n = actions::shred(&files)?;
            println!("shredded {n} file(s)");
            eprintln!("note: SSDs, phones and copy-on-write filesystems may keep older copies of the data");
            Ok(true)
        }
        "integrate" => {
            let exe = zeidex_core::tools::normalize_engine_path(&std::env::current_exe()?);
            for p in integrate::install(&exe)? {
                println!("wrote {}", p.display());
            }
            Ok(true)
        }
        "-h" | "--help" | "help" => {
            print!("{}", USAGE.trim_start());
            Ok(true)
        }
        "-V" | "--version" => {
            println!("zeidex-convert {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        other => Err(Error::BadOption(format!("unknown command `{other}` (try --help)"))),
    }
}

/// Polls `dir` once a second and runs `op` on every new, fully written file.
fn watch(dir: &std::path::Path, exts: &[String], op: &Op) -> Result<bool, Error> {
    if !dir.is_dir() {
        return Err(Error::BadOption(format!("{} is not a folder", dir.display())));
    }
    let mut w = zeidex_core::watch::Watcher::new(dir, exts);
    eprintln!("watching {} (Ctrl+C to stop)", dir.display());
    loop {
        for file in w.poll() {
            for r in runner::run(op, std::slice::from_ref(&file), |_| {}) {
                match r {
                    Ok(out) => {
                        w.mark_done(&out);
                        println!("{} -> {}", file.display(), out.display());
                    }
                    Err(e) => eprintln!("{}: {e}", file.display()),
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

fn run(op: &Op, files: &[PathBuf], opts: &HashMap<String, String>) -> Result<bool, Error> {
    if files.is_empty() {
        return Err(Error::BadOption("no input files".into()));
    }
    if let Some(hw) = opts.get("hwaccel") {
        zeidex_core::hwaccel::set_mode(zeidex_core::hwaccel::HwAccelMode::parse(hw)?);
    }
    let jobs = match opts.get("jobs") {
        Some(j) => j.parse::<usize>().map_err(|_| Error::BadOption(format!("jobs={j}")))?.max(1),
        None => runner::default_parallelism(),
    };
    let tty = std::io::stderr().is_terminal();
    let clear = if tty { "\r\x1b[2K" } else { "" };
    // With parallel units, per-file progress lines would interleave: show it only for one file.
    let live = tty && (jobs == 1 || files.len() == 1 || op.is_multi());
    let results = runner::run_with(op, files, jobs, |e| match e {
        Event::Start { index, total, file, .. } if live => eprint!("[{}/{}] {file} ", index + 1, total),
        Event::Start { .. } => {}
        Event::Progress { fraction, .. } if live => {
            eprint!("\r\x1b[2K  {:>3}%", (fraction * 100.0) as u32);
            let _ = std::io::stderr().flush();
        }
        Event::Progress { .. } => {}
        Event::Done { output, .. } => eprintln!("{clear}  -> {}", output.display()),
        Event::Failed { file, error, .. } => eprintln!("{clear}  {file}: {error}"),
    });
    for p in results.iter().flatten() {
        println!("{}", p.display());
    }
    Ok(results.iter().all(Result::is_ok))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn update_manifest_flag_is_parsed_as_an_option() {
        let args: Vec<OsString> = vec!["--manifest".into(), "packaging/updates/manifest.json".into()];
        let (opts, files) = split_args(&args).expect("parse");
        assert_eq!(opts.get("manifest").map(String::as_str), Some("packaging/updates/manifest.json"));
        assert!(files.is_empty());
    }

    #[test]
    fn update_without_flags_carries_no_manifest_override() {
        let (opts, files) = split_args(&[]).expect("parse");
        assert!(!opts.contains_key("manifest"));
        assert!(files.is_empty());
    }
}
