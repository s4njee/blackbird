use super::*;
use crate::rss_feed::{Feed, MAX_FEEDS, MAX_RULES, Preview, Rule};
use crate::shell::rss_runtime::{FeedStatus, Outcome};
use crate::shell::support_view::time;

const FEED_FIELDS: [(&str, &str); 3] = [
    ("rss_name", "Feed name"),
    ("rss_url", "Feed URL"),
    ("rss_interval", "Check interval (minutes)"),
];
const RULE_FIELDS: [(&str, &str); 6] = [
    ("rss_rule_name", "Rule name"),
    ("rss_include", "Include"),
    ("rss_exclude", "Exclude"),
    ("rss_destination", "Destination (rTorrent path)"),
    ("rss_label", "Label"),
    ("rss_tags", "Tags (comma-separated)"),
];

#[derive(Default)]
pub(super) struct Editor {
    feeds: Vec<Feed>,
    selected: Option<usize>,
    rule: Option<usize>,
    interval: String,
    status: HashMap<String, FeedStatus>,
    history: Vec<Outcome>,
    state_error: Option<String>,
    message: Option<String>,
    preview: Option<Vec<Preview>>,
    revision: u64,
    dirty: bool,
    busy: bool,
    testing: bool,
}

impl Editor {
    pub(super) fn from_state(feeds: Vec<Feed>, server: &str) -> Self {
        let selected = feeds.iter().position(|feed| feed.server == server);
        let rule = selected.filter(|i| !feeds[*i].rules.is_empty()).map(|_| 0);
        let interval = selected.map_or("15".into(), |i| feeds[i].interval.to_string());
        Self {
            feeds,
            selected,
            rule,
            interval,
            ..Self::default()
        }
    }

    fn selected_feed(&self) -> Option<&Feed> {
        self.selected.and_then(|i| self.feeds.get(i))
    }
    fn edited(&mut self) {
        self.dirty = true;
        self.invalidate_preview();
    }
    fn invalidate_preview(&mut self) {
        self.revision += 1;
        self.preview = None;
        self.testing = false;
        self.message = None;
    }
}

impl SettingsWindow {
    fn hydrate_rss(&mut self, cx: &mut Context<Self>) {
        let values = if let Some(feed) = self.rss.selected_feed() {
            let rule = self
                .rss
                .rule
                .and_then(|i| feed.rules.get(i))
                .cloned()
                .unwrap_or_default();
            [
                feed.name.clone(),
                feed.url.clone(),
                self.rss.interval.clone(),
                rule.name,
                rule.include,
                rule.exclude,
                rule.destination,
                rule.label,
                rule.tags,
            ]
        } else {
            std::array::from_fn(|_| String::new())
        };
        for ((field, _), value) in FEED_FIELDS.into_iter().chain(RULE_FIELDS).zip(values) {
            if let Some(field) = self.fields.get(field) {
                field.update(cx, |f, cx| f.set_value(value, cx));
            }
        }
    }

    fn select_rss(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.rss.selected = index;
        self.rss.rule = self
            .rss
            .selected_feed()
            .filter(|f| !f.rules.is_empty())
            .map(|_| 0);
        self.rss.interval = self
            .rss
            .selected_feed()
            .map_or("15".into(), |f| f.interval.to_string());
        self.rss.invalidate_preview();
        self.hydrate_rss(cx);
        cx.notify();
    }

    pub(super) fn open_rss_settings(&mut self, cx: &mut Context<Self>) {
        self.hydrate_rss(cx);
        cx.emit(SettingsEvent::RefreshRSSStatus);
        cx.notify();
    }

    pub(super) fn rss_input(&mut self, field: &str, value: &str, cx: &mut Context<Self>) {
        let Some(feed) = self.rss.selected.and_then(|i| self.rss.feeds.get_mut(i)) else {
            return;
        };
        let target = match field {
            "rss_name" => &mut feed.name,
            "rss_url" => &mut feed.url,
            "rss_interval" => {
                self.rss.interval = value.to_owned();
                // Zero is invalid and preserves the fact that this draft needs correction.
                feed.interval = value.trim().parse().unwrap_or(0);
                self.rss.edited();
                cx.notify();
                return;
            }
            _ => {
                let Some(rule) = self.rss.rule.and_then(|i| feed.rules.get_mut(i)) else {
                    return;
                };
                match field {
                    "rss_rule_name" => &mut rule.name,
                    "rss_include" => &mut rule.include,
                    "rss_exclude" => &mut rule.exclude,
                    "rss_destination" => &mut rule.destination,
                    "rss_label" => &mut rule.label,
                    "rss_tags" => &mut rule.tags,
                    _ => return,
                }
            }
        };
        *target = value.into();
        self.rss.edited();
        cx.notify();
    }

