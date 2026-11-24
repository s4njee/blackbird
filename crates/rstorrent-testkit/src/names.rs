//! Deterministic, realistic-looking names for synthetic torrents.

pub const CATEGORIES: &[&str] = &[
    "Linux ISOs",
    "Media",
    "Software",
    "Archives",
    "Datasets",
    "",
];

const DISTROS: &[&str] = &[
    "archlinux",
    "ubuntu",
    "debian",
    "fedora",
    "nixos",
    "opensuse",
    "mint",
    "alpine",
    "kali",
    "manjaro",
    "void",
    "gentoo",
    "rocky",
    "alma",
    "endeavouros",
    "cachyos",
    "pop-os",
    "elementary",
];
const MEDIA: &[&str] = &[
    "Sintel",
    "Big Buck Bunny",
    "Tears of Steel",
    "Elephants Dream",
    "Cosmos Laundromat",
    "Spring",
    "Agent 327",
    "Caminandes",
    "Glass Half",
    "Hero",
    "Charge",
    "Sprite Fright",
];
const SOFTWARE: &[&str] = &[
    "LibreOffice",
    "Blender",
    "GIMP",
    "Krita",
    "Inkscape",
    "Godot",
    "OBS Studio",
    "Kdenlive",
    "Audacity",
    "FreeCAD",
    "KiCad",
    "Ardour",
];
const ARCHIVES: &[&str] = &[
    "Prelinger Archives",
    "wikipedia_en_all_maxi",
    "Gutenberg DVD",
    "stackexchange dump",
    "Internet Archive scan",
    "NASA imagery",
    "OpenStreetMap planet",
    "Common Crawl segment",
];

/// Tracker hosts with a rough power-law popularity (earlier = more torrents).
pub const TRACKERS: &[&str] = &[
    "academictorrents.com",
    "bt1.archive.org",
    "torrent.ubuntu.com",
    "tracker.opentrackr.org",
    "bttracker.debian.org",
    "torrent.fedoraproject.org",
    "tracker.opensuse.org",
    "tracker.archlinux.org",
    "tracker.kali.org",
    "download.documentfoundation.org",
    "tracker.blender.org",
    "tracker.nixos.org",
    "open.demonii.com",
    "tracker.torrent.eu.org",
    "explodie.org",
    "tracker.tiny-vps.com",
    "tracker.moeking.me",
    "opentracker.i2p.rocks",
];

pub fn name_for(rng: &mut fastrand::Rng, category: &str, serial: usize) -> String {
    match category {
        "Linux ISOs" => format!(
            "{}-{}.{:02}.{}-x86_64.iso",
            rng.choice(DISTROS).unwrap(),
            2020 + rng.usize(..7),
            rng.usize(1..13),
            serial
        ),
        "Media" => format!(
            "{} ({}) {} {}",
            rng.choice(MEDIA).unwrap(),
            2006 + rng.usize(..20),
            *rng.choice(["1080p", "4K", "4K DCP master", "720p"].iter())
                .unwrap(),
            serial
        ),
        "Software" => format!(
            "{}_{}.{}.{}_Linux_x86-64_{serial}.tar.gz",
            rng.choice(SOFTWARE).unwrap(),
            rng.usize(1..30),
            rng.usize(..10),
            rng.usize(..10)
        ),
        "Datasets" => format!(
            "dataset-{:05}-{}",
            serial,
            rng.alphanumeric().to_ascii_lowercase()
        ),
        _ => format!(
            "{} {} — part {serial}",
            rng.choice(ARCHIVES).unwrap(),
            1950 + rng.usize(..75)
        ),
    }
}

/// Pick a tracker host index with a skewed distribution.
pub fn tracker_index(rng: &mut fastrand::Rng) -> usize {
    let x = rng.f64();
    ((x * x * x) * TRACKERS.len() as f64) as usize % TRACKERS.len()
}
