//! Sidebar filters and the name search (plan E5): what a row must match to be shown.

use serde::{Deserialize, Serialize};

use blackbird_core::Status;
use blackbird_core::store::{Cold, Hot, flag};

/// The Library section of the source list (frame 2a), grouping the canonical statuses as
/// plan §4.5 does: Downloading takes stalled torrents too, and Paused takes queued and
/// finished-and-stopped ones. Filters saved under the v1 names load into their group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusFilter {
    #[serde(alias = "stalled")]
    Downloading,
    Seeding,
    #[serde(alias = "completed", alias = "queued")]
    Paused,
    Checking,
    Errored,
}

impl StatusFilter {
    pub const ALL: [StatusFilter; 5] = [
        StatusFilter::Downloading,
        StatusFilter::Seeding,
        StatusFilter::Paused,
        StatusFilter::Checking,
        StatusFilter::Errored,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StatusFilter::Downloading => "Downloading",
            StatusFilter::Seeding => "Seeding",
            StatusFilter::Paused => "Paused",
            StatusFilter::Checking => "Checking",
            StatusFilter::Errored => "Errors",
        }
    }

    /// The Library glyph (an icon in `assets/icons`).
    pub fn icon(self) -> &'static str {
        match self {
            StatusFilter::Downloading => "triangle-down",
            StatusFilter::Seeding => "triangle-up",
            StatusFilter::Paused => "pause",
            StatusFilter::Checking => "refresh",
            StatusFilter::Errored => "alert",
        }
    }

    /// The status whose color stands for the group.
    pub fn status(self) -> Status {
        match self {
            StatusFilter::Downloading => Status::Downloading,
            StatusFilter::Seeding => Status::Seeding,
            StatusFilter::Paused => Status::Paused,
            StatusFilter::Checking => Status::Checking,
            StatusFilter::Errored => Status::Errored,
        }
    }

    pub fn matches(self, h: &Hot) -> bool {
        match self {
            StatusFilter::Downloading => matches!(h.status, Status::Downloading | Status::Stalled),
            StatusFilter::Paused => {
                matches!(
                    h.status,
                    Status::Paused | Status::Queued | Status::Completed
                )
            }
            other => h.status == other.status(),
        }
    }
}

/// The Trackers section: a tracker group, or torrents whose trackers all fail.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerFilter {
    Group(String),
    Failing,
}

/// One selection per section; sections combine with AND (E5.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub status: Option<StatusFilter>,
    pub category: Option<String>,
    pub tracker: Option<TrackerFilter>,
    pub query: String,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.status.is_none()
            && self.category.is_none()
            && self.tracker.is_none()
            && self.query.trim().is_empty()
    }
}

/// A parsed search: name terms plus `tracker:`, `cat:`, `path:`, `hash:` terms, all
/// lower-cased (hash upper-cased), all required (E5.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub name: Vec<String>,
    pub tracker: Vec<String>,
    pub category: Vec<String>,
    pub path: Vec<String>,
    pub hash: Vec<String>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut q = Query::default();
        for term in text.split_whitespace() {
            let (key, value) = match term.split_once(':') {
                Some((k, v)) if !v.is_empty() => (k.to_ascii_lowercase(), v),
                _ => (String::new(), term),
            };
            match key.as_str() {
                "tracker" | "tr" => q.tracker.push(value.to_lowercase()),
                "cat" | "category" | "label" => q.category.push(value.to_lowercase()),
                "path" | "dir" => q.path.push(value.to_lowercase()),
                "hash" => q.hash.push(value.to_uppercase()),
                _ => q.name.push(term.to_lowercase()),
            }
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
            && self.tracker.is_empty()
            && self.category.is_empty()
            && self.path.is_empty()
            && self.hash.is_empty()
    }
}

/// Pre-lowered text a row is searched by, kept in its `RowView`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchKeys {
    pub name: String,
    pub tracker: String,
    pub category: String,
    pub path: String,
    pub hash: String,
    /// The tracker group shown in the sidebar.
    pub group: String,
}

impl SearchKeys {
    pub fn build(c: &Cold, collapse: bool) -> Self {
        SearchKeys {
            name: c.name.to_lowercase(),
            tracker: c
                .trackers
                .iter()
                .map(|t| t.to_lowercase())
                .collect::<Vec<_>>()
                .join(" "),
            category: c.category.to_lowercase(),
            path: c.directory.to_lowercase(),
            hash: c.hash.to_string(),
            group: tracker_group(&c.tracker_host, collapse),
        }
    }
}

