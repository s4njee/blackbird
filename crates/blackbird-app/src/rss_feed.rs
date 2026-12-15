//! Desktop RSS/Atom parsing and transport. DNS is checked before dialing each request.
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use blackbird_core::torrent::{Magnet, TorrentInfo};
use blackbird_core::{AddRequest, AddSource, InfoHash};
use quick_xml::{Reader, events::Event};
use regex::{Regex, RegexBuilder};
use rtorrent_rpc::cmd::LoadOption;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::config::Config;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::Url;

const FEED_BYTES: usize = 2 << 20;
const TORRENT_BYTES: usize = 10 << 20;
pub(crate) const MAX_FEEDS: usize = 24;
pub(crate) const MAX_RULES: usize = 24;
pub(crate) const MAX_DOWNLOADS: usize = 10;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feed {
    pub id: String,
    pub server: String,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub interval: u64,
    pub include_existing: bool,
    pub private_network: bool,
    pub rules: Vec<Rule>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            id: String::new(),
            server: String::new(),
            name: String::new(),
            url: String::new(),
            enabled: false,
            interval: 15,
            include_existing: false,
            private_network: false,
            rules: vec![],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    pub regex: bool,
    pub include: String,
    pub exclude: String,
    pub destination: String,
    pub label: String,
    pub tags: String,
    pub start: bool,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            regex: false,
            include: String::new(),
            exclude: String::new(),
            destination: String::new(),
            label: String::new(),
            tags: String::new(),
            start: true,
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

impl Feed {
    pub fn validated(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        self.url = self.url.trim().to_owned();
        if !valid_name(&self.name) {
            return Err("Enter a feed name of up to 128 characters.".into());
        }
        http_url(&self.url)?;
        if !(5..=1440).contains(&self.interval) {
            return Err("Check interval must be 5–1440 minutes.".into());
        }
        if self.rules.len() > MAX_RULES {
            return Err(format!(
                "A subscription can have at most {MAX_RULES} rules."
            ));
        }
        let mut names = HashSet::new();
        for rule in &mut self.rules {
            rule.name = rule.name.trim().to_owned();
            if !valid_name(&rule.name) || !names.insert(rule.name.to_lowercase()) {
                return Err("Use a unique name for each rule.".into());
            }
            rule.destination = rule.destination.trim().to_owned();
            let dest = Path::new(&rule.destination);
            if !rule.destination.is_empty()
                && (!dest.is_absolute()
                    || rule.destination.chars().any(char::is_control)
                    || dest.components().any(|c| c == Component::ParentDir))
            {
                return Err(format!(
                    "Use an absolute rTorrent destination path in {}.",
                    rule.name
                ));
            }
            rule.label = rule.label.trim().to_owned();
            if rule.label.chars().any(char::is_control) {
                return Err("The label cannot contain control characters.".into());
            }
            let mut tags: Vec<_> = rule
                .tags
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect();
            tags.sort_by_cached_key(|v| (v.to_lowercase(), *v));
            tags.dedup();
            if tags.len() > 32
                || tags
                    .iter()
                    .any(|tag| tag.chars().count() > 64 || tag.chars().any(char::is_control))
            {
                return Err(
                    "Use up to 32 tags, each at most 64 characters with no control characters."
                        .into(),
                );
            }
            rule.tags = tags.join(",");
        }
        compile(&self.rules)?;
        Ok(self)
    }
}

fn http_url(raw: &str) -> Result<Url, String> {
    Url::parse(raw)
        .ok()
        .filter(|url| {
            raw.len() <= 4096
                && !raw.chars().any(char::is_control)
                && matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
        .ok_or_else(|| "Use an HTTP or HTTPS URL without embedded credentials.".into())
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_unspecified()
                && a != 0
                && a < 240
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 192 && b == 0 && c == 0)
                && !(a == 198 && (18..20).contains(&b))
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return public(v4.into());
            }
            let [a, b, c, _, _, _, _, _] = ip.segments();
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_unique_local()
                && !ip.is_unicast_link_local()
                && !(a == 0x64 && b == 0xff9b && (c == 0 || c == 1))
        }
    }
}

#[derive(Debug)]
struct AddressGuard(bool);
impl Resolver for AddressGuard {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let raw = DefaultResolver::default().resolve(uri, config, timeout)?;
        if self.0 {
            return Ok(raw);
        }
        let mut public_addresses = self.empty();
        for addr in raw.iter().copied().filter(|addr| public(addr.ip())) {
            public_addresses.push(addr);
        }
        if public_addresses.is_empty() {
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "private network",
            )));
        }
        Ok(public_addresses)
    }
}

