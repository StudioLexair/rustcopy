//! The update check, and nothing else.
//!
//! RustCopy connects to the network in exactly one situation: when somebody presses "Check for
//! updates". It then reads one JSON file from the project's site and compares version numbers.
//! No identifiers, no telemetry, no background polling.
//!
//! There is no HTTP client in the dependency list on purpose; the system already has one that is
//! updated by somebody else (`curl` on Linux and on Windows 10 1803+, PowerShell everywhere else).

use std::cmp::Ordering;
use std::process::Command;

/// Where the site publishes the list of versions. It is a plain file, so it can also be read by a
/// browser or a script.
pub const FEED: &str = "https://rustcopy.pages.dev/versions.json";

pub const SITE: &str = "https://rustcopy.pages.dev/";

pub struct Update {
    pub latest: String,
    pub newer: bool,
    pub url: String,
}

/// Reads the feed and says whether it is newer than `current`.
pub fn check(current: &str) -> Result<Update, String> {
    let body = http_get(FEED)?;
    let latest = parse_latest(&body).ok_or("the version feed had no \"latest\" field")?;
    Ok(Update {
        newer: compare(&latest, current) == Ordering::Greater,
        url: SITE.to_string(),
        latest,
    })
}

fn http_get(url: &str) -> Result<String, String> {
    #[cfg(windows)]
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("(Invoke-WebRequest -UseBasicParsing -Uri '{url}').Content"),
        ])
        .output();

    #[cfg(not(windows))]
    let out = Command::new("curl").args(["-fsSL", "--max-time", "15", url]).output();

    let out = out.map_err(|e| format!("no way to reach the network: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `{"latest": "v0.2.0", ...}` -> `Some("v0.2.0")`, without a JSON parser in the build.
pub fn parse_latest(json: &str) -> Option<String> {
    let at = json.find("\"latest\"")?;
    let rest = &json[at + 8..];
    let colon = rest.find(':')?;
    let rest = &rest[colon + 1..];
    let start = rest.find('"')?;
    let rest = &rest[start + 1..];
    let end = rest.find('"')?;
    let v = rest[..end].trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

/// Version numbers, not dates: `0.10.0` is newer than `0.9.3`.
pub fn compare(a: &str, b: &str) -> Ordering {
    fn parts(v: &str) -> Vec<u64> {
        v.trim_start_matches(['v', 'V'])
            .split(['.', '-', '+'])
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        match x.cmp(&y) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_latest_field() {
        assert_eq!(
            parse_latest(r#"{"latest":"v0.2.0","all":[{"tag":"v0.2.0"}]}"#).as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(parse_latest("{}"), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare("v0.2.0", "0.1.9"), Ordering::Greater);
        assert_eq!(compare("0.1.0", "v0.1.0"), Ordering::Equal);
        assert_eq!(compare("v0.10.0", "v0.9.9"), Ordering::Greater);
        assert_eq!(compare("0.1", "0.1.0"), Ordering::Equal);
    }
}
