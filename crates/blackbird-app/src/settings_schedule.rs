use super::*;
use blackbird_core::transfer_schedule::{Mode, TransferSchedule};

pub(super) const FIELDS: [(&str, &str); 3] = [
    ("weekly_timezone", "Time zone"),
    ("weekly_start", "Start hour (0–23)"),
    ("weekly_end", "End hour (0–24, exclusive)"),
];

pub(super) const PROFILE_FIELDS: [(&str, &str); 9] = [
    ("weekly_name_1", "Profile 1 name"),
    ("weekly_down_1", "Download limit (KiB/s)"),
    ("weekly_up_1", "Upload limit (KiB/s)"),
    ("weekly_name_2", "Profile 2 name"),
    ("weekly_down_2", "Download limit (KiB/s)"),
    ("weekly_up_2", "Upload limit (KiB/s)"),
    ("weekly_name_3", "Profile 3 name"),
    ("weekly_down_3", "Download limit (KiB/s)"),
    ("weekly_up_3", "Upload limit (KiB/s)"),
];

pub(super) struct Editor {
    draft: TransferSchedule,
    days: [bool; 7],
    start: String,
    end: String,
    mode: Mode,
    message: String,
    dirty: bool,
    show_profiles: bool,
    invalid_rates: [bool; 9],
}

impl Editor {
    pub(super) fn new(draft: TransferSchedule) -> Self {
        Self {
            draft,
            days: [true, true, true, true, true, false, false],
            start: "9".into(),
            end: "17".into(),
            mode: Mode::Seed,
            message: String::new(),
            dirty: false,
            show_profiles: false,
            invalid_rates: [false; 9],
        }
    }

    pub(super) fn profile_values(&self) -> Vec<String> {
        self.draft
            .profiles
            .iter()
            .flat_map(|profile| {
                [
                    profile.name.clone(),
                    profile.down_kib.to_string(),
                    profile.up_kib.to_string(),
                ]
            })
            .collect()
    }

    fn range(&self) -> Option<(usize, usize)> {
        let start = self.start.trim().parse::<usize>().ok()?;
        let end = self.end.trim().parse::<usize>().ok()?;
        (start < 24 && end <= 24 && start != end && self.days.contains(&true))
            .then_some((start, end))
    }
}

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn symbol(mode: Mode) -> &'static str {
    match mode {
        Mode::Legacy => "·",
        Mode::Normal => "N",
        Mode::Alternative => "L",
        Mode::Seed => "S",
        Mode::Pause => "P",
        Mode::Limit1 => "1",
        Mode::Limit2 => "2",
        Mode::Limit3 => "3",
    }
}

impl SettingsWindow {
    pub(super) fn weekly_text(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        let editor = &mut self.schedule_editor;
        match key {
            "weekly_timezone" => {
                editor.draft.timezone = value.trim().into();
                editor.dirty = true;
            }
            "weekly_start" => editor.start = value.into(),
            "weekly_end" => editor.end = value.into(),
            _ => {
                let Some(i) = PROFILE_FIELDS.iter().position(|(name, _)| *name == key) else {
                    return;
                };
                let profile = &mut editor.draft.profiles[i / 3];
                if i % 3 == 0 {
                    profile.name = value.trim().into();
                } else if let Ok(rate) = (if value.trim().is_empty() {
                    "0"
                } else {
                    value.trim()
                })
                .parse::<u64>()
                {
                    if i % 3 == 1 {
                        profile.down_kib = rate;
                    } else {
                        profile.up_kib = rate;
                    }
                    editor.invalid_rates[i] = false;
                } else {
                    editor.invalid_rates[i] = true;
                }
                editor.dirty = true;
            }
        }
        editor.message.clear();
        cx.notify();
    }

    fn apply_weekly_range(&mut self, cx: &mut Context<Self>) {
        let editor = &mut self.schedule_editor;
        let Some((start, end)) = editor.range() else {
            editor.message = "Choose at least one day and two different valid hours.".into();
            cx.notify();
            return;
        };
        if editor.draft.apply(editor.days, start, end, editor.mode) {
            editor.dirty = true;
            editor.message =
                "Mode applied to the selection. Save the schedule to activate the change.".into();
        }
        cx.notify();
    }

    fn save_weekly(&mut self, cx: &mut Context<Self>) {
        let editor = &mut self.schedule_editor;
        if editor.invalid_rates.contains(&true) {
            editor.message = "Enter whole, non-negative numbers for the rate limits.".into();
        } else if let Err(e) = editor.draft.validate() {
            editor.message = e;
        } else {
            self.state
                .transfer_schedules
                .insert(self.profile.clone(), editor.draft.clone());
            cx.emit(SettingsEvent::TransferSchedule(
                self.profile.clone(),
                editor.draft.clone(),
            ));
            editor.dirty = false;
            editor.message = "Transfer schedule saved.".into();
        }
        cx.notify();
    }

