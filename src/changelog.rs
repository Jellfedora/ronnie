//! CHANGELOG.md, read for the « What's new » page.

/// A version of the changelog: its number, its date, and its lines (headings, and items with their
/// depth).
pub struct Release {
    pub version: &'static str,
    pub date: &'static str,
    pub lines: Vec<ChangeLine>,
}

pub enum ChangeLine {
    Heading(&'static str),
    Item(usize, String),
}

/// CHANGELOG.md, read once: its versions as written, the newest first.
pub fn releases() -> &'static [Release] {
    static RELEASES: std::sync::OnceLock<Vec<Release>> = std::sync::OnceLock::new();
    RELEASES.get_or_init(|| parse_changelog(include_str!("../CHANGELOG.md")))
}

pub fn parse_changelog(text: &'static str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("## ") {
            // "[0.36.0] - 2026-10-29"
            let (version, date) = head.split_once(" - ").unwrap_or((head, ""));
            releases.push(Release { version: version.trim().trim_matches(['[', ']']), date: date.trim(), lines: Vec::new() });
            continue;
        }
        let Some(release) = releases.last_mut() else { continue };
        if let Some(heading) = line.strip_prefix("### ") {
            release.lines.push(ChangeLine::Heading(heading.trim()));
        } else if let Some(item) = line.trim_start().strip_prefix("- ") {
            let depth = (line.len() - line.trim_start().len()) / 2;
            release.lines.push(ChangeLine::Item(depth, item.trim().to_owned()));
        } else if !line.trim().is_empty() {
            // A line going on with the item above.
            match release.lines.last_mut() {
                Some(ChangeLine::Item(_, text)) => {
                    text.push(' ');
                    text.push_str(line.trim());
                }
                _ => release.lines.push(ChangeLine::Item(0, line.trim().to_owned())),
            }
        }
    }
    // A section with nothing in it (« Unreleased » right after a release): not shown.
    releases.retain(|r| r.lines.iter().any(|l| matches!(l, ChangeLine::Item(..))));
    releases
}

