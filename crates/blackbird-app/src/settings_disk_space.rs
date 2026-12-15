use super::*;
use crate::shell::disk_space::{Config, View};

pub(super) struct Editor {
    draft: Config,
    view: View,
    message: Option<(bool, String)>,
}

impl Editor {
    pub(super) fn new(config: Config) -> Self {
        Self {
            draft: config,
            view: View::default(),
            message: None,
        }
    }
    pub(super) fn fields(&self) -> [(&'static str, String); 3] {
        [
            ("disk_percent", self.draft.minimum_percent.to_string()),
            ("disk_gib", self.draft.minimum_gib.to_string()),
            ("disk_folder", String::new()),
        ]
    }
    pub(super) fn clear_message(&mut self) {
        self.message = None;
    }
}

impl SettingsWindow {
    pub(crate) fn set_disk_space_status(
        &mut self,
        current: impl FnOnce(&str) -> View,
        cx: &mut Context<Self>,
    ) {
        self.disk.view = current(&self.profile);
        cx.notify();
    }

    pub(crate) fn disk_space_saved(
        &mut self,
        server: &str,
        result: Result<Config, String>,
        cx: &mut Context<Self>,
    ) {
        if self.profile != server {
            return;
        }
        self.disk.message = Some(match result {
            Ok(config) => {
                self.state
                    .disk_alerts
                    .insert(self.profile.clone(), config.clone());
                self.disk.draft = config;
                if let Some(field) = self.fields.get("disk_folder") {
                    field.update(cx, |f, cx| f.set_value(String::new(), cx));
                }
                (false, "Disk space settings saved.".into())
            }
            Err(error) => (true, format!("Could not save disk space settings. {error}")),
        });
        cx.notify();
    }

    fn add_disk_folder(&mut self, cx: &mut Context<Self>) {
        let path = self.text("disk_folder", cx);
        if path.trim().is_empty() {
            return;
        }
        let mut draft = self.disk.draft.clone();
        draft.folders.push(path);
        match draft.validated() {
            Ok(config) => {
                self.disk.draft = config;
                if let Some(field) = self.fields.get("disk_folder") {
                    field.update(cx, |f, cx| f.set_value(String::new(), cx));
                }
                self.disk.clear_message();
            }
            Err(error) => self.disk.message = Some((true, error)),
        }
        cx.notify();
    }

    fn save_disk_editor(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.disk.draft.clone();
        let percent = self.text("disk_percent", cx);
        let gib = self.text("disk_gib", cx);
        let (Ok(percent), Ok(gib)) = (percent.trim().parse(), gib.trim().parse()) else {
            self.disk.message = Some((
                true,
                "Use whole numbers for both thresholds. Use 0 to turn one off.".into(),
            ));
            cx.notify();
            return;
        };
        draft.minimum_percent = percent;
        draft.minimum_gib = gib;
        let pending = self.text("disk_folder", cx);
        if !pending.trim().is_empty() {
            draft.folders.push(pending);
        }
        match draft.validated() {
            Ok(config) => cx.emit(SettingsEvent::SaveDiskSpace(self.profile.clone(), config)),
            Err(error) => self.disk.message = Some((true, error)),
        }
        cx.notify();
    }

    pub(super) fn disk_space_section(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(8.))
            .border_t_1()
            .border_color(p.border)
            .child(section_title("Disk space warnings"))
            .child(self.check(
                "set-notify-disk",
                "Enable low disk space warnings",
                self.state.notify_disk,
                p,
                cx,
            ));
        if self.profile.is_empty() {
            return panel
                .child(hint(
                    "Connect to a server to set its download locations and thresholds.",
                    p,
                ))
                .into_any_element();
        }
        let automatic = self.disk.draft.automatic;
        panel = panel.child(hint(format!("Settings for {}. Checks are read-only and never pause downloads.", self.profile), p))
            .child(self.ring(div().id("disk-automatic"), "disk-automatic", p, cx)
                .flex().items_center().gap(px(8.)).cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.disk.draft.automatic = !this.disk.draft.automatic;
                    this.disk.clear_message();
                    cx.notify();
                }))
                .child(checkbox("disk-auto-check", automatic, p))
                .child("Monitor download locations automatically"))
            .child(hint("Automatic locations include the default folder, configured roots and mounts, and unfinished torrents. Enter additional folders as rTorrent sees them.", p))
            .child(self.row("Minimum free space (%)", "disk_percent", p, cx))
            .child(self.row("Minimum free space (GiB)", "disk_gib", p, cx))
            .child(hint("Warn below either threshold. Set one to 0 to turn it off.", p))
            .child(self.row("Additional folder", "disk_folder", p, cx))
            .child(self.ring(small(p, "disk-add", "Add folder"), "disk-add", p, cx)
                .on_click(cx.listener(|this, _, _, cx| this.add_disk_folder(cx))));
        for (i, path) in self.disk.draft.folders.iter().enumerate() {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().min_w_0().child(SharedString::from(path.clone())))
                    .child(
                        self.ring(
                            small(p, ("disk-remove", i), "Remove"),
                            format!("disk-remove-{i}"),
                            p,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if i < this.disk.draft.folders.len() {
                                this.disk.draft.folders.remove(i);
                            }
                            this.disk.clear_message();
                            cx.notify();
                        })),
                    ),
            );
        }
        panel = panel.child(
            self.ring(
                small(p, "disk-save", "Save disk space settings"),
                "disk-save",
                p,
                cx,
            )
            .debug_selector(|| "disk-save".into())
            .on_click(cx.listener(|this, _, _, cx| this.save_disk_editor(cx))),
        );
        if let Some((error, message)) = &self.disk.message {
            panel = panel.child(
                div()
                    .text_color(if *error { p.danger } else { p.success })
                    .child(SharedString::from(message.clone())),
            );
        }
        panel = panel.child(section_title("Monitored filesystems"));
        if !self.state.notify_disk {
            return panel
                .child(hint("Disk space warnings are off.", p))
                .into_any_element();
        }
        if let Some(at) = self.disk.view.checked {
            panel = panel.child(hint(
                format!(
                    "Last checked {}. Space is checked about once a minute.",
                    crate::shell::support_view::time(at, true)
                ),
                p,
            ));
            if self.disk.view.volumes.is_empty() {
                panel = panel.child(hint(
                    "No download locations are being monitored for this server.",
                    p,
                ));
            }
        } else {
            panel = panel.child(hint(
                "Waiting for a space check. The desktop app must be connected to this server.",
                p,
            ));
        }
        for volume in &self.disk.view.volumes {
            let amount = if volume.low {
                format!("Low · {}", volume.amount())
            } else {
                volume.amount()
            };
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .py(px(4.))
                    .child(div().child(SharedString::from(volume.paths.join(" · "))))
                    .child(
                        div()
                            .text_color(if volume.low { p.warning } else { p.text_muted })
                            .child(amount),
                    ),
            );
        }
        panel.into_any_element()
    }
}
