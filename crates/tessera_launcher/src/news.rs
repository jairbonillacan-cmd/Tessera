const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

pub(super) struct Release {
    pub version: String,
    pub date: String,
    pub commit: Option<String>,
    pub stage: Option<String>,
    pub headline: Option<String>,
    pub summary: Option<String>,
    pub sections: Vec<Section>,
    search_text: String,
}

pub(super) struct Section {
    pub title: String,
    pub changes: Vec<Change>,
}

pub(super) struct Change {
    pub title: String,
    pub detail: String,
}

impl Release {
    pub fn matches(&self, query: &str) -> bool {
        search_key(query)
            .split_whitespace()
            .all(|word| self.search_text.contains(word))
    }

    pub fn is_current(&self, version: &str) -> bool {
        self.version.trim_start_matches('v') == version
    }
}

pub(super) fn read_releases() -> Vec<Release> {
    parse_releases(CHANGELOG)
}

// Read the release headings, sections and change bullets used by CHANGELOG.md.
fn parse_releases(markdown: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for line in markdown.lines().map(str::trim_end) {
        if let Some((version, metadata)) = version_heading(line) {
            let (date, notes) = metadata.split_once(' ').unwrap_or((metadata, ""));
            let commit = notes
                .strip_prefix("(`")
                .and_then(|notes| notes.split_once("`)"))
                .map(|(commit, _)| commit.to_owned());
            let title = notes
                .split_once("*(")
                .and_then(|(_, title)| title.strip_suffix(")*"))
                .map(plain_text);
            let (stage, headline) = match title.as_deref().and_then(|title| title.split_once(" · "))
            {
                Some((stage, headline))
                    if stage.starts_with("En integración") || stage == "Integrada" =>
                {
                    (Some(stage.to_owned()), Some(headline.to_owned()))
                }
                _ => (None, title),
            };
            releases.push(Release {
                version: version.to_owned(),
                date: date.to_owned(),
                commit,
                stage,
                headline,
                summary: None,
                sections: Vec::new(),
                search_text: plain_text(line),
            });
            continue;
        }
        let Some(release) = releases.last_mut() else {
            continue;
        };
        if let Some(summary) = line.strip_prefix("> ") {
            let summary = plain_text(summary);
            let text = release.summary.get_or_insert_with(String::new);
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&summary);
        } else if let Some(title) = line.strip_prefix("### ") {
            release.sections.push(Section {
                title: plain_text(title),
                changes: Vec::new(),
            });
        } else if let Some(change) = line.strip_prefix("- ") {
            let (title, detail) = change
                .strip_prefix("**")
                .and_then(|change| change.split_once("**: "))
                .unwrap_or((change, ""));
            if release.sections.is_empty() {
                release.sections.push(Section {
                    title: String::new(),
                    changes: Vec::new(),
                });
            }
            if let Some(section) = release.sections.last_mut() {
                section.changes.push(Change {
                    title: plain_text(title),
                    detail: plain_text(detail),
                });
            }
        }
        release.search_text.push(' ');
        release.search_text.push_str(&plain_text(line));
    }
    for release in &mut releases {
        release.search_text = search_key(&release.search_text);
    }
    releases
}

pub(super) fn version_heading(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix("## [")?.split_once("] — ")
}

fn plain_text(markdown: &str) -> String {
    markdown.replace(['*', '`'], "")
}

fn search_key(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|character| match character {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            _ => character,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_news_includes_every_version_and_the_current_build() {
        let releases = read_releases();
        assert_eq!(
            releases.len(),
            CHANGELOG
                .lines()
                .filter(|line| line.starts_with("## [v"))
                .count()
        );
        assert!(
            releases
                .iter()
                .any(|release| release.is_current(devand_core::ENGINE_VERSION))
        );
        assert!(releases.iter().all(|release| !release.sections.is_empty()));
    }

    #[test]
    fn news_search_combines_version_section_and_change_without_accents() {
        let releases = parse_releases(
            "## [v1.2] — 2026-11-28 (`abcd`) *(Actualización)*\r\n\
             > **Nota:** Mundo nuevo\r\n\
             ### Físicas\r\n\
             - **Cámara (`F3`)**: Giro fluido.\r\n\
             ## [v1.1] — 2026-11-27\r\n\
             ### Audio\r\n\
             - Otra mejora.",
        );
        let release = &releases[0];
        assert_eq!(release.headline.as_deref(), Some("Actualización"));
        assert_eq!(release.summary.as_deref(), Some("Nota: Mundo nuevo"));
        assert_eq!(release.sections[0].changes[0].title, "Cámara (F3)");
        assert!(release.matches("  v1.2  FISICAS   giro "));
        assert!(!release.matches("v1.2 Audio"));
        assert!(releases[1].matches("otra mejora"));
    }
}