    pub(super) fn weekly_schedule(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let editor = &self.schedule_editor;
        let mut panel = div().flex().flex_col().gap(px(10.)).child(section_title("Weekly transfer schedule"))
            .child(hint("Select one or more days and an hour range, then apply a mode to the whole selection. An end earlier than the start continues into the next day.", p));
        if self.profile.is_empty() {
            return panel
                .child(hint("Connect to a server to configure its schedule.", p))
                .into_any_element();
        }
        panel = panel.child(hint(
            format!("{} · runs while the desktop app is connected", self.profile),
            p,
        ));
        if let Some(saved) = self
            .state
            .transfer_schedules
            .get(&self.profile)
            .filter(|s| s.enabled)
        {
            let now = jiff::Timestamp::now();
            let active = saved.mode(now);
            let next = saved
                .next(now)
                .map(|(at, mode)| format!("{} · {}", at.strftime("%a %H:%M"), saved.title(mode)))
                .unwrap_or_else(|| "No upcoming mode change".into());
            panel = panel.child(hint(
                format!(
                    "{} · Active {} · Next {next}",
                    saved.timezone,
                    saved.title(active)
                ),
                p,
            ));
        }
        panel = panel.child(
            self.ring(div().id("weekly-enabled"), "weekly-enabled", p, cx)
                .debug_selector(|| "weekly-enabled".into())
                .flex()
                .gap(px(8.))
                .items_center()
                .cursor_pointer()
                .child(checkbox(
                    ("weekly-enabled", 0usize),
                    editor.draft.enabled,
                    p,
                ))
                .child("Enable weekly transfer schedule")
                .on_click(cx.listener(|this, _, _, cx| {
                    let editor = &mut this.schedule_editor;
                    editor.draft.enabled = !editor.draft.enabled;
                    editor.dirty = true;
                    editor.message.clear();
                    cx.notify();
                })),
        );
        panel = panel.child(self.row(FIELDS[0].1, FIELDS[0].0, p, cx));
        let mut timeline = div().flex().flex_col().gap(px(2.));
        let cell = |text: &'static str| {
            div()
                .w(px(17.))
                .h(px(19.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .child(text)
        };
        let mut heading = div().flex().gap(px(2.)).child(div().w(px(36.)));
        for tick in [
            "00", "", "", "03", "", "", "06", "", "", "09", "", "", "12", "", "", "15", "", "",
            "18", "", "", "21", "", "",
        ] {
            heading = heading.child(cell(tick).text_color(p.text_muted));
        }
        timeline = timeline.child(heading);
        for (day, name) in DAYS.into_iter().enumerate() {
            let mut row = div()
                .flex()
                .gap(px(2.))
                .child(div().w(px(36.)).text_size(px(12.)).child(name));
            for hour in 0..24 {
                let state = editor
                    .draft
                    .hours
                    .get(day * 24 + hour)
                    .copied()
                    .unwrap_or_default();
                let selected = editor.range().is_some_and(|(start, end)| {
                    if start < end {
                        editor.days[day] && (start..end).contains(&hour)
                    } else {
                        editor.days[day] && hour >= start
                            || editor.days[(day + 6) % 7] && hour < end
                    }
                });
                row = row.child(
                    cell(symbol(state))
                        .rounded(px(2.))
                        .border_1()
                        .border_color(if selected { p.focus } else { p.input_border })
                        .text_color(if state == Mode::Pause {
                            p.danger
                        } else {
                            p.text_muted
                        }),
                );
            }
            timeline = timeline.child(row);
        }
        panel = panel.child(timeline).child(hint("N Normal · L Alternative limits · S Seeding only · P Pause all · 1–3 Rate profiles · · Existing bandwidth schedule", p));
        let mut weekdays = div().flex().gap(px(4.));
        for (day, name) in DAYS.into_iter().enumerate() {
            weekdays = weekdays.child(
                self.ring(
                    chip(p, ("weekly-day", day), name, editor.days[day]),
                    format!("weekly-day-{day}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.schedule_editor.days[day] = !this.schedule_editor.days[day];
                    cx.notify();
                })),
            );
        }
        panel = panel.child(weekdays);
        for (key, label) in FIELDS.into_iter().skip(1) {
            panel = panel.child(self.row(label, key, p, cx));
        }
        let mut modes = div().flex().gap(px(4.)).flex_wrap();
        for (index, mode) in Mode::ALL.into_iter().enumerate() {
            modes = modes.child(
                self.ring(
                    chip(
                        p,
                        ("weekly-mode", index),
                        editor.draft.title(mode).to_owned(),
                        editor.mode == mode,
                    ),
                    format!("weekly-mode-{index}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.schedule_editor.mode = mode;
                    cx.notify();
                })),
            );
        }
        panel = panel.child(modes).child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    self.ring(
                        small(p, "weekly-apply", "Apply mode to range"),
                        "weekly-apply",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.apply_weekly_range(cx))),
                )
                .child(
                    self.ring(
                        small(p, "weekly-save", "Save transfer schedule"),
                        "weekly-save",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.schedule_editor.dirty {
                            this.save_weekly(cx);
                        }
                    })),
                ),
        );
        panel = panel.child(
            self.ring(
                small(
                    p,
                    "weekly-profiles",
                    if editor.show_profiles {
                        "Hide named rate profiles"
                    } else {
                        "Edit named rate profiles"
                    },
                ),
                "weekly-profiles",
                p,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.schedule_editor.show_profiles = !this.schedule_editor.show_profiles;
                cx.notify();
            })),
        );
        if editor.show_profiles {
            panel = panel.child(hint(
                "Rate caps apply to the entire daemon. Use 0 for unlimited.",
                p,
            ));
            for (key, label) in PROFILE_FIELDS {
                panel = panel.child(self.row(label, key, p, cx));
            }
        }
        if !editor.message.is_empty() {
            panel = panel.child(hint(&editor.message, p));
        }
        panel.into_any_element()
    }
}
