//! What the About screen shows: the version of the running build, the texts that are built into
//! the app, and the places outside it.
//!
//! The window names a link or a document by its ID. It never sends an address, and Rust opens
//! only the addresses written here.

use crate::dto::{AboutDocument, AboutInfo, DocumentId, ErrorCode, IpcError, LinkId};

/// The name on the brand panel. A development run shows it too: the title of its window and
/// the sample banner say what kind of build it is.
pub const APP_NAME: &str = "SpiderCleaner";

/// True since the GitHub repository and its pages exist (2026-12-25). While it is false no link
/// is listed and none can be opened, so About shows no row that leads nowhere.
pub const REPOSITORY_PUBLISHED: bool = true;

const REPOSITORY: &str = "https://github.com/Fahed-Alhammadi/SpiderCleaner";
const PAGES: &str = "https://fahed-alhammadi.github.io/SpiderCleaner";

/// Every link the app knows, in the order of the About screen.
pub const LINKS: [LinkId; 6] = [
    LinkId::Help,
    LinkId::Feedback,
    LinkId::Website,
    LinkId::Source,
    LinkId::Privacy,
    LinkId::Releases,
];

/// The address of a link, whether or not it may be shown yet.
pub fn address(link: LinkId) -> String {
    match link {
        LinkId::Help => format!("{REPOSITORY}/blob/main/SUPPORT.md"),
        LinkId::Feedback => format!("{REPOSITORY}/issues"),
        LinkId::Website => format!("{PAGES}/"),
        LinkId::Source => REPOSITORY.to_owned(),
        LinkId::Privacy => format!("{PAGES}/privacy.html"),
        LinkId::Releases => format!("{REPOSITORY}/releases/latest"),
    }
}

/// The links that lead somewhere today.
pub fn links(published: bool) -> Vec<LinkId> {
    if published {
        LINKS.to_vec()
    } else {
        Vec::new()
    }
}

/// The address to open, or `link-unavailable` while the link leads nowhere.
pub fn link_to_open(link: LinkId, published: bool) -> Result<String, IpcError> {
    if links(published).contains(&link) {
        Ok(address(link))
    } else {
        Err(IpcError::new(
            ErrorCode::LinkUnavailable,
            "this link has no destination yet",
        ))
    }
}

/// The texts that are bundled.
pub const DOCUMENTS: [DocumentId; 3] = [
    DocumentId::License,
    DocumentId::WhatsNew,
    DocumentId::ThirdParty,
];

const LICENSE: &str = include_str!("../../../LICENSE");
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");
/// Every package of other people in the shipped app, with its license and the license texts.
/// Written by `scripts/third-party-notices.mjs`; CI fails when it does not fit the lock files.
const THIRD_PARTY: &str = include_str!("../THIRD-PARTY-NOTICES.txt");

/// A bundled text. `version` is the version of the running build: "What's new" shows the
/// entry of the changelog for it.
pub fn document(document: DocumentId, version: &str) -> Result<AboutDocument, IpcError> {
    let text = match document {
        DocumentId::License => LICENSE.to_owned(),
        DocumentId::WhatsNew => whats_new(CHANGELOG, version),
        DocumentId::ThirdParty => THIRD_PARTY.to_owned(),
    };
    Ok(AboutDocument { document, text })
}

/// What "What's new" shows: the entry of the changelog for `version`, as plain text.
///
/// The changelog is a Markdown file and the window shows plain text. So the entry is cut out
/// and its Markdown signs are taken away here. A build whose version has no entry yet (work
/// on the next version) shows the part "Unreleased", and the whole text if that is missing too.
pub fn whats_new(changelog: &str, version: &str) -> String {
    let entry = entry_of(changelog, version)
        .or_else(|| entry_of(changelog, "Unreleased"))
        .unwrap_or(changelog);
    plain_text(entry)
}

/// The part of a changelog below the heading `## <name>`, with that heading, up to the next
/// heading of the same level. The heading may carry brackets and a date: `## [1.2.0] - 2027-01-05`.
fn entry_of<'a>(changelog: &'a str, name: &str) -> Option<&'a str> {
    let mut start = None;
    let mut offset = 0;
    for line in changelog.split_inclusive('\n') {
        if let Some(title) = line.strip_prefix("## ") {
            if let Some(start) = start {
                return Some(&changelog[start..offset]);
            }
            let title = title.trim().trim_start_matches('[');
            let rest = title.strip_prefix(name).or_else(|| {
                (title.len() >= name.len() && title[..name.len()].eq_ignore_ascii_case(name))
                    .then(|| &title[name.len()..])
            });
            // "1.2.0" must not match "1.2.01" or "1.2.0-rc1".
            if rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([']', ' '])) {
                start = Some(offset);
            }
        }
        offset += line.len();
    }
    start.map(|start| &changelog[start..])
}

