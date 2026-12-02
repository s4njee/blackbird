//! One instance per user (plan E6.2): a later launch hands its magnet links and `.torrent`
//! paths to the running one over a Unix socket and exits.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::add_dialog::{AddItem, load_files, parse_links};

/// `$BLACKBIRD_SOCKET`, else `$XDG_RUNTIME_DIR/blackbird.sock`, else one in the temp dir.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("BLACKBIRD_SOCKET") {
        return p.into();
    }
    match dirs::runtime_dir() {
        Some(d) => d.join("blackbird.sock"),
        None => std::env::temp_dir().join(format!("blackbird-{}.sock", whoami())),
    }
}

fn whoami() -> String {
    std::env::var("USER").unwrap_or_else(|_| "user".into())
}

/// Normalize command-line arguments: `file://` URIs and relative paths become absolute
/// paths; links pass through. Flags are dropped.
pub fn normalize(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<String> {
    args.into_iter()
        .filter(|a| !a.is_empty() && !a.starts_with('-'))
        .map(|a| {
            if let Some(rest) = a.strip_prefix("file://") {
                blackbird_core::torrent::percent_decode(rest.trim_start_matches("localhost"))
            } else if is_link(&a) || Path::new(&a).is_absolute() {
                a
            } else {
                cwd.join(&a).to_string_lossy().into_owned()
            }
        })
        .collect()
}

fn is_link(a: &str) -> bool {
    a.starts_with("magnet:") || a.starts_with("http://") || a.starts_with("https://")
}

/// Turn normalized arguments into Add dialog items, plus what couldn't be read.
pub fn items(args: &[String]) -> (Vec<AddItem>, Vec<String>) {
    let (links, files): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| is_link(a));
    let text = links
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let (mut items, mut errors) = parse_links(&text);
    let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let (more, errs) = load_files(&paths);
    items.extend(more);
    errors.extend(errs);
    (items, errors)
}

/// Hand `args` to a running instance. `Ok(false)` means none is listening.
pub fn forward(path: &Path, args: &[String]) -> std::io::Result<bool> {
    let mut stream = match UnixStream::connect(path) {
        Ok(s) => s,
        Err(_) => return Ok(false),
    };
    // An empty message still asks the running window to come forward.
    let mut msg = args.join("\n");
    msg.push('\n');
    stream.write_all(msg.as_bytes())?;
    stream.flush()?;
    Ok(true)
}

/// Become the instance: bind the socket (replacing a stale one) and deliver each later
/// launch's arguments to `on_args` from a background thread.
pub fn listen(path: &Path, on_args: impl Fn(Vec<String>) + Send + 'static) -> std::io::Result<()> {
    if path.exists() && UnixStream::connect(path).is_err() {
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    std::thread::Builder::new()
        .name("blackbird-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let args: Vec<String> = BufReader::new(stream)
                    .lines()
                    .map_while(Result::ok)
                    .filter(|l| !l.is_empty())
                    .collect();
                on_args(args);
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_arguments() {
        let cwd = Path::new("/home/u/Downloads");
        let got = normalize(
            [
                "--verbose",
                "a.torrent",
                "/abs/b.torrent",
                "file:///tmp/My%20File.torrent",
                "magnet:?xt=urn:btih:x",
                "",
            ]
            .map(String::from),
            cwd,
        );
        assert_eq!(
            got,
            vec![
                "/home/u/Downloads/a.torrent",
                "/abs/b.torrent",
                "/tmp/My File.torrent",
                "magnet:?xt=urn:btih:x"
            ]
        );
    }

    #[test]
    fn second_launch_forwards_to_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("i.sock");
        assert!(
            !forward(&sock, &["x".into()]).unwrap(),
            "nobody listening yet"
        );
        // A stale socket file is replaced.
        std::fs::write(&sock, b"").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        listen(&sock, move |a| tx.send(a).unwrap()).unwrap();
        assert!(forward(&sock, &["magnet:?a".into(), "/x.torrent".into()]).unwrap());
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(got, vec!["magnet:?a", "/x.torrent"]);
        assert!(forward(&sock, &[]).unwrap());
        assert!(
            rx.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .is_empty()
        );
    }
}