    pub(crate) fn set_rss_status(
        &mut self,
        status: HashMap<String, FeedStatus>,
        history: Vec<Outcome>,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.rss.status = status;
        self.rss.history = history;
        self.rss.state_error = error;
        cx.notify();
    }
    pub(crate) fn rss_notice(&mut self, message: &str, cx: &mut Context<Self>) {
        self.rss.message = Some(message.to_owned());
        cx.notify();
    }
    pub(crate) fn rss_saved(&mut self, result: Result<Vec<Feed>, String>, cx: &mut Context<Self>) {
        self.rss.busy = false;
        match result {
            Ok(feeds) => {
                let previous = self.rss.selected_feed().map(|f| f.id.clone());
                self.state.rss_feeds = feeds.clone();
                self.rss.feeds = feeds;
                self.rss.dirty = false;
                let selected = previous
                    .and_then(|id| self.rss.feeds.iter().position(|f| f.id == id))
                    .or_else(|| self.rss.feeds.iter().position(|f| f.server == self.profile));
                self.select_rss(selected, cx);
                self.rss.notice_saved();
            }
            Err(error) => self.rss.message = Some(error),
        }
        cx.notify();
    }
    pub(crate) fn set_rss_preview(
        &mut self,
        revision: u64,
        result: Result<Vec<Preview>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.rss.revision != revision {
            return;
        }
        self.rss.testing = false;
        match result {
            Ok(preview) => {
                self.rss.preview = Some(preview);
                self.rss.message = None;
            }
            Err(error) => self.rss.message = Some(error),
        }
        cx.notify();
    }

    fn save_rss_editor(&mut self, cx: &mut Context<Self>) {
        if !self.rss.dirty || self.rss.busy {
            return;
        }
        let valid = self
            .rss
            .feeds
            .iter()
            .cloned()
            .map(Feed::validated)
            .collect::<Result<Vec<_>, _>>();
        match valid {
            Ok(feeds) => {
                self.rss.busy = true;
                cx.emit(SettingsEvent::SaveRSSFeeds(feeds));
            }
            Err(error) => self.rss.message = Some(error),
        }
        cx.notify();
    }

    fn preview_rss_editor(&mut self, cx: &mut Context<Self>) {
        if self.rss.testing {
            return;
        }
        let Some(feed) = self.rss.selected_feed().cloned() else {
            return;
        };
        self.rss.invalidate_preview();
        match feed.validated() {
            Ok(feed) => {
                self.rss.testing = true;
                cx.emit(SettingsEvent::PreviewRSS(feed, self.rss.revision));
            }
            Err(error) => self.rss.message = Some(error),
        }
        cx.notify();
    }