fn retrieve(raw: &str, private: bool, max: usize, what: &str) -> Result<(Vec<u8>, Url), String> {
    use std::io::Read;
    let mut url = http_url(raw)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    for hop in 0..=3 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(format!("Fetching the {what} timed out."));
        }
        let agent = ureq::Agent::with_parts(
            Config::builder()
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(remaining))
                .build(),
            DefaultConnector::default(),
            AddressGuard(private),
        );
        let accept = if max == FEED_BYTES {
            "application/rss+xml, application/atom+xml, application/xml, text/xml"
        } else {
            "application/x-bittorrent"
        };
        let mut response = agent
            .get(url.as_str())
            .header("User-Agent", "Blackbird")
            .header("Accept", accept)
            .call()
            .map_err(|e| match e {
                ureq::Error::Io(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                    format!("Private-network access is blocked for this {what}.")
                }
                ureq::Error::Timeout(_) => format!("Fetching the {what} timed out."),
                _ => format!("Could not fetch the {what}. Check its URL and connectivity."),
            })?;
        let status = response.status();
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
            if hop == 3 {
                return Err("The server redirected too many times.".into());
            }
            let target = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .and_then(|target| url.join(target).ok())
                .ok_or("The redirect did not contain a valid URL.")?;
            url = http_url(target.as_str())?;
            continue;
        }
        if !status.is_success() {
            return Err(format!(
                "The {what} server answered HTTP {}.",
                status.as_u16()
            ));
        }
        let mut payload = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take((max + 1) as u64)
            .read_to_end(&mut payload)
            .map_err(|_| format!("Could not read the {what} response."))?;
        if payload.len() > max {
            return Err(format!("The {what} exceeds {} MiB.", max >> 20));
        }
        return Ok((payload, url));
    }
    unreachable!()
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub key: String,
    pub title: String,
    pub link: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Document {
    #[serde(rename = "@xml:base", alias = "@base")]
    base: String,
    #[serde(rename = "channel")]
    channels: Vec<Channel>,
    #[serde(rename = "entry")]
    entries: Vec<RawItem>,
    #[serde(rename = "item")]
    items: Vec<RawItem>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Channel {
    #[serde(rename = "@xml:base", alias = "@base")]
    base: String,
    #[serde(rename = "item")]
    items: Vec<RawItem>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct RawItem {
    #[serde(rename = "@xml:base", alias = "@base")]
    base: String,
    title: String,
    guid: String,
    id: String,
    #[serde(rename = "magnetURI")]
    magnet: String,
    #[serde(rename = "link")]
    links: Vec<Link>,
    #[serde(rename = "attr")]
    attrs: Vec<Attribute>,
    #[serde(rename = "enclosure")]
    enclosures: Vec<Link>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Attribute {
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "@value")]
    value: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Link {
    #[serde(rename = "@href")]
    href: String,
    #[serde(rename = "@url")]
    url: String,
    #[serde(rename = "@rel")]
    rel: String,
    #[serde(rename = "@type")]
    kind: String,
    #[serde(rename = "$text")]
    text: String,
}

fn join(base: &Url, target: &str) -> Option<Url> {
    let target = target.trim();
    if target.is_empty() || target.len() > 4096 || target.chars().any(char::is_control) {
        return None;
    }
    let mut url = base.join(target).ok()?;
    url.set_fragment(None);
    (url.username().is_empty()
        && url.password().is_none()
        && ((matches!(url.scheme(), "http" | "https") && url.host().is_some())
            || (url.scheme() == "magnet" && url.query().is_some())))
    .then_some(url)
}
fn base_url(base: &Url, next: &str) -> Url {
    join(base, next)
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .unwrap_or_else(|| base.clone())
}

fn choose(item: &RawItem, base: &Url) -> String {
    let (mut best, mut rank) = (String::new(), 0);
    let mut add = |raw: &str, mut weight| {
        let Some(url) = join(base, raw) else {
            return;
        };
        if url.scheme() == "magnet" {
            weight = 5;
        }
        if weight == 1 && url.path().to_ascii_lowercase().ends_with(".torrent") {
            weight = 3;
        }
        if weight > rank {
            best = url.into();
            rank = weight;
        }
    };
    add(&item.magnet, 0);
    for attr in &item.attrs {
        if matches!(
            attr.name.to_ascii_lowercase().as_str(),
            "magneturl" | "magneturi"
        ) && attr.value.trim().starts_with("magnet:")
        {
            add(&attr.value, 0);
        }
    }
    for link in &item.enclosures {
        add(
            &link.url,
            if link.kind.to_lowercase().contains("bittorrent") {
                4
            } else {
                2
            },
        );
    }
    for link in &item.links {
        let weight = if link.kind.to_lowercase().contains("bittorrent") {
            4
        } else if link.rel.eq_ignore_ascii_case("enclosure") {
            2
        } else {
            1
        };
        add(
            if link.href.is_empty() {
                &link.text
            } else {
                &link.href
            },
            weight,
        );
    }
    best
}

fn parse(raw: &[u8], base: &Url) -> Result<Vec<Item>, String> {
    let mut reader = Reader::from_reader(raw);
    let mut root = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                root =
                    Some(String::from_utf8_lossy(tag.local_name().as_ref()).to_ascii_lowercase());
                break;
            }
            Ok(Event::DocType(_)) => return Err("Feed document types are not supported.".into()),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut deserializer = quick_xml::de::Deserializer::from_reader(raw);
    deserializer.event_buffer_size(std::num::NonZeroUsize::new(64_000));
    let document = Document::deserialize(&mut deserializer)
        .map_err(|_| "The response is not readable RSS or Atom XML.")?;
    let base = base_url(base, &document.base);
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut add = |rows: Vec<RawItem>, parent: &Url| {
        for raw in rows {
            if items.len() >= 200 {
                break;
            }
            let title: String = raw
                .title
                .split(|c: char| c.is_control() || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(512)
                .collect();
            if title.is_empty() {
                continue;
            }
            let link = choose(&raw, &base_url(parent, &raw.base));
            let identity = [raw.guid.trim(), raw.id.trim(), &link, &title]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default();
            let hash = Sha256::digest(identity.as_bytes());
            let key: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
            if seen.insert(key.clone()) {
                items.push(Item { key, title, link });
            }
        }
    };
    match root.as_deref() {
        Some("rss") if !document.channels.is_empty() => {
            for channel in document.channels {
                add(channel.items, &base_url(&base, &channel.base));
            }
        }
        Some("rdf") => add(document.items, &base),
        Some("feed") => add(document.entries, &base),
        _ => return Err("The response is not an RSS or Atom feed.".into()),
    }
    Ok(items)
}

pub(crate) fn fetch(feed: &Feed) -> Result<Vec<Item>, String> {
    let (raw, base) = retrieve(&feed.url, feed.private_network, FEED_BYTES, "feed")?;
    parse(&raw, &base)
}

pub(crate) struct Matcher<'a> {
    rule: &'a Rule,
    in_words: Vec<String>,
    out_words: Vec<String>,
    include: Option<Regex>,
    exclude: Option<Regex>,
}

pub(crate) fn compile(rules: &[Rule]) -> Result<Vec<Matcher<'_>>, String> {
    let mut out = Vec::new();
    for rule in rules {
        if rule.include.trim().is_empty() || rule.include.len() > 512 || rule.exclude.len() > 512 {
            return Err(format!(
                "Rule {} needs an include pattern, with up to 512 characters per pattern.",
                rule.name
            ));
        }
        let parse = |part: &str| {
            RegexBuilder::new(part)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| format!("Invalid regular expression in {}: {e}", rule.name))
        };
        let (include, exclude) = if rule.regex {
            (
                Some(parse(&rule.include)?),
                if rule.exclude.is_empty() {
                    None
                } else {
                    Some(parse(&rule.exclude)?)
                },
            )
        } else {
            (None, None)
        };
        if rule.enabled {
            out.push(Matcher {
                rule,
                include,
                exclude,
                in_words: rule
                    .include
                    .to_lowercase()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
                out_words: rule
                    .exclude
                    .to_lowercase()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            });
        }
    }
    Ok(out)
}
pub(crate) fn matching<'a>(rules: &[Matcher<'a>], title: &str) -> Option<&'a Rule> {
    let lower = title.to_lowercase();
    rules
        .iter()
        .find(|m| {
            if let Some(regex) = &m.include {
                regex.is_match(title) && m.exclude.as_ref().is_none_or(|e| !e.is_match(title))
            } else {
                m.in_words.iter().all(|word| lower.contains(word))
                    && m.out_words.iter().all(|word| !lower.contains(word))
            }
        })
        .map(|m| m.rule)
}

