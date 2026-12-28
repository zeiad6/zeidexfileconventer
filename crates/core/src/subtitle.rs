//! SRT / WebVTT / plain text conversion. Pure Rust: subtitles are too small to need an engine.

#[derive(Debug, PartialEq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Decodes a subtitle file's bytes. UTF-16 with a BOM is what Windows tools write for Arabic
/// and Cyrillic; UTF-8 (with or without BOM) is the web default. Anything else is read lossily
/// rather than dropping the file.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Parses SRT or WebVTT (detected from content, not extension).
pub fn parse(src: &str) -> Vec<Cue> {
    let src = src.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut cues = Vec::new();
    for block in src.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some(timing) = lines.next() else { continue };
        let Some((a, b)) = timing.split_once("-->") else { continue };
        // VTT cue settings follow the end time ("00:01.000 align:start").
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start_ms), Some(end_ms)) = (parse_ts(a.trim()), parse_ts(b)) else { continue };
        let text = lines.collect::<Vec<_>>().join("\n");
        cues.push(Cue { start_ms, end_ms, text });
    }
    cues
}

fn parse_ts(s: &str) -> Option<u64> {
    let s = s.replace(',', ".");
    let (hms, ms) = s.split_once('.').unwrap_or((&s, "0"));
    let mut secs = 0u64;
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for p in parts {
        // A cue is untrusted text: `9999999999:00:00` must be rejected, not wrap around.
        secs = secs.checked_mul(60)?.checked_add(p.parse::<u64>().ok()?)?;
    }
    // Milliseconds are digits: slicing a non-ASCII field at byte 3 used to panic mid-character.
    if !ms.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms: u64 = format!("{ms:0<3}")[..3].parse().ok()?;
    secs.checked_mul(1000)?.checked_add(ms)
}

fn fmt_ts(ms: u64, sep: char) -> String {
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Moves every cue by `ms`, clamping at zero.
pub fn shift(cues: &mut [Cue], ms: i64) {
    // `seconds=1e999` saturates to i64::MAX in the parser; signed addition would overflow.
    let mv = |t: u64| {
        if ms >= 0 {
            t.saturating_add(ms as u64)
        } else {
            t.saturating_sub(ms.unsigned_abs())
        }
    };
    for c in cues {
        c.start_ms = mv(c.start_ms);
        c.end_ms = mv(c.end_ms);
    }
}

pub fn write(cues: &[Cue], to: &str) -> String {
    let mut out = String::new();
    match to {
        "vtt" => {
            out.push_str("WEBVTT\n\n");
            for c in cues {
                out += &format!("{} --> {}\n{}\n\n", fmt_ts(c.start_ms, '.'), fmt_ts(c.end_ms, '.'), c.text);
            }
        }
        "srt" => {
            for (i, c) in cues.iter().enumerate() {
                out += &format!("{}\n{} --> {}\n{}\n\n", i + 1, fmt_ts(c.start_ms, ','), fmt_ts(c.end_ms, ','), c.text);
            }
        }
        _ => {
            for c in cues {
                out += &c.text;
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRT: &str =
        "1\r\n00:00:01,500 --> 00:00:04,000\r\nHello\r\nworld\r\n\r\n2\r\n00:01:00,000 --> 00:01:02,250\r\nمرحبا\r\n";

    #[test]
    fn utf16_subtitles_keep_their_text() {
        let srt = "1\r\n00:00:01,000 --> 00:00:02,000\r\nمرحبا\r\n";
        let mut le = vec![0xFF, 0xFE];
        le.extend(srt.encode_utf16().flat_map(u16::to_le_bytes));
        let cues = parse(&decode(&le));
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "مرحبا");

        let mut be = vec![0xFE, 0xFF];
        be.extend(srt.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(parse(&decode(&be))[0].text, "مرحبا");

        // A UTF-8 BOM is not text either.
        let utf8 = [&[0xEF, 0xBB, 0xBF][..], srt.as_bytes()].concat();
        assert_eq!(parse(&decode(&utf8))[0].start_ms, 1000);
    }

    #[test]
    fn srt_vtt_roundtrip() {
        let cues = parse(SRT);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0], Cue { start_ms: 1500, end_ms: 4000, text: "Hello\nworld".into() });
        let vtt = write(&cues, "vtt");
        assert!(vtt.starts_with("WEBVTT\n\n00:00:01.500 --> 00:00:04.000\nHello"));
        assert_eq!(parse(&vtt), cues);
        assert_eq!(write(&parse(&write(&cues, "srt")), "srt"), write(&cues, "srt"));
        assert_eq!(write(&cues, "txt"), "Hello\nworld\nمرحبا\n");
    }

    #[test]
    fn shifting_clamps_at_zero() {
        let mut cues = parse(SRT);
        shift(&mut cues, -2000);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (0, 2000));
        assert_eq!(cues[1].start_ms, 58_000);
    }

    #[test]
    fn vtt_short_times_and_settings() {
        let cues = parse("WEBVTT\n\nintro\n01:02.5 --> 01:04.000 align:start\nHi\n");
        assert_eq!(cues, vec![Cue { start_ms: 62_500, end_ms: 64_000, text: "Hi".into() }]);
    }

    /// A subtitle file is untrusted input: a non-ASCII millisecond field used to slice the text
    /// mid-character and panic, and a huge hour count used to overflow.
    #[test]
    fn hostile_timings_are_dropped_instead_of_panicking() {
        for bad in [
            "00:00:01,éé",
            "00:00:01,１２３", // fullwidth digits: three characters, nine bytes
            "99999999999999999999:00:00,000",
            "00:99999999999999999999:00,000",
            "00:00:00,-1",
            "00:00:00,",
            "-1:00:00,000",
        ] {
            let srt = format!("1\n{bad} --> 00:00:02,000\nx\n");
            let cues = parse(&srt);
            assert!(cues.is_empty() || cues[0].start_ms == 0, "{bad} produced {cues:?}");
        }
        // A well-formed cue still parses exactly.
        assert_eq!(parse("1\n00:00:01,500 --> 00:00:02,000\nx\n")[0].start_ms, 1500);
    }

    #[test]
    fn shifting_saturates_for_extreme_offsets() {
        let mut cues = parse(SRT);
        shift(&mut cues, i64::MAX);
        let add = i64::MAX as u64;
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1500 + add, 4000 + add));
        let mut cues = parse(SRT);
        shift(&mut cues, i64::MIN);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (0, 0));
    }
}
