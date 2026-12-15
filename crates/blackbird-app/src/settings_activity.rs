use super::*;
use crate::activity_ledger::{Group, HistoryFilter, Kind, Period, Status, TrafficFilter};
use crate::shell::activity_view::{Query, Report};
use crate::shell::support_view::time;
use blackbird_core::activity::Bytes;

#[derive(Default)]
pub(super) struct ActivityEditor {
    traffic: TrafficFilter,
    history: HistoryFilter,
    dates: [String; 2],
    showing_history: bool,
    request: u64,
    report: Option<Report>,
    loading: bool,
    message: Option<String>,
    tracker_pick: String,
    label_pick: String,
    group_pick: String,
}
impl ActivityEditor {
    fn query(&self) -> Query {
        if self.showing_history {
            Query::History(self.history.clone())
        } else {
            Query::Traffic(self.traffic.clone())
        }
    }
}

impl SettingsWindow {
    pub(super) fn refresh_activity(&mut self, cx: &mut Context<Self>) {
        self.activity.request += 1;
        self.activity.loading = true;
        cx.emit(SettingsEvent::ReadActivity(
            self.profile.clone(),
            self.activity.query(),
            self.activity.request,
        ));
        cx.notify();
    }

    pub(crate) fn activity_changed(&mut self, cx: &mut Context<Self>) {
        if self.section == Section::Activity {
            self.refresh_activity(cx);
        }
    }

    pub(crate) fn set_activity_report(&mut self, id: u64, report: Report, cx: &mut Context<Self>) {
        if self.activity.request == id {
            self.activity.loading = false;
            self.activity.report = Some(report);
            cx.notify();
        }
    }

    pub(super) fn edit_activity(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        let activity = &mut self.activity;
        match key {
            "activity_search" => {
                activity.history.search = value.into();
                activity.history.offset = 0;
                self.refresh_activity(cx);
            }
            "activity_from" => activity.dates[0] = value.into(),
            "activity_through" => activity.dates[1] = value.into(),
            "activity_group" => activity.group_pick = value.into(),
            "activity_label" => activity.label_pick = value.into(),
            "activity_tracker" => activity.tracker_pick = value.into(),
            _ => (),
        }
    }

    fn status_line(status: &Status, p: &Palette) -> AnyElement {
        let mut el = div().flex().flex_col().gap(px(3.));
        if let Some(problem) = status.problem {
            el = el.child(div().text_color(p.danger).child(problem));
        }
        let coverage = if status.updated == 0 {
            "No samples saved yet.".into()
        } else {
            format!(
                "Collecting since {} · Last observation {}",
                time(status.since, true),
                time(status.updated, true)
            )
        };
        el.child(hint(&coverage, p)).into_any_element()
    }

