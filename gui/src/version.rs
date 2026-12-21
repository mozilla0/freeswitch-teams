//! Version und Änderungsprotokoll, beim Build aus CHANGELOG.md eingebettet.
//! Die oberste Version im Changelog ist die App-Version.

use serde::Serialize;
use serde_json::{json, Value};

const CHANGELOG: &str = include_str!("../../CHANGELOG.md");

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Commit und Build-Datum, beim Docker-Build gesetzt
pub const COMMIT: &str = match option_env!("GIT_COMMIT") {
    Some(c) => c,
    None => "dev",
};
pub const BUILD_DATE: &str = match option_env!("BUILD_DATE") {
    Some(d) => d,
    None => "",
};

#[derive(Serialize, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub date: String,
    pub sections: Vec<Section>,
}

/// Liest Einträge im Format «## [x.y.z] – JJJJ-MM-TT», «### Abschnitt», «- Punkt».
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("## [") {
            let Some((version, after)) = rest.split_once(']') else {
                continue;
            };
            let date = after.trim_start_matches([' ', '–', '-']).trim().to_string();
            releases.push(Release {
                version: version.to_string(),
                date,
                sections: Vec::new(),
            });
        } else if let Some(title) = line.strip_prefix("### ") {
            if let Some(r) = releases.last_mut() {
                r.sections.push(Section {
                    title: title.trim().to_string(),
                    items: Vec::new(),
                });
            }
        } else if let Some(item) = line.strip_prefix("- ") {
            if let Some(sec) = releases.last_mut().and_then(|r| r.sections.last_mut()) {
                sec.items.push(item.trim().to_string());
            }
        } else if line.starts_with("  ") && !line.trim().is_empty() {
            // Fortsetzungszeile eines Punktes
            if let Some(last) = releases
                .last_mut()
                .and_then(|r| r.sections.last_mut())
                .and_then(|s| s.items.last_mut())
            {
                last.push(' ');
                last.push_str(line.trim());
            }
        }
    }
    releases
}

pub fn info() -> Value {
    json!({
        "version": VERSION,
        "commit": COMMIT,
        "build_date": BUILD_DATE,
        "releases": parse(CHANGELOG),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_version_matches_cargo() {
        let releases = parse(CHANGELOG);
        assert!(!releases.is_empty(), "CHANGELOG.md ohne Einträge");
        assert_eq!(
            releases[0].version, VERSION,
            "Oberste Version im CHANGELOG.md muss der Cargo-Version entsprechen"
        );
    }

    /// Jede Zeile, die wie ein Versionskopf aussieht («… – JJJJ-MM-TT»), muss
    /// mit «## [x.y.z]» beginnen. Fehlt der Kopf, verschwindet die Version auf
    /// der Seite «Version» und ihre Punkte landen bei der Version darüber.
    #[test]
    fn every_release_has_header() {
        for (nr, line) in CHANGELOG.lines().enumerate() {
            let line = line.trim_end();
            let Some((_, date)) = line.rsplit_once(" – ") else {
                continue;
            };
            let is_date = date.len() == 10
                && date.chars().enumerate().all(|(i, c)| {
                    if i == 4 || i == 7 {
                        c == '-'
                    } else {
                        c.is_ascii_digit()
                    }
                });
            if is_date {
                assert!(
                    line.starts_with("## ["),
                    "CHANGELOG.md Zeile {}: Versionskopf «## [x.y.z]» fehlt: «{}»",
                    nr + 1,
                    line
                );
            }
        }
    }

    /// Versionen absteigend und ohne Doppel, damit kein Kopf verrutscht.
    #[test]
    fn releases_strictly_descending() {
        let num = |v: &str| -> Vec<u64> {
            v.split('.')
                .map(|p| p.parse().expect("Version x.y.z erwartet"))
                .collect()
        };
        let releases = parse(CHANGELOG);
        for pair in releases.windows(2) {
            assert!(
                num(&pair[0].version) > num(&pair[1].version),
                "CHANGELOG.md: {} steht vor {}, muss aber grösser sein",
                pair[0].version,
                pair[1].version
            );
        }
    }

    #[test]
    fn parses_sections() {
        let text = "# Changelog\n\n## [1.2.0] – 2026-12-18\n\n### Neu\n\n- Eins\n- Zwei\n  mit Fortsetzung\n\n### Behoben\n\n- Drei\n\n## [1.1.0] – 2026-12-01\n\n### Neu\n\n- Alt\n";
        let r = parse(text);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].version, "1.2.0");
        assert_eq!(r[0].date, "2026-12-18");
        assert_eq!(r[0].sections[0].items, vec!["Eins", "Zwei mit Fortsetzung"]);
        assert_eq!(r[0].sections[1].title, "Behoben");
    }
}