    pub(super) fn rss_section(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel=div().flex().flex_col().gap(px(8.)).child(section_title("RSS subscriptions"))
            .child(hint("Automatically add releases from RSS or Atom feeds. The desktop app must be connected to the subscription’s server.",p));
        if self.profile.is_empty() {
            return panel
                .child(hint("Connect to a server to configure its feeds.", p))
                .into_any_element();
        }
        panel = panel.child(hint(
            format!("Add matching torrents to {}", self.profile),
            p,
        ));
        let mut feeds = div().flex().flex_wrap().gap(px(4.));
        for (i, feed) in self
            .rss
            .feeds
            .iter()
            .enumerate()
            .filter(|(_, feed)| feed.server == self.profile)
        {
            let name = if feed.name.is_empty() {
                "New feed".to_owned()
            } else {
                feed.name.clone()
            };
            feeds = feeds.child(
                self.ring(
                    chip(p, ("rss-feed", i), name, self.rss.selected == Some(i)),
                    format!("rss-feed-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_rss(Some(i), cx))),
            );
        }
        panel = panel.child(feeds).child(
            self.ring(
                small(p, "rss-add-feed", "Add subscription"),
                "rss-add-feed",
                p,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.rss.feeds.len() >= MAX_FEEDS {
                    this.rss_notice("No more than 24 subscriptions are supported.", cx);
                    return;
                }
                use std::sync::atomic::{AtomicU64, Ordering};
                static NEXT: AtomicU64 = AtomicU64::new(0);
                let id = format!(
                    "rss-{}-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                );
                this.rss.feeds.push(Feed {
                    id,
                    server: this.profile.clone(),
                    ..Feed::default()
                });
                this.rss.edited();
                this.select_rss(Some(this.rss.feeds.len() - 1), cx);
            })),
        );
        if let Some(feed) = self.rss.selected_feed() {
            for (field, label) in FEED_FIELDS {
                panel = panel.child(self.row(label, field, p, cx));
            }
            type Flag = fn(&mut Feed) -> &mut bool;
            let flags: [(&str, &str, bool, Flag); 3] = [
                (
                    "rss-enable-feed",
                    "Enable automatic downloads",
                    feed.enabled,
                    |f| &mut f.enabled,
                ),
                (
                    "rss-existing",
                    "Download existing matches on the first check",
                    feed.include_existing,
                    |f| &mut f.include_existing,
                ),
                (
                    "rss-private",
                    "Allow private-network URLs for this subscription",
                    feed.private_network,
                    |f| &mut f.private_network,
                ),
            ];
            for (id, label, on, access) in flags {
                panel = panel.child(self.rss_toggle(id, label, on, p, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(feed) =
                            this.rss.selected.and_then(|i| this.rss.feeds.get_mut(i))
                        {
                            let flag = access(feed);
                            *flag = !*flag;
                            this.rss.edited();
                            cx.notify();
                        }
                    },
                )));
            }
            panel=panel.child(hint("By default, the first check remembers the current entries without downloading them. Editing the URL starts a new baseline.",p))
                .child(section_title("Download rules"))
                .child(hint("The first enabled rule wins. Words mode requires all include words and rejects any exclude word. Both modes ignore case.",p));
            let mut choices = div().flex().flex_wrap().gap(px(4.));
            for (i, rule) in feed.rules.iter().enumerate() {
                let name = if rule.name.is_empty() {
                    format!("Rule {}", i + 1)
                } else {
                    rule.name.clone()
                };
                choices = choices.child(
                    self.ring(
                        chip(p, ("rss-rule", i), name, self.rss.rule == Some(i)),
                        format!("rss-rule-{i}"),
                        p,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.rss.rule = Some(i);
                        this.hydrate_rss(cx);
                        cx.notify();
                    })),
                );
            }
            panel = panel.child(choices).child(
                self.ring(small(p, "rss-add-rule", "Add rule"), "rss-add-rule", p, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(feed) =
                            this.rss.selected.and_then(|i| this.rss.feeds.get_mut(i))
                        {
                            if feed.rules.len() >= MAX_RULES {
                                this.rss_notice(
                                    "No more than 24 rules per subscription are supported.",
                                    cx,
                                );
                                return;
                            }
                            feed.rules.push(Rule::default());
                            this.rss.rule = Some(feed.rules.len() - 1);
                            this.rss.edited();
                            this.hydrate_rss(cx);
                            cx.notify();
                        }
                    })),
            );
            if let Some(rule) = self.rss.rule.and_then(|i| feed.rules.get(i)) {
                panel = panel.child(self.rss_rule_panel(rule, p, cx));
            }
            panel = panel.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        self.ring(
                            small(
                                p,
                                "rss-preview",
                                if self.rss.testing {
                                    "Fetching preview…"
                                } else {
                                    "Preview matches"
                                },
                            ),
                            "rss-preview",
                            p,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.preview_rss_editor(cx))),
                    )
                    .child(
                        self.ring(
                            small(p, "rss-check", "Check saved feed now"),
                            "rss-check",
                            p,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.rss.dirty {
                                this.rss_notice("Save subscriptions before running a check.", cx);
                            } else if let Some(feed) = this.rss.selected_feed() {
                                cx.emit(SettingsEvent::CheckRSS(feed.id.clone()));
                            }
                        })),
                    )
                    .child(
                        self.ring(
                            small(p, "rss-remove-feed", "Remove subscription"),
                            "rss-remove-feed",
                            p,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(index) = this.rss.selected {
                                this.rss.feeds.remove(index);
                                this.rss.edited();
                                let current =
                                    this.rss.feeds.iter().position(|f| f.server == this.profile);
                                this.select_rss(current, cx);
                            }
                        })),
                    ),
            );
            if let Some(status) = self.rss.status.get(&feed.id) {
                let checked = if status.checked == 0 {
                    "Not checked yet.".into()
                } else {
                    format!("Last checked {}.", time(status.checked, true))
                };
                panel = panel.child(hint(&checked, p));
                if !status.error.is_empty() {
                    panel = panel.child(div().text_color(p.warning).child(status.error.clone()));
                }
            }
        }
        panel = panel.child(
            self.ring(
                small(
                    p,
                    "rss-save",
                    if self.rss.busy {
                        "Saving…"
                    } else {
                        "Save RSS subscriptions"
                    },
                ),
                "rss-save",
                p,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| this.save_rss_editor(cx))),
        );
        if let Some(message) = &self.rss.message {
            panel = panel.child(hint(message, p));
        }
        if let Some(message) = &self.rss.state_error {
            panel = panel.child(div().text_color(p.warning).child(message.clone()));
        }
        if let Some(items) = &self.rss.preview {
            panel = panel.child(section_title("Feed preview")).child(hint(
                "Matches shown here are a dry run. No torrents were added.",
                p,
            ));
            if items.is_empty() {
                panel = panel.child(hint("No readable entries in this feed.", p));
            }
            for entry in items {
                let matched = entry
                    .rule
                    .as_ref()
                    .map(|r| format!("Matches {r}"))
                    .unwrap_or_else(|| "No match".into());
                panel = panel.child(hint(
                    format!(
                        "{} · {matched}{}",
                        entry.title,
                        if entry.can_download {
                            ""
                        } else {
                            " · No download link"
                        }
                    ),
                    p,
                ));
            }
        }
        if let Some(feed) = self.rss.selected_feed() {
            panel = panel.child(section_title("Recent download activity"));
            let mut entries = self
                .rss
                .history
                .iter()
                .filter(|e| e.feed_id == feed.id)
                .take(30)
                .peekable();
            if entries.peek().is_none() {
                panel = panel.child(hint("No matching items have been processed.", p));
            }
            for event in entries {
                panel = panel.child(hint(
                    format!(
                        "{} · {} · {} · {}",
                        time(event.at, true),
                        event.status,
                        event.title,
                        event.message
                    ),
                    p,
                ));
            }
        }
        panel.into_any_element()
    }

    fn rss_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.ring(div().id(id), id, p, cx)
            .debug_selector(move || id.into())
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .child(checkbox((id, 0usize), on, p))
            .child(label)
    }
    fn rss_rule_panel(&self, rule: &Rule, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div().flex().flex_col().gap(px(6.));
        for (field, label) in RULE_FIELDS {
            panel = panel.child(self.row(label, field, p, cx));
        }
        type Flag = fn(&mut Rule) -> &mut bool;
        for (id, label, on, access) in [
            (
                "rss-rule-enabled",
                "Enable this rule",
                rule.enabled,
                (|r: &mut Rule| &mut r.enabled) as Flag,
            ),
            (
                "rss-rule-regex",
                "Use regular expressions",
                rule.regex,
                (|r: &mut Rule| &mut r.regex) as Flag,
            ),
            (
                "rss-rule-start",
                "Start matching torrents",
                rule.start,
                (|r: &mut Rule| &mut r.start) as Flag,
            ),
        ] {
            panel = panel.child(self.rss_toggle(id, label, on, p, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(rule) = this
                        .rss
                        .selected
                        .and_then(|i| this.rss.feeds.get_mut(i))
                        .and_then(|f| this.rss.rule.and_then(|i| f.rules.get_mut(i)))
                    {
                        let flag = access(rule);
                        *flag = !*flag;
                        this.rss.edited();
                        cx.notify();
                    }
                },
            )));
        }
        let mut buttons = div().flex().gap(px(6.));
        for (id, label, step) in [
            ("rss-up", "Move rule up", -1isize),
            ("rss-down", "Move rule down", 1),
        ] {
            buttons = buttons.child(self.ring(small(p, id, label), id, p, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let (Some(feed), Some(index)) = (
                        this.rss.selected.and_then(|i| this.rss.feeds.get_mut(i)),
                        this.rss.rule,
                    ) && let Some(next) = index.checked_add_signed(step)
                        && next < feed.rules.len()
                    {
                        feed.rules.swap(index, next);
                        this.rss.rule = Some(next);
                        this.rss.edited();
                        this.hydrate_rss(cx);
                        cx.notify();
                    }
                }),
            ));
        }
        buttons = buttons.child(
            self.ring(
                small(p, "rss-delete-rule", "Remove rule"),
                "rss-delete-rule",
                p,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let (Some(feed), Some(index)) = (
                    this.rss.selected.and_then(|i| this.rss.feeds.get_mut(i)),
                    this.rss.rule,
                ) {
                    feed.rules.remove(index);
                    this.rss.rule =
                        (!feed.rules.is_empty()).then(|| index.min(feed.rules.len() - 1));
                    this.rss.edited();
                    this.hydrate_rss(cx);
                    cx.notify();
                }
            })),
        );
        panel.child(buttons).into_any_element()
    }
}

impl Editor {
    fn notice_saved(&mut self) {
        self.message = Some("RSS subscriptions saved.".into());
    }
}
