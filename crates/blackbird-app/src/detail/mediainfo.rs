//! Media inspection runs locally, using a single seekable, read-only descriptor.
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use blackbird_core::profile::LocalPaths;
use gpui::{
    AppContext, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};
use serde_json::Value;

use super::{DetailPane, small_button};
use crate::theme::Palette;

const ARGS: &str = include_str!("../../../../web/internal/mediainfo/args.txt");
const MAX_OUTPUT: usize = 256 << 10;
const TOOL_MISSING: &str = "MediaInfo needs ffprobe from FFmpeg 6.1 or newer on this computer.";
const NO_MEDIA: &str = "No supported media streams were found in this file.";

#[derive(Debug)]
struct Track {
    title: String,
    fields: Vec<(&'static str, String)>,
}
impl Track {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            fields: Vec::new(),
        }
    }
    fn add(&mut self, label: &'static str, value: String) {
        if !value.is_empty() {
            self.fields.push((label, value));
        }
    }
}

#[derive(Debug)]
struct Report {
    tracks: Vec<Track>,
    truncated: bool,
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(256)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn value(row: &Value, key: &str) -> String {
    match row[key].as_str().unwrap_or_default() {
        "N/A" | "unknown" => String::new(),
        s => clean(s),
    }
}

fn number(row: &Value, key: &str) -> f64 {
    row[key]
        .as_f64()
        .or_else(|| row[key].as_str()?.parse().ok())
        .filter(|n| *n > 0. && *n <= 1e15)
        .unwrap_or_default()
}

fn unit(n: f64, suffix: &str) -> String {
    if n <= 0. || !n.is_finite() {
        String::new()
    } else if suffix.is_empty() {
        format!("{n}")
    } else {
        format!("{n} {suffix}")
    }
}

fn duration(n: f64) -> String {
    if n <= 0. {
        return String::new();
    }
    let ms = (n * 1000.).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn frame_rate(raw: &str) -> String {
    let ratio = raw
        .split_once('/')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
    ratio.map_or_else(String::new, |(a, b)| {
        unit(
            ((f64::from(a) / f64::from(b)) * 1000.).round() / 1000.,
            "fps",
        )
    })
}

fn parse(raw: &[u8], size: u64) -> Result<Report, String> {
    let root: Value = serde_json::from_slice(raw).map_err(|_| NO_MEDIA)?;
    let format = &root["format"];
    let mut general = Track::new("General");
    general.add("Container", value(format, "format_long_name"));
    general.add("Duration", duration(number(format, "duration")));
    general.add("File size", format!("{size} bytes"));
    general.add(
        "Overall bitrate",
        unit(number(format, "bit_rate") / 1000., "kb/s"),
    );
    let mut report = Report {
        tracks: vec![general],
        truncated: false,
    };
    let mut counts = [0; 4];
    for row in root["streams"].as_array().into_iter().flatten() {
        let disposition = &row["disposition"];
        let (index, kind) = match row["codec_type"].as_str() {
            Some("video") if number(disposition, "attached_pic") != 0. => (3, "Cover art"),
            Some("video") => (0, "Video"),
            Some("audio") => (1, "Audio"),
            Some("subtitle") => (2, "Subtitles"),
            _ => continue,
        };
        if report.tracks.len() >= 33 {
            report.truncated = true;
            break;
        }
        counts[index] += 1;
        let mut track = Track::new(format!("{kind} {}", counts[index]));
        let codec = value(row, "codec_long_name");
        track.add(
            "Codec",
            if codec.is_empty() {
                value(row, "codec_name")
            } else {
                codec
            },
        );
        track.add("Profile", value(row, "profile"));
        let (w, h) = (number(row, "width"), number(row, "height"));
        if w > 0. && h > 0. {
            track.add("Resolution", format!("{w:.0} × {h:.0}"));
        }
        track.add("Frame rate", frame_rate(&value(row, "avg_frame_rate")));
        for (label, key) in [
            ("Pixel format", "pix_fmt"),
            ("Color space", "color_space"),
            ("Color primaries", "color_primaries"),
            ("Color transfer", "color_transfer"),
        ] {
            track.add(label, value(row, key));
        }
        track.add("Sample rate", unit(number(row, "sample_rate"), "Hz"));
        track.add("Channels", unit(number(row, "channels"), ""));
        track.add("Channel layout", value(row, "channel_layout"));
        track.add("Bitrate", unit(number(row, "bit_rate") / 1000., "kb/s"));
        track.add("Language", value(&row["tags"], "language"));
        track.add("Title", value(&row["tags"], "title"));
        let flags: Vec<_> = [("default", "Default"), ("forced", "Forced")]
            .into_iter()
            .filter_map(|(key, label)| (number(disposition, key) != 0.).then_some(label))
            .collect();
        track.add("Flags", flags.join(", "));
        if !track.fields.is_empty() {
            report.tracks.push(track);
        }
    }
    if report.tracks.len() == 1 {
        return Err(NO_MEDIA.into());
    }
    Ok(report)
}

fn open_media(
    paths: &LocalPaths,
    directory: &str,
    relative: &str,
    size: u64,
) -> Result<File, String> {
    let remote_dir = Path::new(directory);
    let rel = Path::new(relative);
    if !remote_dir.is_absolute()
        || remote_dir.components().any(|c| c == Component::ParentDir)
        || rel.as_os_str().is_empty()
        || !rel.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("The torrent did not provide a safe file path.".into());
    }
    let remote = remote_dir.join(rel);
    let local = paths
        .to_local(remote.to_str().ok_or("The torrent path isn't readable.")?)
        .ok_or("The file isn't on this computer. Add a path mapping for its folder.")?;
    let root = if paths.same_machine {
        remote_dir.to_path_buf()
    } else {
        paths
            .map
            .iter()
            .filter(|m| remote.starts_with(&m.remote))
            .max_by_key(|m| m.remote.trim_end_matches('/').len())
            .map(|m| PathBuf::from(&m.local))
            .ok_or("The file isn't inside a mapped folder.")?
    };
    let unavailable = |_| "The completed file isn't readable on this computer.";
    let root = root.canonicalize().map_err(unavailable)?;
    let path = local.canonicalize().map_err(unavailable)?;
    let relative = path
        .strip_prefix(&root)
        .map_err(|_| "The file points outside its torrent or mapped folder.")?;
    let file = open_below(&root, relative).map_err(unavailable)?;
    let meta = file.metadata().map_err(unavailable)?;
    if !meta.is_file() || meta.len() != size {
        return Err("The completed file isn't a regular file of the expected size.".into());
    }
    Ok(file)
}

// Walk the resolved path from an open directory so a swapped link cannot
// redirect the inspection after the mapped-root check.
fn open_below(root: &Path, relative: &Path) -> io::Result<File> {
    use std::os::unix::ffi::OsStrExt;
    let mut dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)?;
    let mut components = relative.components().peekable();
    while let Some(Component::Normal(name)) = components.next() {
        let part = std::ffi::CString::new(name.as_bytes())?;
        let flags = libc::O_RDONLY
            | libc::O_CLOEXEC
            | libc::O_NOFOLLOW
            | libc::O_NONBLOCK
            | if components.peek().is_some() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // SAFETY: `dir` is live, `part` is NUL-terminated, and O_CREAT is absent.
        let fd = unsafe { libc::openat(dir.as_raw_fd(), part.as_ptr(), flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openat returned a fresh owned descriptor.
        dir = unsafe { File::from_raw_fd(fd) };
    }
    Ok(dir)
}

fn probe_program(file: &File) -> io::Result<Child> {
    let spawn = |program: &str| -> io::Result<Child> {
        Command::new(program)
            .args(ARGS.split_whitespace())
            .stdin(Stdio::from(file.try_clone()?))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    };
    let result = spawn("ffprobe");
    #[cfg(target_os = "macos")]
    let result = result.or_else(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            spawn("/opt/homebrew/bin/ffprobe").or_else(|_| spawn("/usr/local/bin/ffprobe"))
        } else {
            Err(err)
        }
    });
    result
}

