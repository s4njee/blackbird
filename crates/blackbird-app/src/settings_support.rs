use super::*;
use crate::shell::support_view::{Check, Entry, hook_check, time};

const SOURCES: [&str; 6] = [
    "All sources",
    "Blackbird",
    "Automation",
    "Audit",
    "rTorrent RPC",
    "rTorrent host log",
];
const LEVELS: [(&str, &str); 4] = [
    ("", "All levels"),
    ("info", "Info"),
    ("warn", "Warning"),
    ("error", "Error"),
];
const RANGES: [(i64, &str); 4] = [
    (1, "Last hour"),
    (24, "Last 24 hours"),
    (168, "Last 7 days"),
    (0, "All retained"),
];

pub(super) struct Support {
    entries: Vec<Entry>,
    source: &'static str,
    level: &'static str,
    hours: i64,
    search: String,
    follow: bool,
    host: &'static str,
    retained: bool,
    checks: Vec<Check>,
    hooks: Option<Check>,
    pending_hooks: bool,
    loading: bool,
    report: bool,
    notice: &'static str,
}
impl Default for Support {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            source: SOURCES[0],
            level: "",
            hours: 24,
            search: String::new(),
            follow: true,
            host: "",
            retained: true,
            checks: Vec::new(),
            hooks: None,
            pending_hooks: false,
            loading: false,
            report: false,
            notice: "",
        }
    }
}

impl Support {
    fn entries(&self) -> impl Iterator<Item = &Entry> {
        let needle = self.search.trim().to_lowercase();
        let ago = blackbird_core::log::unix_now() - self.hours * 3600;
        self.entries
            .iter()
            .filter(move |entry| {
                (self.source == SOURCES[0] || self.source == entry.source)
                    && (self.level.is_empty() || self.level == entry.level)
                    && (self.hours == 0 || entry.at >= ago)
                    && (needle.is_empty()
                        || [
                            Some(entry.message.as_str()),
                            Some(entry.server.as_str()),
                            entry.hash.as_deref(),
                            entry.job.as_deref(),
                        ]
                        .into_iter()
                        .flatten()
                        .any(|text| text.to_lowercase().contains(&needle)))
            })
            .take(500)
    }

    fn redacted(&self) -> String {
        let mut text = String::from("Blackbird Diagnostics — redacted\n");
        for check in self.checks.iter().chain(self.hooks.iter()) {
            text.push_str(&format!(
                "\n{} · {} · {}\n{}\n{}\n",
                check.group, check.label, check.status, check.evidence, check.next
            ));
        }
        text
    }
}

impl SettingsWindow {
    pub(super) fn set_support_search(&mut self, text: &str, cx: &mut Context<Self>) {
        self.support.search = text.into();
        cx.notify();
    }

    pub(crate) fn following_log(&self) -> bool {
        self.section == Section::SystemLog && self.support.follow
    }

    pub(crate) fn set_support_log(
        &mut self,
        entries: Vec<Entry>,
        host: &'static str,
        retained: bool,
        cx: &mut Context<Self>,
    ) {
        self.support.entries = entries;
        self.support.host = host;
        self.support.retained = retained;
        cx.notify();
    }

    pub(crate) fn start_support_check(&mut self, checking_hooks: bool, cx: &mut Context<Self>) {
        self.support.loading = true;
        self.support.pending_hooks = checking_hooks;
        self.support.hooks = (!checking_hooks).then(|| hook_check(None));
        self.support.notice = "";
        cx.notify();
    }

    pub(crate) fn set_support_checks(&mut self, checks: Vec<Check>, cx: &mut Context<Self>) {
        self.support.loading = false;
        self.support.checks = checks;
        cx.notify();
    }

    pub(crate) fn set_support_hooks(&mut self, hooks: Check, cx: &mut Context<Self>) {
        self.support.pending_hooks = false;
        self.support.hooks = Some(hooks);
        cx.notify();
    }

