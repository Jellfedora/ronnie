//! Whether a server's system is still looked after: its release's end of support, and the newest one,
//! from endoflife.date (only the distribution's name is sent). Asked once a week per distribution, kept
//! in the config folder (eol/<name>.json) meanwhile; nothing shown until known.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use chrono::NaiveDate;
use serde::Deserialize;

/// How long the copy kept is used before asking again.
const FRESH: Duration = Duration::from_secs(7 * 86_400);
/// After a failed request, the next try.
const RETRY: Duration = Duration::from_secs(3600);

/// A release, as endoflife.date lists it.
#[derive(Deserialize, Clone, Debug)]
struct Cycle {
    cycle: serde_json::Value,
    #[serde(default)]
    codename: Option<String>,
    /// End of the security fixes: a date, or true / false.
    #[serde(default)]
    eol: serde_json::Value,
    /// End of the active support.
    #[serde(default)]
    support: serde_json::Value,
    /// Paid extended support (Debian ELTS, Ubuntu Pro…).
    #[serde(default, rename = "extendedSupport")]
    extended: serde_json::Value,
    #[serde(default)]
    latest: Option<String>,
}

/// A date of the list: a day, or only "passed" (true) or "not planned" (false).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When {
    On(NaiveDate),
    Passed,
    Never,
}

impl When {
    fn of(v: &serde_json::Value) -> Self {
        match v {
            serde_json::Value::String(s) => {
                NaiveDate::parse_from_str(s, "%Y-%m-%d").map_or(When::Never, When::On)
            }
            serde_json::Value::Bool(true) => When::Passed,
            _ => When::Never,
        }
    }

    pub fn passed(self, today: NaiveDate) -> bool {
        match self {
            When::On(d) => d < today,
            When::Passed => true,
            When::Never => false,
        }
    }

    pub fn date(self) -> Option<NaiveDate> {
        match self {
            When::On(d) => Some(d),
            _ => None,
        }
    }
}

/// Where a server's release stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// "11", "22.04".
    pub cycle: String,
    pub codename: Option<String>,
    /// The last point release of it ("11.11").
    pub latest: Option<String>,
    /// End of the security fixes.
    pub eol: When,
    /// End of the active support.
    pub support: When,
    /// End of the paid extended support.
    pub extended: When,
    /// A newer release: its number and name.
    pub newer: Option<(String, Option<String>)>,
}

/// The distribution's name at endoflife.date, from os-release's ID.
fn product(id: &str) -> Option<&'static str> {
    Some(match id {
        "debian" | "raspbian" => "debian",
        "ubuntu" => "ubuntu",
        "almalinux" => "almalinux",
        "rocky" => "rocky-linux",
        "centos" => "centos",
        "fedora" => "fedora",
        "rhel" => "rhel",
        "ol" => "oracle-linux",
        "amzn" => "amazon-linux",
        "alpine" => "alpine-linux",
        "opensuse-leap" => "opensuse",
        "linuxmint" => "linuxmint",
        _ => return None,
    })
}

fn cycle_name(c: &Cycle) -> String {
    match &c.cycle {
        serde_json::Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// The release `version` belongs to ("11.11" → "11", "22.04.4" → "22.04"): the longest cycle it is,
/// or starts with followed by a dot.
fn find(cycles: &[Cycle], version: &str) -> Option<Status> {
    let (i, c) = cycles
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            let name = cycle_name(c);
            version == name || version.starts_with(&format!("{name}."))
        })
        .max_by_key(|(_, c)| cycle_name(c).len())?;
    // The list comes newest first.
    let newer = cycles
        .first()
        .filter(|_| i > 0)
        .map(|n| (cycle_name(n), n.codename.clone()));
    Some(Status {
        cycle: cycle_name(c),
        codename: c.codename.clone(),
        latest: c.latest.clone(),
        eol: When::of(&c.eol),
        support: When::of(&c.support),
        extended: When::of(&c.extended),
        newer,
    })
}

enum Known {
    Asking,
    Ready(Vec<Cycle>),
    Failed(Instant),
}

