//! Bundled assets: Blackbird Sans (Inter) and Blackbird Mono (OpenMono), both OFL (see
//! `assets/fonts/Inter-LICENSE.txt` and `OpenMono-LICENSE.txt`), and the design's icons
//! (Lucide, ISC, see `assets/icons/LICENSE.txt`).

use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

macro_rules! embed {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $path)) as &[u8])),*]
    };
}

const FILES: &[(&str, &[u8])] = embed!(
    "icons/plus.svg",
    "icons/link.svg",
    "icons/play.svg",
    "icons/pause.svg",
    "icons/trash.svg",
    "icons/arrow-up.svg",
    "icons/arrow-down.svg",
    "icons/search.svg",
    "icons/gauge.svg",
    "icons/settings.svg",
    "icons/folder.svg",
    "icons/globe.svg",
    "icons/chevron-down.svg",
    "icons/chevron-up.svg",
    "icons/file.svg",
    "icons/stop.svg",
    "icons/refresh.svg",
    "icons/x.svg",
    "icons/check.svg",
    "icons/copy.svg",
    "icons/chevron-right.svg",
    "icons/target.svg",
    "icons/triangle-down.svg",
    "icons/triangle-up.svg",
    "icons/alert.svg",
    "icons/info.svg",
    "icons/turtle.svg",
    "icons/delete.svg",
    "icons/more.svg",
    "icons/transfers.svg",
    "icons/clock.svg",
    "icons/server.svg",
    "icons/bell.svg",
    "icons/command.svg",
);

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/BlackbirdSans-Regular.ttf"),
    include_bytes!("../assets/fonts/BlackbirdSans-Medium.ttf"),
    include_bytes!("../assets/fonts/BlackbirdSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/BlackbirdMono-Regular.ttf"),
];

pub const SANS: &str = "Blackbird Sans";
pub const MONO: &str = "Blackbird Mono";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// Register the bundled fonts with GPUI's text system.
pub fn load_fonts(cx: &mut App) {
    let fonts = FONTS.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        tracing::warn!("failed to load bundled fonts: {e}");
    }
}

/// An icon by name (`"play"` → `icons/play.svg`).
pub fn icon_path(name: &str) -> SharedString {
    format!("icons/{name}.svg").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_asset_loads() {
        for (path, bytes) in FILES {
            assert!(!bytes.is_empty(), "{path}");
            assert!(Assets.load(path).unwrap().is_some());
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
        assert_eq!(Assets.list("icons/").unwrap().len(), FILES.len());
    }
}