/// Markdown as the changelog uses it, to plain text: headings without their signs, list items
/// with a bullet, a paragraph on one line, no bold or code signs, a link as its words.
fn plain_text(markdown: &str) -> String {
    let mut blocks: Vec<String> = Vec::new();
    // True while the next line of text continues the last block.
    let mut open = false;
    for line in markdown.lines() {
        let text = line.trim();
        if text.is_empty() {
            open = false;
            continue;
        }
        let heading = text.trim_start_matches('#');
        if heading.len() < text.len() && heading.starts_with(' ') {
            // A version in brackets is a link in the file. Here it is only the version.
            blocks.push(inline(heading.trim()).replace(['[', ']'], ""));
            open = false;
        } else if let Some(item) = text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
            blocks.push(format!("\u{2022} {}", inline(item.trim())));
            open = true;
        } else if open && let Some(last) = blocks.last_mut() {
            last.push(' ');
            last.push_str(&inline(text));
        } else {
            blocks.push(inline(text));
            open = true;
        }
    }
    // A blank line between blocks, but list items stay together.
    let mut out = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            let both_items =
                block.starts_with('\u{2022}') && blocks[index - 1].starts_with('\u{2022}');
            out.push_str(if both_items { "\n" } else { "\n\n" });
        }
        out.push_str(block);
    }
    out.push('\n');
    out
}

