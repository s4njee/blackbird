//! App actions and their default key bindings (plan E3.3). `secondary` is Cmd on macOS and
//! Ctrl elsewhere, matching the design's ⌘ shortcuts.

use gpui::{App, KeyBinding, actions};

actions!(
    blackbird,
    [
        AddTorrent,
        AddMagnet,
        Resume,
        Pause,
        Stop,
        Remove,
        RemoveWithData,
        Recheck,
        Reannounce,
        FocusFilter,
        ClearFilter,
        OpenSettings,
        SelectAll,
        ClearSelection,
        QueueUp,
        QueueDown,
        ToggleSidebar,
        ToggleDetails,
        ShowConnection,
        SelectPrevious,
        SelectNext,
        ExtendPrevious,
        ExtendNext,
        SelectPageUp,
        SelectPageDown,
        SelectFirst,
        SelectLast,
        Quit,
        PauseAll,
        ResumeAll,
        ToggleAltLimits,
        FocusNext,
        FocusPrevious,
    ]
);

/// Where a binding applies: everywhere in the main window, or only in the table.
pub const WINDOW: &str = "BlackbirdWindow";
pub const TABLE: &str = "TorrentTable";
pub const FILTER_BOX: &str = "FilterBox";

/// One row of the shortcut list (also used for tooltips).
pub struct Shortcut {
    pub keys: &'static str,
    pub label: &'static str,
}

/// The default shortcuts, for the Settings window.
pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        keys: "secondary-o",
        label: "Add torrent file",
    },
    Shortcut {
        keys: "secondary-u",
        label: "Add magnet link",
    },
    Shortcut {
        keys: "secondary-r",
        label: "Resume",
    },
    Shortcut {
        keys: "secondary-p",
        label: "Pause",
    },
    Shortcut {
        keys: "secondary-shift-r",
        label: "Force recheck",
    },
    Shortcut {
        keys: "delete",
        label: "Remove",
    },
    Shortcut {
        keys: "shift-delete",
        label: "Remove and delete data",
    },
    Shortcut {
        keys: "secondary-f",
        label: "Filter",
    },
    Shortcut {
        keys: "escape",
        label: "Clear filter",
    },
    Shortcut {
        keys: "secondary-a",
        label: "Select all",
    },
    Shortcut {
        keys: "secondary-up",
        label: "Move up in queue",
    },
    Shortcut {
        keys: "secondary-down",
        label: "Move down in queue",
    },
    Shortcut {
        keys: "secondary-alt-p",
        label: "Pause all",
    },
    Shortcut {
        keys: "secondary-alt-r",
        label: "Resume all",
    },
    Shortcut {
        keys: "secondary-l",
        label: "Alternative speed limits",
    },
    Shortcut {
        keys: "secondary-i",
        label: "Show or hide the inspector",
    },
    Shortcut {
        keys: "secondary-b",
        label: "Show or hide the source list",
    },
    Shortcut {
        keys: "secondary-,",
        label: "Settings",
    },
    Shortcut {
        keys: "secondary-q",
        label: "Quit",
    },
];

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-o", AddTorrent, Some(WINDOW)),
        KeyBinding::new("secondary-u", AddMagnet, Some(WINDOW)),
        KeyBinding::new("secondary-r", Resume, Some(WINDOW)),
        KeyBinding::new("secondary-p", Pause, Some(WINDOW)),
        KeyBinding::new("secondary-shift-r", Recheck, Some(WINDOW)),
        KeyBinding::new("secondary-f", FocusFilter, Some(WINDOW)),
        KeyBinding::new("secondary-,", OpenSettings, Some(WINDOW)),
        KeyBinding::new("tab", FocusNext, Some(WINDOW)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(WINDOW)),
        KeyBinding::new("secondary-alt-p", PauseAll, Some(WINDOW)),
        KeyBinding::new("secondary-alt-r", ResumeAll, Some(WINDOW)),
        KeyBinding::new("secondary-l", ToggleAltLimits, Some(WINDOW)),
        KeyBinding::new("secondary-up", QueueUp, Some(WINDOW)),
        KeyBinding::new("secondary-down", QueueDown, Some(WINDOW)),
        KeyBinding::new("secondary-b", ToggleSidebar, Some(WINDOW)),
        KeyBinding::new("secondary-i", ToggleDetails, Some(WINDOW)),
        KeyBinding::new("secondary-j", ToggleDetails, Some(WINDOW)),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("delete", Remove, Some(TABLE)),
        KeyBinding::new("backspace", Remove, Some(TABLE)),
        KeyBinding::new("shift-delete", RemoveWithData, Some(TABLE)),
        KeyBinding::new("shift-backspace", RemoveWithData, Some(TABLE)),
        KeyBinding::new("secondary-a", SelectAll, Some(TABLE)),
        KeyBinding::new("escape", ClearSelection, Some(TABLE)),
        KeyBinding::new("up", SelectPrevious, Some(TABLE)),
        KeyBinding::new("down", SelectNext, Some(TABLE)),
        KeyBinding::new("shift-up", ExtendPrevious, Some(TABLE)),
        KeyBinding::new("shift-down", ExtendNext, Some(TABLE)),
        KeyBinding::new("pageup", SelectPageUp, Some(TABLE)),
        KeyBinding::new("pagedown", SelectPageDown, Some(TABLE)),
        KeyBinding::new("home", SelectFirst, Some(TABLE)),
        KeyBinding::new("end", SelectLast, Some(TABLE)),
        KeyBinding::new("escape", ClearFilter, Some(FILTER_BOX)),
    ]);
}

