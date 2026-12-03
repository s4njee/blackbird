//! Torrent table columns: frame 2a's eight defaults (E24.4) and v1's others (E4.4).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnId {
    Queue,
    Name,
    Size,
    Progress,
    Status,
    Seeds,
    Peers,
    Down,
    Up,
    Eta,
    Ratio,
    Tracker,
    Added,
    // Optional (hidden by default).
    Downloaded,
    Uploaded,
    Remaining,
    SavePath,
    Category,
    CompletedOn,
    InfoHash,
    /// Per-torrent speed limits (E8.3).
    Limits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

/// Static facts about a column.
#[derive(Debug, Clone, Copy)]
pub struct ColumnSpec {
    pub id: ColumnId,
    pub title: &'static str,
    /// Design width in px; `Name` flexes from this minimum.
    pub width: f32,
    pub min_width: f32,
    pub align: Align,
    /// Numbers, drawn with tabular figures.
    pub numeric: bool,
    pub default_visible: bool,
}

const fn spec(
    id: ColumnId,
    title: &'static str,
    width: f32,
    align: Align,
    numeric: bool,
    default_visible: bool,
) -> ColumnSpec {
    ColumnSpec {
        id,
        title,
        width,
        min_width: 32.0,
        align,
        numeric,
        default_visible,
    }
}

/// Every column: frame 2a's defaults first, in its order, then v1's others (hidden by
/// default, from the header menu).
pub const SPECS: &[ColumnSpec] = &[
    ColumnSpec {
        min_width: 120.0,
        ..spec(ColumnId::Name, "Name", 220.0, Align::Left, false, true)
    },
    spec(ColumnId::Size, "Size", 76.0, Align::Right, true, true),
    spec(ColumnId::Progress, "Done", 108.0, Align::Left, true, true),
    spec(ColumnId::Down, "Down", 80.0, Align::Right, true, true),
    spec(ColumnId::Up, "Up", 80.0, Align::Right, true, true),
    spec(ColumnId::Eta, "ETA", 64.0, Align::Right, true, true),
    spec(ColumnId::Ratio, "Ratio", 50.0, Align::Right, true, true),
    spec(ColumnId::Category, "Label", 84.0, Align::Left, false, true),
    spec(ColumnId::Queue, "#", 32.0, Align::Right, true, false),
    spec(ColumnId::Status, "Status", 100.0, Align::Left, false, false),
    spec(ColumnId::Seeds, "Seeds", 80.0, Align::Right, true, false),
    spec(ColumnId::Peers, "Peers", 72.0, Align::Right, true, false),
    spec(
        ColumnId::Tracker,
        "Tracker",
        120.0,
        Align::Left,
        false,
        false,
    ),
    spec(ColumnId::Added, "Added", 104.0, Align::Left, true, false),
    spec(
        ColumnId::Downloaded,
        "Downloaded",
        88.0,
        Align::Right,
        true,
        false,
    ),
    spec(
        ColumnId::Uploaded,
        "Uploaded",
        88.0,
        Align::Right,
        true,
        false,
    ),
    spec(
        ColumnId::Remaining,
        "Remaining",
        88.0,
        Align::Right,
        true,
        false,
    ),
    spec(
        ColumnId::SavePath,
        "Save path",
        200.0,
        Align::Left,
        false,
        false,
    ),
    spec(
        ColumnId::CompletedOn,
        "Completed on",
        120.0,
        Align::Left,
        true,
        false,
    ),
    spec(
        ColumnId::InfoHash,
        "Info hash",
        160.0,
        Align::Left,
        true,
        false,
    ),
    spec(ColumnId::Limits, "Limits", 130.0, Align::Left, true, false),
];

impl ColumnId {
    pub fn spec(self) -> &'static ColumnSpec {
        SPECS
            .iter()
            .find(|s| s.id == self)
            .expect("every column has a spec")
    }
}

/// One column's user settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColumnState {
    pub id: ColumnId,
    pub width: f32,
    pub visible: bool,
}

/// Order (= vector order), widths and visibility; persisted in `state.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ColumnLayout(pub Vec<ColumnState>);