fn inspect(file: &File, size: u64, cancel: &AtomicBool) -> Result<Report, String> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("Another file is being inspected. Try again shortly.".into());
    }
    struct Slot;
    impl Drop for Slot {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }
    let _slot = Slot;
    if cancel.load(Ordering::Acquire) {
        return Err("Inspection cancelled.".into());
    }
    let mut child = probe_program(file).map_err(|_| TOOL_MISSING)?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let read = |result: io::Result<_>| result.map_err(|_| "Could not read the media report.");
    std::thread::scope(|scope| -> Result<Report, String> {
        fn read_cap(reader: impl Read, max: usize) -> io::Result<Vec<u8>> {
            let mut data = Vec::new();
            reader.take((max + 1) as u64).read_to_end(&mut data)?;
            Ok(data)
        }
        let out = scope.spawn(move || read_cap(stdout, MAX_OUTPUT));
        let err = scope.spawn(move || read_cap(stderr, 8 << 10));
        let deadline = Instant::now() + Duration::from_secs(12);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline && !cancel.load(Ordering::Acquire) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(if result.is_err() {
                        "Could not inspect this file."
                    } else if cancel.load(Ordering::Acquire) {
                        "Inspection cancelled."
                    } else {
                        "The media inspection timed out."
                    }
                    .into());
                }
            }
        };
        let data = read(out.join().unwrap())?;
        let diagnostic = read(err.join().unwrap())?;
        if String::from_utf8_lossy(&diagnostic).contains("Protocol not found") {
            return Err(TOOL_MISSING.into());
        }
        if data.len() > MAX_OUTPUT {
            return Err("The file's media report is too large.".into());
        }
        if !status.success() {
            return Err(NO_MEDIA.into());
        }
        parse(&data, size)
    })
}

