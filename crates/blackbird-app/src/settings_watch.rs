use super::*;
use crate::shell::autotools::{MAX_RULES, WatchFolder, WatchImport, placement_summary, route};

pub(super) const FIELDS: [(&str, &str); 6] = [
    ("watch_path", "Local watch folder"),
    ("watch_destination", "Download destination"),
    ("watch_completed", "Move completed downloads to"),
    ("watch_label", "Label"),
    ("watch_tags", "Tags (comma-separated)"),
    ("watch_example", "Example dropped file (relative)"),
];

#[derive(Default)]
pub(super) struct WatchEditor {
    selected: Option<usize>,
    rule: WatchFolder,
    example: String,
    preview: bool,
    message: Option<String>,
}

impl SettingsWindow {
    pub(super) fn watch_text(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        let target = match key {
            "watch_path" => &mut self.watch_editor.rule.path,
            "watch_destination" => &mut self.watch_editor.rule.destination,
            "watch_completed" => &mut self.watch_editor.rule.completed,
            "watch_label" => &mut self.watch_editor.rule.label,
            "watch_tags" => &mut self.watch_editor.rule.tags,
            "watch_example" => &mut self.watch_editor.example,
            _ => return,
        };
        *target = value.into();
        self.watch_editor.message = None;
        cx.notify();
    }

    fn select_watch(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let rule = index
            .and_then(|i| self.state.watch_folders.get(i))
            .cloned()
            .unwrap_or(WatchFolder {
                server: self.profile.clone(),
                start: self.state.start_on_add,
                ..WatchFolder::default()
            });
        for ((key, _), value) in FIELDS.into_iter().zip([
            &rule.path,
            &rule.destination,
            &rule.completed,
            &rule.label,
            &rule.tags,
            &String::new(),
        ]) {
            if let Some(field) = self.fields.get(key) {
                field.update(cx, |field, cx| field.set_value(value, cx));
            }
        }
        self.watch_editor = WatchEditor {
            selected: index,
            rule,
            ..WatchEditor::default()
        };
        cx.notify();
    }

    fn save_watch(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.watch_editor.rule.clone();
        draft.server.clone_from(&self.profile);
        let saved = draft.normalize().and_then(|rule| {
            if self
                .state
                .watch_folders
                .iter()
                .enumerate()
                .any(|(i, previous)| {
                    Some(i) != self.watch_editor.selected && previous.path == rule.path
                })
            {
                return Err("This local folder is already being watched.".into());
            }
            Ok(rule)
        });
        match saved {
            Ok(rule) => {
                let mut rules = self.state.watch_folders.clone();
                let index = if let Some(i) = self.watch_editor.selected {
                    rules[i] = rule;
                    i
                } else if rules.len() < MAX_RULES {
                    rules.push(rule);
                    rules.len() - 1
                } else {
                    self.watch_editor.message = Some(format!(
                        "At most {MAX_RULES} watched folders are supported."
                    ));
                    cx.notify();
                    return;
                };
                self.edit(move |s| s.watch_folders.clone_from(&rules), cx);
                self.select_watch(Some(index), cx);
                self.watch_editor.message = Some("Watched folder saved.".into());
            }
            Err(e) => self.watch_editor.message = Some(e),
        }
        cx.notify();
    }

    pub(crate) fn set_watch_history(&mut self, history: Vec<WatchImport>, cx: &mut Context<Self>) {
        self.state.watch_history = history;
        cx.notify();
    }