    pub(super) fn activity_section(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        if self.profile.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(section_title("Activity"))
                .child(hint(
                    "Connect to a server to view its Traffic and Torrent History.",
                    p,
                ))
                .into_any_element();
        }
        let a = &self.activity;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(section_title("Activity"))
            .child(hint(&self.profile, p));
        let mut tabs = div().flex().gap(px(4.));
        for (on, title, id) in [
            (false, "Traffic", "activity-traffic"),
            (true, "Torrent History", "activity-history"),
        ] {
            tabs = tabs.child(
                self.ring(chip(p, id, title, a.showing_history == on), id, p, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.activity.showing_history != on {
                            this.activity.showing_history = on;
                            this.activity.report = None;
                            this.activity.message = None;
                            this.refresh_activity(cx);
                        }
                    })),
            );
        }
        panel = panel.child(tabs).child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    self.ring(
                        small(p, "activity-refresh", "Refresh"),
                        "activity-refresh",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_activity(cx))),
                )
                .child(
                    self.ring(
                        small(p, "activity-export", "Export CSV"),
                        "activity-export",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(SettingsEvent::ExportActivity(
                            this.profile.clone(),
                            this.activity.query(),
                        ))
                    })),
                ),
        );
        if a.loading {
            panel = panel.child(hint("Loading saved activity…", p));
        }
        if a.showing_history {
            panel = panel.child(self.history_panel(p, cx));
        } else {
            panel = panel.child(self.traffic_panel(p, cx));
        }
        panel.into_any_element()
    }

    fn traffic_panel(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let a = &self.activity;
        let mut panel=div().flex().flex_col().gap(px(7.))
            .child(hint("UTC calendar totals. The live rate chart and this history are independent. Only periods with measured traffic are shown.",p));
        let mut periods = div().flex().gap(px(4.));
        for (i, period) in Period::ALL.into_iter().enumerate() {
            periods = periods.child(
                self.ring(
                    chip(
                        p,
                        ("activity-period", i),
                        period.title(),
                        a.traffic.period == period,
                    ),
                    format!("activity-period-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activity.traffic.period = period;
                    this.activity.traffic.from.clear();
                    this.activity.traffic.to.clear();
                    this.activity.dates = Default::default();
                    this.activity.message = None;
                    for field in ["activity_from", "activity_through"] {
                        this.fields[field].update(cx, |f, cx| f.set_value("", cx));
                    }
                    this.refresh_activity(cx);
                })),
            );
        }
        panel = panel.child(periods);
        let mut groups = div().flex().gap(px(4.)).flex_wrap();
        for (i, group) in Group::ALL.into_iter().enumerate() {
            groups = groups.child(
                self.ring(
                    chip(
                        p,
                        ("activity-scope", i),
                        group.title(),
                        a.traffic.group == group,
                    ),
                    format!("activity-scope-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activity.traffic.group = group;
                    this.activity.traffic.key = None;
                    this.activity.group_pick.clear();
                    this.fields["activity_group"].update(cx, |f, cx| f.set_value("", cx));
                    this.refresh_activity(cx);
                })),
            );
        }
        panel = panel.child(groups);
        if a.traffic.group != Group::Total {
            panel=panel.child(hint("Label and tracker amounts are estimates. Each torrent is assigned to its first tracker host, or Unknown.",p))
                .child(self.row("Group name (blank means all)","activity_group",p,cx))
                .child(self.ring(small(p,"activity-apply-group","Filter by group"),"activity-apply-group",p,cx)
                    .on_click(cx.listener(|this,_,_,cx|{
                        let wanted=this.activity.group_pick.trim();
                        let picked=match this.activity.report.as_ref() {
                            Some(Report::Traffic(report))=>report.groups.iter().find(|(key,_)|this.activity.traffic.group.name(key).eq_ignore_ascii_case(wanted)).map(|(key,_)|key.clone()),
                            _=>None,
                        };
                        if !wanted.is_empty()&&picked.is_none(){this.activity.message=Some("Choose a group listed below.".into());cx.notify();return;}
                        this.activity.traffic.key=picked;
                        this.activity.message=None;
                        this.refresh_activity(cx);
                    })));
        }
        let format = match a.traffic.period {
            Period::Day => "YYYY-MM-DD",
            Period::Month => "YYYY-MM",
            Period::Year => "YYYY",
        };
        panel = panel
            .child(hint(
                format!("Enter {format} for the optional UTC date range."),
                p,
            ))
            .child(self.row("From (UTC)", "activity_from", p, cx))
            .child(self.row("Through (UTC)", "activity_through", p, cx))
            .child(
                self.ring(
                    small(p, "activity-dates", "Apply dates"),
                    "activity-dates",
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let [from, to] = this.activity.dates.each_ref().map(|value| value.trim());
                    let filter = &mut this.activity.traffic;
                    if !filter.period.valid(from)
                        || !filter.period.valid(to)
                        || (!to.is_empty() && from > to)
                    {
                        this.activity.message = Some(
                            "Enter a valid start and end period in chronological order.".into(),
                        );
                        cx.notify();
                    } else {
                        filter.from = from.into();
                        filter.to = to.into();
                        this.activity.message = None;
                        this.refresh_activity(cx);
                    }
                })),
            );
        if let Some(message) = &a.message {
            panel = panel.child(hint(message, p));
        }
        if let Some(Report::Traffic(report)) = &a.report {
            panel = panel.child(Self::status_line(&report.status, p));
            if report.rows.is_empty() {
                panel = panel.child(hint("No measured traffic matches these filters.", p));
            } else {
                let total = report
                    .rows
                    .iter()
                    .fold(Bytes::default(), |a, (_, b)| a.plus(*b));
                panel = panel.child(hint(
                    format!(
                        "Total for these periods · {} downloaded · {} uploaded",
                        blackbird_core::format::bytes(total.down),
                        blackbird_core::format::bytes(total.up)
                    ),
                    p,
                ));
                for (period, bytes) in &report.rows {
                    panel = panel.child(amounts(period, *bytes, p));
                }
            }
            if a.traffic.group != Group::Total && !report.groups.is_empty() {
                panel = panel.child(section_title(if a.traffic.group == Group::Tracker {
                    "Tracker estimates"
                } else {
                    "Label estimates"
                }));
                for (index, (key, bytes)) in report.groups.iter().take(200).enumerate() {
                    let key = key.clone();
                    let label = a.traffic.group.name(&key);
                    panel = panel.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .child(amounts(&label, *bytes, p).flex_1())
                            .child(small(p, ("activity-filter", index), "Filter").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.activity.traffic.key = Some(key.clone());
                                    this.activity.group_pick = label.clone();
                                    this.fields["activity_group"]
                                        .update(cx, |f, cx| f.set_value(label.clone(), cx));
                                    this.refresh_activity(cx);
                                }),
                            )),
                    );
                }
            }
        }
        panel.into_any_element()
    }

    fn history_panel(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let a = &self.activity;
        let mut panel=div().flex().flex_col().gap(px(7.)).child(hint("Observed adds, completions, and removals. Labels and primary tracker hosts stay as recorded, including after a torrent is removed.",p))
            .child(self.row("Search history","activity_search",p,cx));
        let mut kinds = div().flex().gap(px(4.));
        for (i, kind) in std::iter::once(None).chain(Kind::ALL.map(Some)).enumerate() {
            kinds = kinds.child(
                self.ring(
                    chip(
                        p,
                        ("activity-event", i),
                        kind.map(Kind::title).unwrap_or("All events"),
                        a.history.kind == kind,
                    ),
                    format!("activity-event-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activity.history.kind = kind;
                    this.activity.history.offset = 0;
                    this.refresh_activity(cx);
                })),
            );
        }
        panel = panel
            .child(kinds)
            .child(self.row("Label (blank means all)", "activity_label", p, cx))
            .child(self.row("Tracker (blank means all)", "activity_tracker", p, cx))
            .child(
                self.ring(
                    small(
                        p,
                        "activity-history-filter",
                        "Apply label and tracker filters",
                    ),
                    "activity-history-filter",
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let activity = &mut this.activity;
                    let label = activity.label_pick.trim();
                    let tracker = activity.tracker_pick.trim();
                    let listed = match activity.report.as_ref() {
                        Some(Report::History(report, _)) => Some(report),
                        _ => None,
                    };
                    let value = |entered: &str, list: Option<&Vec<String>>, blank: &str| {
                        if entered.is_empty() {
                            None
                        } else if entered.eq_ignore_ascii_case(blank)
                            && list.is_some_and(|items| items.iter().any(String::is_empty))
                        {
                            Some(String::new())
                        } else {
                            Some(entered.to_owned())
                        }
                    };
                    activity.history.label = value(label, listed.map(|r| &r.labels), "Unlabeled");
                    activity.history.tracker =
                        value(tracker, listed.map(|r| &r.trackers), "Unknown");
                    activity.history.offset = 0;
                    this.refresh_activity(cx);
                })),
            );
        if let Some(Report::History(report, live)) = &a.report {
            panel = panel
                .child(Self::status_line(&report.status, p))
                .child(hint(format!("{} matching events", report.total), p));
            if report.rows.is_empty() {
                panel = panel.child(hint("No events match these filters.", p));
            }
            for (index, row) in report.rows.iter().enumerate() {
                let line = format!(
                    "{} · {} · {}",
                    time(row.at, true),
                    row.kind.title(),
                    if row.name.is_empty() {
                        &row.hash
                    } else {
                        &row.name
                    }
                );
                let details = format!(
                    "{} · {}",
                    Group::Label.name(&row.label),
                    Group::Tracker.name(&row.tracker)
                );
                let mut item = div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .py(px(5.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(div().child(line))
                    .child(hint(&details, p));
                if live.contains(&row.hash)
                    && let Ok(hash) = row.hash.parse()
                {
                    let server = self.profile.clone();
                    item = item.child(small(p, ("activity-open", index), "Open torrent").on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::OpenSupportTorrent(server.clone(), hash))
                        }),
                    ));
                }
                panel = panel.child(item);
            }
            let mut nav = div().flex().gap(px(6.));
            if a.history.offset > 0 {
                nav = nav.child(
                    small(p, "activity-prev", "Previous page").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.activity.history.offset =
                                this.activity.history.offset.saturating_sub(100);
                            this.refresh_activity(cx);
                        },
                    )),
                );
            }
            if a.history.offset + 100 < report.total {
                nav = nav.child(small(p, "activity-next", "Next page").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.activity.history.offset += 100;
                        this.refresh_activity(cx);
                    },
                )));
            }
            panel = panel.child(nav);
        }
        panel.into_any_element()
    }
}

fn amounts(label: &str, amount: Bytes, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .gap(px(12.))
        .justify_between()
        .py(px(4.))
        .border_b_1()
        .border_color(p.border)
        .child(div().child(label.to_owned()))
        .child(mono(div()).text_color(p.text_muted).child(format!(
            "↓ {}   ↑ {}",
            blackbird_core::format::bytes(amount.down),
            blackbird_core::format::bytes(amount.up)
        )))
}