impl Default for ColumnLayout {
    fn default() -> Self {
        ColumnLayout(
            SPECS
                .iter()
                .map(|s| ColumnState {
                    id: s.id,
                    width: s.width,
                    visible: s.default_visible,
                })
                .collect(),
        )
    }
}

impl ColumnLayout {
    pub fn visible(&self) -> impl Iterator<Item = &ColumnState> {
        self.0.iter().filter(|c| c.visible)
    }

    /// Fix a layout read from disk: drop duplicates, add new columns, clamp widths, and
    /// never hide Name.
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.0.retain(|c| seen.insert(c.id));
        for s in SPECS {
            if !seen.contains(&s.id) {
                self.0.push(ColumnState {
                    id: s.id,
                    width: s.width,
                    visible: s.default_visible,
                });
            }
        }
        for c in &mut self.0 {
            c.width = c.width.clamp(c.id.spec().min_width, 800.0);
            if c.id == ColumnId::Name {
                c.visible = true;
            }
        }
    }

    pub fn set_width(&mut self, id: ColumnId, width: f32) {
        if let Some(c) = self.0.iter_mut().find(|c| c.id == id) {
            c.width = width.clamp(id.spec().min_width, 800.0);
        }
    }

    /// Toggle visibility (Name always stays).
    pub fn toggle(&mut self, id: ColumnId) {
        if id == ColumnId::Name {
            return;
        }
        if let Some(c) = self.0.iter_mut().find(|c| c.id == id) {
            c.visible = !c.visible;
        }
    }

    /// Move `id` to where `before` is (drag to reorder).
    pub fn move_before(&mut self, id: ColumnId, before: ColumnId) {
        if id == before {
            return;
        }
        let Some(from) = self.0.iter().position(|c| c.id == id) else {
            return;
        };
        let col = self.0.remove(from);
        let to = self
            .0
            .iter()
            .position(|c| c.id == before)
            .unwrap_or(self.0.len());
        self.0.insert(to, col);
    }

    /// Total fixed width of visible columns (Name counted at its minimum width).
    pub fn min_total_width(&self) -> f32 {
        self.visible().map(|c| c.width).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_design() {
        let l = ColumnLayout::default();
        let ids: Vec<_> = l.visible().map(|c| c.id).collect();
        // Frame 2a: Name, Size, Done, Down, Up, ETA, Ratio, Label.
        assert_eq!(
            ids,
            [
                ColumnId::Name,
                ColumnId::Size,
                ColumnId::Progress,
                ColumnId::Down,
                ColumnId::Up,
                ColumnId::Eta,
                ColumnId::Ratio,
                ColumnId::Category,
            ]
        );
        assert_eq!(ColumnId::Progress.spec().title, "Done");
        assert_eq!(ColumnId::Category.spec().title, "Label");
        assert_eq!(l.0.len(), SPECS.len(), "the others stay in the header menu");
        assert_eq!(l.min_total_width(), 762.0);
    }

    #[test]
    fn edits_and_repair() {
        let mut l = ColumnLayout::default();
        l.toggle(ColumnId::Name);
        l.toggle(ColumnId::Ratio);
        assert!(l.0.iter().find(|c| c.id == ColumnId::Name).unwrap().visible);
        assert!(
            !l.0.iter()
                .find(|c| c.id == ColumnId::Ratio)
                .unwrap()
                .visible
        );
        l.move_before(ColumnId::Added, ColumnId::Size);
        assert_eq!(l.0[1].id, ColumnId::Added);
        l.set_width(ColumnId::Size, 2.0);
        assert_eq!(
            l.0.iter().find(|c| c.id == ColumnId::Size).unwrap().width,
            32.0
        );

        let mut broken = ColumnLayout(vec![
            ColumnState {
                id: ColumnId::Size,
                width: 72.0,
                visible: true,
            },
            ColumnState {
                id: ColumnId::Size,
                width: 99.0,
                visible: false,
            },
            ColumnState {
                id: ColumnId::Name,
                width: 10.0,
                visible: false,
            },
        ]);
        broken.repair();
        assert_eq!(broken.0.len(), SPECS.len());
        let name = broken.0.iter().find(|c| c.id == ColumnId::Name).unwrap();
        assert!(name.visible && name.width >= 120.0);
    }
}