#[derive(Clone)]
pub(crate) struct Preview {
    pub title: String,
    pub rule: Option<String>,
    pub can_download: bool,
}

pub(crate) fn preview(feed: &Feed) -> Result<Vec<Preview>, String> {
    let rules = compile(&feed.rules)?;
    Ok(fetch(feed)?
        .into_iter()
        .take(50)
        .map(|item| Preview {
            rule: matching(&rules, &item.title).map(|rule| rule.name.clone()),
            can_download: !item.link.is_empty(),
            title: item.title,
        })
        .collect())
}

pub(crate) enum Prepared {
    Download(InfoHash, AddRequest),
    Skipped(String),
    Failed(String),
}

pub(crate) fn prepare(item: &Item, rule: &Rule, feed: &Feed) -> Prepared {
    let (source, hash) = if item.link.is_empty() {
        return Prepared::Skipped("The entry has no torrent attachment or magnet link.".into());
    } else if item.link.starts_with("magnet:") {
        let Ok(magnet) = Magnet::parse(&item.link) else {
            return Prepared::Skipped("The magnet link is invalid.".into());
        };
        (
            AddSource::Uri {
                uri: item.link.clone(),
                hash: Some(magnet.hash),
            },
            magnet.hash,
        )
    } else {
        match retrieve(
            &item.link,
            feed.private_network,
            TORRENT_BYTES,
            "torrent attachment",
        ) {
            Ok((bytes, _)) => {
                let Ok(info) = TorrentInfo::parse(&bytes) else {
                    return Prepared::Skipped(
                        "The attachment did not contain a valid .torrent file.".into(),
                    );
                };
                (
                    AddSource::Torrent {
                        bytes,
                        hash: info.hash,
                    },
                    info.hash,
                )
            }
            Err(e) => return Prepared::Failed(e),
        }
    };
    let mut options = vec![LoadOption::Custom(
        "addtime".into(),
        blackbird_core::log::unix_now().to_string(),
    )];
    if !rule.destination.is_empty() {
        options.push(LoadOption::Directory(rule.destination.clone()));
    }
    if !rule.label.is_empty() {
        options.push(LoadOption::Label(rule.label.clone()));
    }
    if !rule.tags.is_empty() {
        options.push(LoadOption::Custom(
            "rstorrent.tags".into(),
            rule.tags.clone(),
        ));
    }
    Prepared::Download(
        hash,
        AddRequest {
            source,
            start: rule.start,
            options,
            priorities: vec![],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn rss_atom_and_torznab_choose_download_links() {
        let base = Url::parse("https://example.test/path/feed").unwrap();
        let rss = parse(
            br#"<rss version="2.0"><channel xml:base="/mirror/"><item><title>  Show   1080p </title><guid>id</guid><link>details.html</link><description>an episode</description><enclosure url="grab?x=1&amp;y=2" type="application/x-bittorrent"/></item><item><title>duplicate</title><guid>id</guid></item></channel></rss>"#,
            &base,
        ).unwrap();
        assert_eq!(rss.len(), 1);
        assert_eq!(rss[0].title, "Show 1080p");
        assert_eq!(rss[0].link, "https://example.test/mirror/grab?x=1&y=2");
        let atom = parse(
            br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>atom</id><title>Show</title><link href="view"/><summary>Details</summary><link rel="enclosure" href="file.torrent"/></entry></feed>"#,
            &base,
        ).unwrap();
        assert_eq!(atom[0].link, "https://example.test/path/file.torrent");
        let torznab = parse(
            br#"<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel><item><title>Show</title><torznab:attr name="magneturl" value="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"/></item></channel></rss>"#,
            &base,
        ).unwrap();
        assert!(torznab[0].link.starts_with("magnet:?xt="));
        assert!(parse(b"<!DOCTYPE rss><rss><channel/></rss>", &base).is_err());
    }

    #[test]
    fn ordered_rules_use_title_and_exclusions() {
        let hd = Rule {
            name: "HD".into(),
            include: "show 1080p".into(),
            exclude: "sample trailer".into(),
            ..Rule::default()
        };
        let any = Rule {
            name: "Any".into(),
            regex: true,
            include: r"^show\b".into(),
            ..Rule::default()
        };
        let rules = [hd, any];
        let matchers = compile(&rules).unwrap();
        assert_eq!(matching(&matchers, "SHOW S01 1080P").unwrap().name, "HD");
        assert_eq!(
            matching(&matchers, "Show 1080p SAMPLE").unwrap().name,
            "Any"
        );
        assert!(matching(&matchers, "The Show").is_none());
    }

    #[test]
    fn preview_blocks_private_addresses_by_default_and_resolves_after_redirect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/go", listener.local_addr().unwrap());
        let mut feed = Feed {
            url,
            ..Feed::default()
        };
        assert!(fetch(&feed).unwrap_err().contains("Private-network"));
        let server = std::thread::spawn(move || {
            for path in ["/go", "/new/feed"] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                let count = socket.read(&mut request).unwrap();
                assert!(
                    String::from_utf8_lossy(&request[..count]).starts_with(&format!("GET {path} "))
                );
                if path == "/go" {
                    socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /new/feed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    let body = "<rss><channel><item><title>Show S01</title><enclosure url=\"files/episode.torrent\"/></item></channel></rss>";
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            }
        });
        feed.private_network = true;
        let items = fetch(&feed).unwrap();
        assert!(items[0].link.ends_with("/new/files/episode.torrent"));
        server.join().unwrap();
    }
}