static KNOWN: Mutex<Option<HashMap<&'static str, Known>>> = Mutex::new(None);

fn cache_path(product: &str) -> Option<std::path::PathBuf> {
    crate::config::config_dir().map(|d| d.join("eol").join(format!("{product}.json")))
}

/// The copy kept, and whether it is recent enough.
fn cached(product: &str) -> Option<(Vec<Cycle>, bool)> {
    let path = cache_path(product)?;
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < FRESH);
    let cycles = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    Some((cycles, fresh))
}

fn fetch(product: &'static str) {
    let result = (|| -> Result<Vec<Cycle>, String> {
        let agent = ureq::config::Config::builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .new_agent();
        let mut answer = agent
            .get(format!("https://endoflife.date/api/{product}.json"))
            .header("User-Agent", concat!("ronnie/", env!("CARGO_PKG_VERSION")))
            .call()
            .map_err(|e| e.to_string())?;
        let text = answer
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        let cycles: Vec<Cycle> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if let Some(path) = cache_path(product) {
            let _ = crate::claude::write_atomic(&path, &text);
        }
        Ok(cycles)
    })();
    let mut known = KNOWN.lock().unwrap();
    let map = known.get_or_insert_with(HashMap::new);
    match result {
        Ok(cycles) => {
            map.insert(product, Known::Ready(cycles));
        }
        Err(e) => {
            crate::log::info(&format!("endoflife.date {product}: {e}"));
            // The copy kept, even old, rather than nothing.
            let known = match cached(product) {
                Some((cycles, _)) => Known::Ready(cycles),
                None => Known::Failed(Instant::now()),
            };
            map.insert(product, known);
        }
    }
}

/// Where the release of system `id` (os-release's ID) version `version` stands; None while unknown (it
/// is asked for in the background: shown at a later frame).
pub fn status(id: &str, version: &str) -> Option<Status> {
    let product = product(id)?;
    let mut known = KNOWN.lock().unwrap();
    let map = known.get_or_insert_with(HashMap::new);
    match map.get(product) {
        Some(Known::Ready(cycles)) => return find(cycles, version),
        Some(Known::Asking) => return None,
        Some(Known::Failed(at)) if at.elapsed() < RETRY => return None,
        _ => {}
    }
    match cached(product) {
        Some((cycles, true)) => {
            let status = find(&cycles, version);
            map.insert(product, Known::Ready(cycles));
            status
        }
        stale => {
            // Shown from the old copy while a new one comes.
            let status = stale.as_ref().and_then(|(cycles, _)| find(cycles, version));
            map.insert(product, Known::Asking);
            std::thread::spawn(move || fetch(product));
            status
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_release() {
        let cycles: Vec<Cycle> = serde_json::from_str(
            r#"[{"cycle":"13","codename":"Trixie","eol":"2030-06-30","support":"2028-08-09","extendedSupport":"2035-06-30","latest":"13.8"},
                {"cycle":"11","codename":"Bullseye","eol":"2026-08-31","support":"2024-08-14","extendedSupport":"2031-06-30","latest":"11.11"},
                {"cycle":"1","eol":true}]"#,
        )
        .unwrap();
        let s = find(&cycles, "11.11").unwrap();
        assert_eq!(
            (s.cycle.as_str(), s.latest.as_deref()),
            ("11", Some("11.11"))
        );
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        assert!(s.eol.passed(today) && s.support.passed(today) && !s.extended.passed(today));
        assert_eq!(s.newer, Some(("13".into(), Some("Trixie".into()))));
        assert!(find(&cycles, "13.8").unwrap().newer.is_none());
        assert!(find(&cycles, "1.5").unwrap().eol.passed(today));
        assert!(find(&cycles, "110").is_none());
        let ubuntu: Vec<Cycle> = serde_json::from_str(r#"[{"cycle":"22.04","eol":"2027-06-01","extendedSupport":false},{"cycle":"22.10","eol":"2023-07-20"}]"#).unwrap();
        let s = find(&ubuntu, "22.04.4").unwrap();
        assert_eq!((s.cycle.as_str(), s.extended), ("22.04", When::Never));
    }
}