    pub(super) fn system_log(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let support = &self.support;
        let mut panel=div().flex().flex_col().gap(px(8.)).child(section_title("System Log"))
            .child(hint("Recent desktop, RPC, audit, and automation events. Filters do not delete events. Shared copies omit message text and IDs.",p))
            .child(self.row("Search log","support_search",p,cx));
        let mut sources = div().flex().flex_wrap().gap(px(4.));
        for (i, source) in SOURCES.into_iter().enumerate() {
            sources = sources.child(
                self.ring(
                    chip(p, ("support-source", i), source, support.source == source),
                    format!("support-source-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.support.source = source;
                    cx.notify();
                })),
            );
        }
        panel = panel.child(sources);
        let mut levels = div().flex().gap(px(4.));
        for (i, (level, title)) in LEVELS.into_iter().enumerate() {
            levels = levels.child(
                self.ring(
                    chip(p, ("support-level", i), title, support.level == level),
                    format!("support-level-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.support.level = level;
                    cx.notify();
                })),
            );
        }
        panel = panel.child(levels);
        let mut ranges = div().flex().flex_wrap().gap(px(4.));
        for (i, (hours, title)) in RANGES.into_iter().enumerate() {
            ranges = ranges.child(
                self.ring(
                    chip(p, ("support-hours", i), title, support.hours == hours),
                    format!("support-hours-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.support.hours = hours;
                    cx.notify();
                })),
            );
        }
        panel = panel.child(ranges);
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    self.ring(
                        chip(p, "support-follow", "Follow new entries", support.follow),
                        "support-follow",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.support.follow = !this.support.follow;
                        cx.notify();
                    })),
                )
                .child(
                    self.ring(
                        small(p, "support-refresh-log", "Refresh"),
                        "support-refresh-log",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::RefreshSupportLog))),
                )
                .child(
                    self.ring(
                        small(p, "support-copy-log", "Copy redacted log"),
                        "support-copy-log",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        let contents = this
                            .support
                            .entries()
                            .map(Entry::safe_line)
                            .collect::<Vec<_>>()
                            .join("\n");
                        cx.write_to_clipboard(ClipboardItem::new_string(format!(
                            "Blackbird System Log — redacted\n{contents}"
                        )));
                        this.support.notice = "Copied the redacted log.";
                        cx.notify();
                    })),
                ),
        );
        if !support.host.is_empty() {
            panel = panel.child(hint(support.host, p));
        }
        if !support.retained {
            panel = panel.child(hint(
                "The journal could not be saved. Entries may be lost after restarting.",
                p,
            ));
        }
        if !support.notice.is_empty() {
            panel = panel.child(hint(support.notice, p));
        }
        let mut count = 0usize;
        for entry in support.entries() {
            count += 1;
            let color = match entry.level.as_str() {
                "error" => p.danger,
                "warn" => p.warning,
                _ => p.text_muted,
            };
            let action = entry
                .hash
                .as_ref()
                .and_then(|s| s.parse::<blackbird_core::InfoHash>().ok());
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .py(px(5.))
                .border_b_1()
                .border_color(p.border)
                .child(
                    mono(div())
                        .text_color(color)
                        .text_size(px(11.))
                        .child(format!(
                            "{}{} · {} · {}{}",
                            time(entry.at, true),
                            if entry.approximate { " ≈" } else { "" },
                            entry.source,
                            entry.level,
                            if entry.server.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", entry.server)
                            }
                        )),
                )
                .child(hint(&entry.message, p));
            if let Some(hash) = action {
                let server = entry.server.clone();
                row = row.child(
                    small(p, ("support-torrent", count), "Open torrent").on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.emit(SettingsEvent::OpenSupportTorrent(server.clone(), hash))
                        },
                    )),
                );
            }
            if entry.job.is_some() {
                row = row.child(
                    small(p, ("support-job", count), "AutoExtract jobs").on_click(
                        cx.listener(|this, _, _, cx| this.open_section(Section::Transfers, cx)),
                    ),
                );
            }
            panel = panel.child(row);
        }
        if count == 0 {
            panel = panel.child(hint("No entries match these filters.", p));
        }
        panel.into_any_element()
    }

    pub(super) fn diagnostics(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let support = &self.support;
        let mut panel=div().flex().flex_col().gap(px(8.)).child(section_title("Diagnostics"))
            .child(hint("Read-only checks for the active server and the desktop app. No test files are written and no external port checks run.",p))
            .child(self.ring(small(p,"support-check","Run checks again"),"support-check",p,cx)
              .on_click(cx.listener(|_,_,_,cx|cx.emit(SettingsEvent::CheckDiagnostics))));
        if support.loading {
            panel = panel.child(hint("Checking the host…", p));
        }
        for group in ["Daemon", "Storage", "Automation", "Network"] {
            let mut checks = support
                .checks
                .iter()
                .chain(support.hooks.iter())
                .filter(|check| check.group == group)
                .peekable();
            if checks.peek().is_none() {
                continue;
            }
            panel = panel.child(section_title(group));
            for check in checks {
                let color = match check.status {
                    "Failure" => p.danger,
                    "Warning" => p.warning,
                    _ => p.text_muted,
                };
                let evidence = if check.private.is_empty() {
                    check.evidence.clone()
                } else {
                    format!("{} — {}", check.evidence, check.private)
                };
                panel = panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .border_b_1()
                        .border_color(p.border)
                        .py(px(5.))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(check.label.clone())
                                .child(div().text_color(color).child(check.status)),
                        )
                        .child(hint(&evidence, p))
                        .child(hint(check.next, p)),
                );
            }
        }
        if support.pending_hooks {
            panel = panel.child(hint("Waiting for rTorrent’s hook registry…", p));
        }
        if !support.checks.is_empty() {
            panel = panel.child(
                self.ring(
                    small(
                        p,
                        "support-preview",
                        if support.report {
                            "Hide redacted report"
                        } else {
                            "Preview redacted report"
                        },
                    ),
                    "support-preview",
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.support.report = !this.support.report;
                    cx.notify();
                })),
            );
            if support.report {
                panel = panel.child(hint(support.redacted(), p)).child(
                    self.ring(
                        small(p, "support-copy-report", "Copy redacted report"),
                        "support-copy-report",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.support.redacted()));
                        this.support.notice = "Copied the redacted report.";
                        cx.notify();
                    })),
                );
                if !support.notice.is_empty() {
                    panel = panel.child(hint(support.notice, p));
                }
            }
        }
        panel.into_any_element()
    }
}