pub(super) struct Inspection {
    name: String,
    cancel: Arc<AtomicBool>,
    result: Option<Result<Report, String>>,
    scroll: gpui::ScrollHandle,
}

impl Drop for Inspection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl DetailPane {
    pub(super) fn inspect_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.files_for != self.focused || !self.paths.any() {
            return;
        }
        let Some(row) = self
            .files
            .get(index)
            .filter(|r| r.completed_chunks >= r.size_chunks)
        else {
            return;
        };
        let Some(directory) = ({
            let store = self.store.read().unwrap();
            self.focused
                .and_then(|h| store.id(&h))
                .map(|r| store.cold(r).directory.to_string())
        }) else {
            return;
        };
        let paths = self.paths.clone();
        let (relative, size) = (row.path.clone(), row.size_bytes);
        let name = clean(relative.rsplit('/').next().unwrap_or(&relative));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = cancel.clone();
        self.media = Some(Inspection {
            name,
            cancel: cancel.clone(),
            result: None,
            scroll: gpui::ScrollHandle::new(),
        });
        let task = cx.background_spawn(async move {
            let file = open_media(&paths, &directory, &relative, size)?;
            inspect(&file, size, &worker)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(media) = this
                    .media
                    .as_mut()
                    .filter(|m| !m.cancel.load(Ordering::Acquire))
                {
                    // A report for a closed or superseded inspection never replaces a new one.
                    if Arc::ptr_eq(&media.cancel, &cancel) {
                        media.result = Some(result);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn media_panel(
        &self,
        media: &Inspection,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut controls = div().flex().gap(px(8.)).items_center().child(
            small_button("media-back", "Back to files", false, p)
                .debug_selector(|| "media-back".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.media = None;
                    cx.notify();
                })),
        );
        if let Some(Ok(report)) = &media.result {
            let mut copy = vec![media.name.clone()];
            for track in &report.tracks {
                let mut text = track.title.clone();
                for (label, value) in &track.fields {
                    text.push_str(&format!("\n{label}: {value}"));
                }
                copy.push(text);
            }
            if report.truncated {
                copy.push("Additional streams omitted.".into());
            }
            let text = copy.join("\n\n");
            controls = controls.child(
                small_button("media-copy", "Copy report", false, p)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(text.clone(), cx))),
            );
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .min_w_0()
            .child(
                div()
                    .text_color(p.text)
                    .child(SharedString::from(media.name.clone())),
            );
        match &media.result {
            None => body = body.child(div().text_color(p.text_muted).child("Inspecting the file…")),
            Some(Err(error)) => {
                body = body.child(
                    div()
                        .text_color(p.danger)
                        .child(SharedString::from(error.clone())),
                )
            }
            Some(Ok(report)) => {
                for track in &report.tracks {
                    body = body.child(
                        div()
                            .border_t_1()
                            .border_color(p.border)
                            .pt(px(6.))
                            .text_color(p.accent_bright)
                            .child(SharedString::from(track.title.clone())),
                    );
                    for (label, value) in &track.fields {
                        body = body.child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .w(px(98.))
                                        .flex_none()
                                        .text_color(p.text_muted)
                                        .child(*label),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(SharedString::from(value.clone())),
                                ),
                        );
                    }
                }
                if report.truncated {
                    body = body.child(
                        div()
                            .text_color(p.text_muted)
                            .child("Additional streams omitted."),
                    );
                }
            }
        }
        div()
            .id("media-report")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .p(px(8.))
                    .border_b_1()
                    .border_color(p.border)
                    .child("MediaInfo")
                    .child(controls),
            )
            .child(
                div()
                    .id("media-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&media.scroll)
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blackbird_core::profile::PathMap;

    const TONE: &[u8] = include_bytes!("../../../../web/internal/mediainfo/testdata/tone.wav");

    #[test]
    fn mapped_media_probe_reads_the_selected_file_only() {
        let local = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let filename = local.path().join("tone.wav");
        std::fs::write(&filename, TONE).unwrap();
        let target = outside.path().join("other.wav");
        std::fs::write(&target, TONE).unwrap();
        std::os::unix::fs::symlink(target, local.path().join("link.wav")).unwrap();
        let paths = LocalPaths {
            same_machine: false,
            map: vec![PathMap {
                remote: "/remote/media".into(),
                local: local.path().to_string_lossy().into_owned(),
            }],
        };
        let file = open_media(&paths, "/remote/media", "tone.wav", TONE.len() as u64).unwrap();
        assert!(open_media(&paths, "/remote/media", "../outside.wav", TONE.len() as u64).is_err());
        assert!(
            open_media(&paths, "/remote/media", "link.wav", TONE.len() as u64)
                .unwrap_err()
                .contains("outside")
        );
        assert!(open_media(&paths, "/remote/media", "tone.wav", TONE.len() as u64 + 1).is_err());
        match inspect(&file, TONE.len() as u64, &AtomicBool::new(false)) {
            Err(reason) if reason == TOOL_MISSING => (),
            result => {
                let report = result.unwrap();
                assert_eq!(report.tracks[1].title, "Audio 1");
                assert!(
                    report.tracks[1]
                        .fields
                        .iter()
                        .any(|(label, value)| *label == "Sample rate" && value == "8000 Hz")
                );
            }
        }
    }

    #[test]
    fn builds_video_audio_and_subtitle_fields() {
        let report = parse(br#"{
            "format":{"format_long_name":"Matroska","duration":"2.25"},
            "streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"24000/1001"},
                {"codec_type":"audio","codec_name":"aac","channels":6},
                {"codec_type":"subtitle","codec_name":"subrip","tags":{"language":"eng"},"disposition":{"forced":1}}]
        }"#, 100).unwrap();
        assert_eq!(
            report
                .tracks
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ["General", "Video 1", "Audio 1", "Subtitles 1"]
        );
        assert!(
            report.tracks[1]
                .fields
                .contains(&("Frame rate", "23.976 fps".into()))
        );
        assert!(
            report.tracks[3]
                .fields
                .contains(&("Language", "eng".into()))
        );
        assert!(
            report.tracks[3]
                .fields
                .contains(&("Flags", "Forced".into()))
        );
    }
}