/// Everything the visible order is filtered by, compiled once per filter change.
#[derive(Debug, Clone, Default)]
pub struct Compiled {
    pub status: Option<StatusFilter>,
    pub category: Option<String>,
    pub tracker: Option<TrackerFilter>,
    pub query: Query,
}

impl Compiled {
    pub fn new(f: &Filter) -> Self {
        Compiled {
            status: f.status,
            category: f.category.clone(),
            tracker: f.tracker.clone(),
            query: Query::parse(&f.query),
        }
    }

    pub fn status_ok(&self, h: &Hot) -> bool {
        self.status.is_none_or(|s| s.matches(h))
    }

    pub fn category_ok(&self, c: &Cold) -> bool {
        self.category
            .as_deref()
            .is_none_or(|cat| *c.category == *cat)
    }

    pub fn tracker_ok(&self, h: &Hot, k: &SearchKeys) -> bool {
        match &self.tracker {
            None => true,
            Some(TrackerFilter::Failing) => h.has(flag::TRACKERS_FAILING),
            Some(TrackerFilter::Group(g)) => k.group == *g,
        }
    }

    pub fn query_ok(&self, k: &SearchKeys) -> bool {
        let q = &self.query;
        q.name.iter().all(|t| k.name.contains(t.as_str()))
            && q.tracker.iter().all(|t| k.tracker.contains(t.as_str()))
            && q.category.iter().all(|t| k.category.contains(t.as_str()))
            && q.path.iter().all(|t| k.path.contains(t.as_str()))
            && q.hash.iter().all(|t| k.hash.starts_with(t.as_str()))
    }

    pub fn matches(&self, h: &Hot, c: &Cold, k: &SearchKeys) -> bool {
        self.status_ok(h) && self.category_ok(c) && self.tracker_ok(h, k) && self.query_ok(k)
    }
}

/// Two-label public suffixes under country codes, for collapsing tracker subdomains.
const SECOND_LEVEL: &[&str] = &[
    "co", "com", "net", "org", "gov", "ac", "edu", "or", "ne", "go",
];

/// The sidebar group for a tracker host: its registrable domain when `collapse` is on
/// (`bt1.archive.org` → `archive.org`, `tracker.example.co.uk` → `example.co.uk`), else the
/// host itself. IP addresses are never collapsed (E5.3).
pub fn tracker_group(host: &str, collapse: bool) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if !collapse || host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host;
    }
    let n = labels.len();
    let keep = if labels[n - 1].len() == 2 && SECOND_LEVEL.contains(&labels[n - 2]) {
        3
    } else {
        2
    };
    labels[n.saturating_sub(keep)..].join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Filters saved under v1's finer statuses load into their Library group (E24.2).
    #[test]
    fn v1_status_filters_load_into_groups() {
        for (saved, group) in [
            ("stalled", StatusFilter::Downloading),
            ("completed", StatusFilter::Paused),
            ("queued", StatusFilter::Paused),
            ("errored", StatusFilter::Errored),
        ] {
            let f: Filter = toml::from_str(&format!("status = \"{saved}\"")).unwrap();
            assert_eq!(f.status, Some(group), "{saved}");
        }
    }

    #[test]
    fn query_parsing() {
        let q = Query::parse("Ubuntu  tracker:Archive cat:linux hash:0abc path:/mnt  desk");
        assert_eq!(q.name, vec!["ubuntu", "desk"]);
        assert_eq!(
            (
                q.tracker[0].as_str(),
                q.category[0].as_str(),
                q.hash[0].as_str(),
                q.path[0].as_str()
            ),
            ("archive", "linux", "0ABC", "/mnt")
        );
        assert!(Query::parse("   ").is_empty());
        // A bare `key:` is a name term.
        assert_eq!(Query::parse("tracker:").name, vec!["tracker:"]);
    }

    #[test]
    fn grouping() {
        assert_eq!(tracker_group("bt1.archive.org", true), "archive.org");
        assert_eq!(
            tracker_group("tracker.opentrackr.org", true),
            "opentrackr.org"
        );
        assert_eq!(
            tracker_group("tracker.example.co.uk", true),
            "example.co.uk"
        );
        assert_eq!(
            tracker_group("academictorrents.com", true),
            "academictorrents.com"
        );
        assert_eq!(tracker_group("bt1.archive.org", false), "bt1.archive.org");
        assert_eq!(tracker_group("10.0.0.5", true), "10.0.0.5");
        assert_eq!(tracker_group("", true), "");
    }
}
