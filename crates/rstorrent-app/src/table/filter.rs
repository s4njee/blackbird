//! Sidebar filters and the name search (plan E5): what a row must match to be shown.

use serde::{Deserialize, Serialize};

use rstorrent_core::Status;
use rstorrent_core::store::{Cold, Hot, flag};

/// The Status section of the sidebar. `Completed` matches every complete torrent, seeding
/// or not (as in the design).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusFilter {
    Downloading,
    Seeding,
    Completed,
    Paused,
    Queued,
    Stalled,
    Errored,
    Checking,
}

impl StatusFilter {
    pub const ALL: [StatusFilter; 8] = [
        StatusFilter::Downloading,
        StatusFilter::Seeding,
        StatusFilter::Completed,
        StatusFilter::Paused,
        StatusFilter::Queued,
        StatusFilter::Stalled,
        StatusFilter::Errored,
        StatusFilter::Checking,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StatusFilter::Downloading => "Downloading",
            StatusFilter::Seeding => "Seeding",
            StatusFilter::Completed => "Completed",
            StatusFilter::Paused => "Paused",
            StatusFilter::Queued => "Queued",
            StatusFilter::Stalled => "Stalled",
            StatusFilter::Errored => "Errored",
            StatusFilter::Checking => "Checking",
        }
    }

    /// The status whose color the sidebar dot uses.
    pub fn status(self) -> Status {
        match self {
            StatusFilter::Downloading => Status::Downloading,
            StatusFilter::Seeding => Status::Seeding,
            StatusFilter::Completed => Status::Completed,
            StatusFilter::Paused => Status::Paused,
            StatusFilter::Queued => Status::Queued,
            StatusFilter::Stalled => Status::Stalled,
            StatusFilter::Errored => Status::Errored,
            StatusFilter::Checking => Status::Checking,
        }
    }

    pub fn matches(self, h: &Hot) -> bool {
        match self {
            StatusFilter::Completed => h.has(flag::COMPLETE),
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
