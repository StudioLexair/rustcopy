//! Small helpers: escaping for the journal and for JSON, human sizes, unique names.

use std::path::{Path, PathBuf};

/// One field of a journal line. Tabs and newlines cannot appear raw, and neither can the escape
/// character itself, so paths survive the round trip.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

pub fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Escapes a string so it can sit inside a JSON string literal.
pub fn json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// `1234567` -> `"1.18 MB"`. Powers of 1024, the way Windows shows sizes.
pub fn human(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else if v >= 10.0 {
        format!("{v:.1} {}", UNITS[i])
    } else {
        format!("{v:.2} {}", UNITS[i])
    }
}

/// Parses `1024`, `64K`, `1.5G`, `200MiB`. Case-insensitive; 1024 based.
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("empty size".into());
    }
    let digits_end = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(digits_end);
    let num: f64 = num.parse().map_err(|_| format!("not a number: {num:?}"))?;
    let mult: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        other => return Err(format!("unknown unit: {other:?}")),
    };
    Ok((num * mult) as u64)
}

/// `1:05` / `12:00:05`, for ETAs.
pub fn fmt_dur(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let s = secs.round() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `report.txt` -> `report (2).txt`, the way Explorer and rustyfiles name a second copy.
pub fn unique_path(dst: &Path) -> PathBuf {
    if !dst.exists() {
        return dst.to_path_buf();
    }
    let parent = dst.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = dst
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = dst
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 2..10_000u32 {
        let candidate = parent.join(format!("{stem} ({n}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dst.to_path_buf()
}

/// The folder next is written to when none is given: `%LOCALAPPDATA%`, `$XDG_DATA_HOME`, `~/.local/share`.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p).join("rustycopier");
    }
    if let Some(p) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(p).join("rustycopier");
    }
    if let Some(p) = std::env::var_os("HOME") {
        return PathBuf::from(p).join(".local/share/rustycopier");
    }
    std::env::temp_dir().join("rustycopier")
}

/// A name that is still free for a scratch file next to `dst` (never collides with a real file).
pub fn part_path(dst: &Path) -> PathBuf {
    let parent = dst.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = dst
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    parent.join(format!(".{name}.rustycopier-part"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("1K").unwrap(), 1024);
        assert_eq!(parse_size("1.5M").unwrap(), 1_572_864);
        assert_eq!(parse_size("2 GiB").unwrap(), 2 * 1024 * 1024 * 1024);
        assert!(parse_size("nope").is_err());
        assert!(parse_size("5 parsecs").is_err());
    }

    #[test]
    fn human_reads_like_windows() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.50 KB");
        assert_eq!(human(64 * 1024 * 1024), "64.0 MB");
    }

    #[test]
    fn journal_fields_round_trip() {
        let nasty = "C:\\a\tb\\c\nname\\d";
        assert_eq!(unesc(&esc(nasty)), nasty);
    }

    #[test]
    fn json_escapes_quotes_and_backslashes() {
        assert_eq!(json("a\\b\"c\td"), "a\\\\b\\\"c\\td");
    }

    #[test]
    fn unique_names_count_up() {
        let dir = std::env::temp_dir().join(format!("rc-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("report.txt");
        std::fs::write(&f, b"x").unwrap();
        let second = unique_path(&f);
        assert_eq!(second.file_name().unwrap(), "report (2).txt");
        std::fs::write(&second, b"y").unwrap();
        assert_eq!(unique_path(&f).file_name().unwrap(), "report (3).txt");
        std::fs::remove_dir_all(&dir).ok();
    }
}