/// Apply `[keys]` overrides from the config (bound after the defaults, so they win).
/// Returns the names that didn't match an action or keystroke.
pub fn bind_overrides(
    cx: &mut App,
    overrides: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let mut bad = Vec::new();
    for (name, keys) in overrides {
        let binding = match name.as_str() {
            "AddTorrent" => KeyBinding::new(keys, AddTorrent, Some(WINDOW)),
            "AddMagnet" => KeyBinding::new(keys, AddMagnet, Some(WINDOW)),
            "Resume" => KeyBinding::new(keys, Resume, Some(WINDOW)),
            "Pause" => KeyBinding::new(keys, Pause, Some(WINDOW)),
            "Stop" => KeyBinding::new(keys, Stop, Some(WINDOW)),
            "Recheck" => KeyBinding::new(keys, Recheck, Some(WINDOW)),
            "Reannounce" => KeyBinding::new(keys, Reannounce, Some(WINDOW)),
            "FocusFilter" => KeyBinding::new(keys, FocusFilter, Some(WINDOW)),
            "OpenSettings" => KeyBinding::new(keys, OpenSettings, Some(WINDOW)),
            "QueueUp" => KeyBinding::new(keys, QueueUp, Some(WINDOW)),
            "QueueDown" => KeyBinding::new(keys, QueueDown, Some(WINDOW)),
            "ToggleSidebar" => KeyBinding::new(keys, ToggleSidebar, Some(WINDOW)),
            "ToggleDetails" => KeyBinding::new(keys, ToggleDetails, Some(WINDOW)),
            "ShowConnection" => KeyBinding::new(keys, ShowConnection, Some(WINDOW)),
            "Remove" => KeyBinding::new(keys, Remove, Some(TABLE)),
            "RemoveWithData" => KeyBinding::new(keys, RemoveWithData, Some(TABLE)),
            "SelectAll" => KeyBinding::new(keys, SelectAll, Some(TABLE)),
            "ClearSelection" => KeyBinding::new(keys, ClearSelection, Some(TABLE)),
            "Quit" => KeyBinding::new(keys, Quit, None),
            "PauseAll" => KeyBinding::new(keys, PauseAll, Some(WINDOW)),
            "ResumeAll" => KeyBinding::new(keys, ResumeAll, Some(WINDOW)),
            "ToggleAltLimits" => KeyBinding::new(keys, ToggleAltLimits, Some(WINDOW)),
            _ => {
                bad.push(name.clone());
                continue;
            }
        };
        cx.bind_keys([binding]);
    }
    bad
}

/// Human-readable shortcut for tooltips (`Ctrl+R` / `⌘R`).
pub fn keys(binding: &str) -> String {
    let mac = cfg!(target_os = "macos");
    binding
        .split('-')
        .map(|k| match k {
            "secondary" if mac => "⌘".to_owned(),
            "secondary" => "Ctrl".to_owned(),
            "shift" if mac => "⇧".to_owned(),
            "shift" => "Shift".to_owned(),
            "up" => "↑".to_owned(),
            "down" => "↓".to_owned(),
            "delete" => "Del".to_owned(),
            other => other.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(if mac { "" } else { "+" })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shortcut_labels() {
        if !cfg!(target_os = "macos") {
            assert_eq!(super::keys("secondary-shift-r"), "Ctrl+Shift+R");
            assert_eq!(super::keys("secondary-up"), "Ctrl+↑");
        }
    }
}