    pub(super) fn watch_folders(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div().flex().flex_col().gap(px(7.))
            .child(section_title("Watch Folders and AutoTools"))
            .child(hint("Import local .torrent and .magnet files while the desktop app is running. Confirmed drops are filed under .added or moved to Trash.", p));
        if self.profile.is_empty() {
            return panel
                .child(hint(
                    "Connect to a server to configure its watch folders.",
                    p,
                ))
                .into_any_element();
        }
        panel = panel.child(hint(format!("Import to {}", self.profile), p));
        for (index, rule) in self
            .state
            .watch_folders
            .iter()
            .enumerate()
            .filter(|(_, r)| r.server == self.profile)
        {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        self.ring(
                            small(p, ("watch-edit", index), "Edit"),
                            format!("watch-edit-{index}"),
                            p,
                            cx,
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.select_watch(Some(index), cx)),
                        ),
                    )
                    .child(rule.path.clone()),
            );
        }
        panel = panel.child(
            self.ring(
                small(p, "watch-new", "New watched folder"),
                "watch-new",
                p,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| this.select_watch(None, cx))),
        );
        let rule = &self.watch_editor.rule;
        for (key, label) in FIELDS {
            panel = panel.child(self.row(label, key, p, cx));
        }
        type Toggle = fn(&mut WatchFolder) -> &mut bool;
        let options: [(&str, &str, bool, Toggle); 5] = [
            ("watch-recursive", "Watch subfolders", rule.recursive, |f| {
                &mut f.recursive
            }),
            ("watch-mirror", "Mirror subfolder paths", rule.mirror, |f| {
                &mut f.mirror
            }),
            (
                "watch-auto-label",
                "Use the subfolder path as the label when none is set",
                rule.auto_label,
                |f| &mut f.auto_label,
            ),
            (
                "watch-start",
                "Start torrents when added",
                rule.start,
                |f| &mut f.start,
            ),
            (
                "watch-trash",
                "Move confirmed drops to Trash",
                rule.trash,
                |f| &mut f.trash,
            ),
        ];
        for (id, label, on, toggle) in options {
            if !rule.recursive && matches!(id, "watch-mirror" | "watch-auto-label") {
                continue;
            }
            panel = panel.child(
                self.ring(div().id(id), id, p, cx)
                    .debug_selector(move || id.into())
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .cursor_pointer()
                    .child(checkbox((id, 0usize), on, p))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let rule = &mut this.watch_editor.rule;
                        let flag = toggle(rule);
                        *flag = !*flag;
                        if !rule.recursive {
                            rule.mirror = false;
                            rule.auto_label = false;
                        }
                        this.watch_editor.message = None;
                        cx.notify();
                    })),
            );
        }
        let mut buttons = div()
            .flex()
            .gap(px(6.))
            .child(
                self.ring(
                    small(p, "watch-preview", "Preview routing"),
                    "watch-preview",
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.watch_editor.preview = true;
                    cx.notify();
                })),
            )
            .child(
                self.ring(
                    small(p, "watch-save", "Save watched folder"),
                    "watch-save",
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_watch(cx))),
            );
        if let Some(index) = self.watch_editor.selected {
            buttons = buttons.child(
                self.ring(
                    small(p, "watch-remove", "Stop watching"),
                    "watch-remove",
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(
                        move |s| {
                            s.watch_folders.remove(index);
                        },
                        cx,
                    );
                    this.select_watch(None, cx);
                })),
            );
        }
        panel = panel.child(buttons);
        if self.watch_editor.preview {
            let example = self.watch_editor.example.trim();
            let example = if !example.is_empty() {
                example
            } else if rule.recursive {
                "TV/Series/example.torrent"
            } else {
                "example.torrent"
            };
            let preview = rule
                .clone()
                .normalize()
                .and_then(|rule| route(&rule, example, &self.global.default_dir))
                .map(|place| placement_summary(&place))
                .unwrap_or_else(|e| e);
            panel = panel.child(hint(&preview, p));
        }
        if let Some(message) = &self.watch_editor.message {
            panel = panel.child(hint(message, p));
        }
        let mut history: BTreeMap<&str, Vec<&WatchImport>> = BTreeMap::new();
        for item in self
            .state
            .watch_history
            .iter()
            .filter(|i| i.server == self.profile)
        {
            history.entry(&item.folder).or_default().push(item);
        }
        panel = panel.child(section_title("Import history"));
        if history.is_empty() {
            panel = panel.child(hint("No drops yet.", p));
        }
        for (folder, items) in history {
            panel = panel.child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(folder.to_owned()),
            );
            for item in items.into_iter().take(8) {
                let date = jiff::Timestamp::from_second(item.at)
                    .map(|t| {
                        t.to_zoned(jiff::tz::TimeZone::system())
                            .strftime("%b %d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let file = if item.file.is_empty() {
                    "Watch folder"
                } else {
                    &item.file
                };
                panel = panel.child(hint(
                    format!("{date} · {} · {file} — {}", item.status, item.message),
                    p,
                ));
            }
        }
        panel.into_any_element()
    }
}