/// The signs inside a line: `**bold**`, `` `code` `` and `[words](address)`.
fn inline(text: &str) -> String {
    let text = text.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|close| {
            let end = after[close + 2..].find(')')?;
            Some((close, close + 2 + end))
        });
        match link {
            Some((close, end)) if !after[..close].contains('[') => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The version comes from the running build. It has no build number.
pub fn info(name: &str, major: u64, minor: u64, patch: u64, now_unix_ms: u64) -> AboutInfo {
    AboutInfo {
        name: name.to_owned(),
        version: format!("{major}.{minor}.{patch}"),
        // No tagline is approved.
        tagline: None,
        license_name: String::from("MIT"),
        year: year_of(now_unix_ms),
        links: links(REPOSITORY_PUBLISHED),
        documents: DOCUMENTS.to_vec(),
    }
}

/// The year of a time in UTC, for the copyright line.
pub fn year_of(unix_ms: u64) -> i32 {
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm), year only.
    let days = i64::try_from(unix_ms / 86_400_000).unwrap_or(0);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let year = year_of_era + era * 400 + i64::from(month_index >= 10);
    i32::try_from(year).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_is_listed_and_opens_now_that_the_repository_exists() {
        // The repository and its pages exist. Change this test together with the switch.
        const { assert!(REPOSITORY_PUBLISHED) };
        let info = info("SpiderCleaner", 0, 1, 0, 1_798_100_000_000);
        assert_eq!(info.links, LINKS);
        for link in LINKS {
            assert_eq!(
                link_to_open(link, REPOSITORY_PUBLISHED).unwrap(),
                address(link)
            );
        }
    }

    #[test]
    fn with_the_switch_off_no_link_is_listed_or_opened() {
        assert!(links(false).is_empty());
        for link in LINKS {
            let refused = link_to_open(link, false).unwrap_err();
            assert_eq!(refused.code, ErrorCode::LinkUnavailable);
        }
    }

    #[test]
    fn the_addresses_are_the_ones_that_exist() {
        let repository = "https://github.com/Fahed-Alhammadi/SpiderCleaner";
        let pages = "https://fahed-alhammadi.github.io/SpiderCleaner";
        assert_eq!(
            address(LinkId::Help),
            format!("{repository}/blob/main/SUPPORT.md")
        );
        assert_eq!(address(LinkId::Feedback), format!("{repository}/issues"));
        assert_eq!(address(LinkId::Website), format!("{pages}/"));
        assert_eq!(address(LinkId::Source), repository);
        assert_eq!(address(LinkId::Privacy), format!("{pages}/privacy.html"));
        assert_eq!(
            address(LinkId::Releases),
            format!("{repository}/releases/latest")
        );
    }

    #[test]
    fn every_address_is_https_on_github_or_the_projects_pages() {
        for link in LINKS {
            let address = link_to_open(link, true).unwrap();
            let url = tauri::Url::parse(&address).unwrap();
            assert_eq!(url.scheme(), "https", "{address}");
            let host = url.host_str().unwrap();
            assert!(
                host == "github.com" || host == "fahed-alhammadi.github.io",
                "{address}"
            );
            assert!(url.path().contains("/SpiderCleaner"), "{address}");
            assert!(url.query().is_none() && url.username().is_empty());
        }
    }

    #[test]
    fn about_reads_the_version_and_the_year_and_has_no_tagline() {
        let info = info("SpiderCleaner", 1, 2, 3, 1_798_100_000_000);
        assert_eq!(info.name, "SpiderCleaner");
        assert_eq!(info.version, "1.2.3");
        assert_eq!(info.tagline, None);
        assert_eq!(info.license_name, "MIT");
        assert_eq!(info.year, 2026);
        assert_eq!(
            info.documents,
            [
                DocumentId::License,
                DocumentId::WhatsNew,
                DocumentId::ThirdParty
            ]
        );
    }

    #[test]
    fn the_year_turns_at_midnight_utc() {
        assert_eq!(year_of(0), 1970);
        assert_eq!(year_of(1_798_761_599_999), 2026); // 2026-12-31 23:59:59.999
        assert_eq!(year_of(1_798_761_600_000), 2027); // 2027-01-01 00:00:00
        assert_eq!(year_of(951_782_400_000), 2000); // 2000-02-29
        assert_eq!(year_of(4_102_444_800_000), 2100);
    }

    #[test]
    fn the_bundled_texts_are_the_projects_own_files() {
        let license = document(DocumentId::License, "0.1.0").unwrap();
        assert_eq!(license.document, DocumentId::License);
        assert!(license.text.starts_with("MIT License"));
        assert!(license.text.contains("Fahed Alhammadi"));
        let news = document(DocumentId::WhatsNew, env!("CARGO_PKG_VERSION")).unwrap();
        // Plain text: no sign of Markdown is left, and it is one entry, not the whole file.
        assert!(!news.text.trim().is_empty());
        for sign in ["# ", "**", "`", "](", "\n- "] {
            assert!(!news.text.contains(sign), "{sign:?} in {}", news.text);
        }
        assert!(!news.text.contains("All notable changes"));
        // The notices name the packages the app is built from, and carry their license texts.
        let notices = document(DocumentId::ThirdParty, "0.1.0").unwrap();
        assert!(
            notices
                .text
                .starts_with("Third-party notices for SpiderCleaner")
        );
        for part in [
            "\ntauri ",
            "\nreact ",
            "\ncap-std ",
            "License texts",
            "Apache License",
            "MIT License",
        ] {
            assert!(notices.text.contains(part), "{part:?} is missing");
        }
    }

    #[test]
    fn whats_new_of_the_first_release_is_its_own_entry_of_the_real_changelog() {
        // The real file, not a sample: the entry of 0.1.0 is found, and it is not the fallback.
        let news = whats_new(CHANGELOG, "0.1.0");
        assert!(news.starts_with("0.1.0 ("), "{news}");
        assert!(news.contains("\n\nThe first version: "), "{news}");
        assert!(news.contains("Known limits:"));
        assert!(!news.contains("Unreleased"));
    }

    #[test]
    fn whats_new_of_this_version_is_its_own_entry_of_the_real_changelog() {
        // The version this build carries has an entry, so "What's new" is never the fallback.
        let version = env!("CARGO_PKG_VERSION");
        let news = whats_new(CHANGELOG, version);
        assert!(news.starts_with(&format!("{version} (")), "{news}");
        assert!(!news.contains("Unreleased"));
        // 0.2.0: the summary line, and the older entry is not part of it.
        let second = whats_new(CHANGELOG, "0.2.0");
        assert!(
            second.contains("\n\nEvery application shows its own icon and its size, "),
            "{second}"
        );
        assert!(!second.contains("The first version: "));
        // 0.2.1: what the person must know before the update is part of it.
        let third = whats_new(CHANGELOG, "0.2.1");
        assert!(third.contains("Before you update (macOS)."), "{third}");
        assert!(!third.contains("Every application shows its own icon and its size, "));
        // 0.2.2: the entry of a correction stands alone.
        let fourth = whats_new(CHANGELOG, "0.2.2");
        assert!(
            fourth.contains("On macOS the applications show their own icons."),
            "{fourth}"
        );
        assert!(!fourth.contains("Before you update (macOS)."));
    }

    const CHANGES: &str = "# Changelog\n\nAll notable changes, newest first.\n\n\
        ## Unreleased\n\nNot out yet.\n\n\
        ## [1.2.0] - 2027-01-05\n\n**Before you update:** read `this`.\n\n### Added\n\n\
        - A list of applications,\n  on two lines.\n- See the [guide](https://example.com/g).\n\n\
        ## 1.1.0\n\n- Older.\n";

    #[test]
    fn whats_new_is_the_entry_of_the_running_version_as_plain_text() {
        assert_eq!(
            whats_new(CHANGES, "1.2.0"),
            "1.2.0 - 2027-01-05\n\nBefore you update: read this.\n\nAdded\n\n\
             \u{2022} A list of applications, on two lines.\n\u{2022} See the guide.\n"
        );
        // The last entry runs to the end of the file.
        assert_eq!(whats_new(CHANGES, "1.1.0"), "1.1.0\n\n\u{2022} Older.\n");
        // A version is matched whole.
        assert_eq!(whats_new(CHANGES, "1.2"), "Unreleased\n\nNot out yet.\n");
        assert_eq!(
            whats_new(CHANGES, "1.1.0-rc1"),
            "Unreleased\n\nNot out yet.\n"
        );
    }

    #[test]
    fn before_a_release_whats_new_is_the_unreleased_part_and_else_the_whole_text() {
        assert_eq!(whats_new(CHANGES, "9.9.9"), "Unreleased\n\nNot out yet.\n");
        assert_eq!(
            whats_new("# Changelog\n\nJust words [and a bracket.\n", "1.0.0"),
            "Changelog\n\nJust words [and a bracket.\n"
        );
    }
}
