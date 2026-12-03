//! The tray icon (plan E9.3). GPUI has no tray API, so on Linux this speaks the
//! StatusNotifierItem protocol over D-Bus (KDE, GNOME with AppIndicator, most panels).
//! Menu clicks come back to the app as [`TrayCommand`]s.

use blackbird_core::format;

/// What the tray asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    /// The icon was clicked at this screen position (0, 0 when the tray doesn't say):
    /// open or close the popover (E25.5).
    Popover {
        x: i32,
        y: i32,
    },
    PauseAll,
    ResumeAll,
    ToggleAlt,
    Quit,
}

/// What the tray shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrayState {
    pub down: u64,
    pub up: u64,
    pub alt: bool,
    pub connected: bool,
    /// Show the rates in the tooltip (Preferences › General, E25.4).
    pub rates: bool,
    /// The busiest torrents, for the menu (E25.5): name, progress, time left or rate.
    pub active: Vec<(String, f32, String)>,
}

impl TrayState {
    pub fn tooltip(&self) -> String {
        if !self.connected {
            return "Not connected".into();
        }
        if !self.rates {
            return if self.alt {
                "Connected · alternative limits on".into()
            } else {
                "Connected".into()
            };
        }
        let alt = if self.alt {
            " · alternative limits on"
        } else {
            ""
        };
        format!(
            "↓ {}  ↑ {}{alt}",
            format::rate(self.down),
            format::rate(self.up)
        )
    }
}

struct RsTray {
    tx: async_channel::Sender<TrayCommand>,
    state: TrayState,
    icon: Vec<ksni::Icon>,
}

impl RsTray {
    fn send(&self, c: TrayCommand) {
        let _ = self.tx.try_send(c);
    }
}

impl ksni::Tray for RsTray {
    fn id(&self) -> String {
        "blackbird".into()
    }

    fn title(&self) -> String {
        "Blackbird".into()
    }

    fn icon_name(&self) -> String {
        "blackbird".into()
    }

    // Also send pixels, for running without the icon installed.
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Blackbird".into(),
            description: self.state.tooltip(),
            ..Default::default()
        }
    }

    fn activate(&mut self, x: i32, y: i32) {
        self.send(TrayCommand::Popover { x, y });
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{CheckmarkItem, StandardItem};
        let item = |label: &str, c: TrayCommand, enabled: bool| {
            StandardItem {
                label: label.into(),
                enabled,
                activate: Box::new(move |t: &mut Self| t.send(c)),
                ..Default::default()
            }
            .into()
        };
        let on = self.state.connected;
        // Richer menu (E25.5): the rates and the busiest torrents, for trays where the
        // popover can't open (GNOME's AppIndicator, or no layer shell).
        let info = |label: String| -> ksni::MenuItem<Self> {
            StandardItem {
                label,
                enabled: false,
                ..Default::default()
            }
            .into()
        };
        let mut items = Vec::new();
        if on {
            items.push(info(format!(
                "↓ {}   ↑ {}",
                format::rate(self.state.down),
                format::rate(self.state.up)
            )));
            for (name, progress, detail) in self.state.active.iter().take(4) {
                let name: String = name.chars().take(40).collect();
                items.push(info(format!(
                    "{name} · {} · {detail}",
                    format::percent(*progress)
                )));
            }
            items.push(ksni::MenuItem::Separator);
        }
        items.extend([
            item("Show Blackbird", TrayCommand::Show, true),
            ksni::MenuItem::Separator,
            item("Pause all", TrayCommand::PauseAll, on),
            item("Resume all", TrayCommand::ResumeAll, on),
            CheckmarkItem {
                label: "Alternative speed limits".into(),
                checked: self.state.alt,
                enabled: on,
                activate: Box::new(|t: &mut Self| t.send(TrayCommand::ToggleAlt)),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            item("Quit", TrayCommand::Quit, true),
        ]);
        items
    }
}

/// A running tray icon. Dropping it removes the icon.
pub struct Tray {
    handle: ksni::blocking::Handle<RsTray>,
    shown: TrayState,
}

impl Tray {
    /// Register the icon; `None` if there's no session bus.
    pub fn spawn(tx: async_channel::Sender<TrayCommand>) -> Option<Tray> {
        use ksni::blocking::TrayMethods;
        // StatusNotifierItem is a D-Bus protocol: Linux desktops only.
        if !cfg!(target_os = "linux") {
            return None;
        }
        let tray = RsTray {
            tx,
            state: TrayState::default(),
            icon: icon(),
        };
        match tray.spawn() {
            Ok(handle) => Some(Tray {
                handle,
                shown: TrayState::default(),
            }),
            Err(e) => {
                tracing::warn!("no tray icon: {e}");
                None
            }
        }
    }

    /// Show new rates and state. Cheap when nothing visible changed; the D-Bus update
    /// itself runs off the UI thread.
    pub fn set(&mut self, state: TrayState) {
        // Rates are shown rounded, so ignore changes below what the tooltip shows.
        let same = |a: u64, b: u64| format::rate(a) == format::rate(b);
        if same(state.down, self.shown.down)
            && same(state.up, self.shown.up)
            && state.alt == self.shown.alt
            && state.connected == self.shown.connected
        {
            return;
        }
        self.shown = state.clone();
        let handle = self.handle.clone();
        std::thread::spawn(move || {
            handle.update(|t| t.state = state);
        });
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = self.handle.shutdown();
    }
}

/// The app icon as ARGB32 pixmaps.
fn icon() -> Vec<ksni::Icon> {
    [
        &include_bytes!("../../../packaging/linux/icons/blackbird-32.png")[..],
        &include_bytes!("../../../packaging/linux/icons/blackbird-64.png")[..],
    ]
    .iter()
    .filter_map(|png| argb(png))
    .collect()
}

fn argb(png_bytes: &[u8]) -> Option<ksni::Icon> {
    let mut decoder = png::Decoder::new(png_bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    let data = buf[..info.buffer_size()]
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [a, r, g, b])
        .collect();
    Some(ksni::Icon {
        width: info.width as i32,
        height: info.height as i32,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_decodes_to_argb() {
        let icons = icon();
        assert_eq!(icons.len(), 2);
        assert_eq!(
            (icons[0].width, icons[0].height, icons[0].data.len()),
            (32, 32, 32 * 32 * 4)
        );
    }

    #[test]
    fn tooltip_text() {
        let s = TrayState {
            down: 2 << 20,
            up: 0,
            alt: true,
            connected: true,
            rates: true,
            active: Vec::new(),
        };
        assert!(
            s.tooltip().contains("2.0 MiB/s") && s.tooltip().ends_with("alternative limits on"),
            "{}",
            s.tooltip()
        );
        assert_eq!(TrayState::default().tooltip(), "Not connected");
        // Rates can be left out of the tray (E25.4).
        let quiet = TrayState { rates: false, ..s };
        assert_eq!(quiet.tooltip(), "Connected · alternative limits on");
    }
}
