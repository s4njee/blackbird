# Blackbird backlog: one download, then it just works

The goal: someone who has never heard of rtorrent downloads **one file** from the GitHub release, opens it, and is downloading a torrent a minute later. No terminal, no config file, no second program to install, nothing to forward by hand. Everything Blackbird does today stays available, but behind the first run, not in front of it.

It is a backlog, not a plan: items graduate into `plan.md` as epics when they are picked up, as in [backlog.md](backlog.md#graduating-an-item). Priorities and sizes mean what they do there (**S** a day or two, **M** up to a week, **L** one to three weeks), with one more priority level for this goal:

| Priority | Meaning |
|---|---|
| **P0** | A new user hits it in the first five minutes, and it stops them. |
| **P1** | A new user hits it in the first week, or it makes Blackbird look broken. |
| **P2** | Expected of a polished client; nobody gets stuck without it. |

**Contents**
1. [Where we start from](#where-we-start-from)
2. [Decisions needed first](#decisions-needed-first)
3. [U1 One download](#u1-one-download)
4. [U2 First run without a terminal](#u2-first-run-without-a-terminal)
5. [U3 It finds peers](#u3-it-finds-peers)
6. [U4 It keeps working](#u4-it-keeps-working)
7. [U5 Release and trust](#u5-release-and-trust)
8. [Suggested order](#suggested-order)
9. [How this was checked](#how-this-was-checked)

---

## Where we start from

Release **v0.0.1** (2026-12-15) is the first one: archives for Linux and macOS with rtorrent built in, AppImages, a container image, `SHA256SUMS` and rtorrent's source. The installation work in `plan.md` (M23) made that possible. What a new user actually gets from it, checked by downloading the release and running it in an empty home folder (see [How this was checked](#how-this-was-checked)):

- **The tarball is a folder of four programs**, not one: `bin/blackbird` (the web server, 18 MB), `bin/blackbird-desktop` (250 MB, with debug info), `bin/blackbird-cli` (48 MB) and `libexec/blackbird/rtorrent` (11 MB). Its README asks for the terminal: put `bin/` on `PATH`, run `blackbird init`, then `blackbird serve`.
- **Running `blackbird` on its own** prints the usage and exits with an error. Double-clicking it does nothing useful.
- **The AppImage, the only single-file Linux download, has no rtorrent** (and no server). On first launch it opens "Connect to rtorrent" with a placeholder of `/run/rtorrent/rpc.socket`, four transports to choose from and nothing that works. A user with nothing else installed is stuck.
- **The tarball's desktop app does offer "Start Blackbird's rtorrent"**, in a box inside that same connection sheet, and one click works. After a reboot, though, the saved profile points at a socket nobody starts: the app sits at "offline, Reconnecting… (attempt 5)" until the user finds the sheet again.
- **A magnet link without trackers never starts.** The managed rtorrent's DHT has no bootstrap nodes, so it stays at 0 nodes indefinitely. A Debian netinst magnet sat at "waiting for metadata" for 90 seconds with zero DHT queries sent. Given two bootstrap nodes, DHT found 45 nodes and fetched the metadata in the same time.
- **Ports are fixed.** If 8080 is taken, `blackbird serve` exits ("address already in use"). If 51413 is taken (by another client, often), rtorrent exits at once and the server restarts it every few seconds, for ever, while the console shows it disconnected.
- **The desktop app needs glibc 2.39** (`pidfd_spawnp`), so it won't start on Ubuntu 22.04, Debian 12, Mint 21 or RHEL 9. CI never launches the desktop app or the AppImage; the release smoke test runs the server on Debian trixie, Fedora 42 and Arch only.
- **Settings changed in the desktop app are lost when its rtorrent restarts.** The server saves rtorrent's settings to `settings.rc` (ADR-0014); the desktop app's managed rtorrent imports that file but nothing in the desktop app writes it.
- **macOS:** `Blackbird.app` comes inside a `.tar.gz`, signed ad hoc and not notarized, so the first launch needs "Open" from the context menu or `xattr`.
- **The front page is out of date.** The README still says "built from source for now; release archives come with plan M23". The repository's description is "Experimental self-hosted web console for rTorrent — one docker compose up away". The release notes say to run `bin/blackbird init`.
- **The AUR packages aren't published**, and the PKGBUILDs build from source with rtorrent as an optional dependency.

What already works and should be kept: the release pipeline, its install smoke test (server, on three distributions, downloading through a seeding rtorrent), the bundled static rtorrent, managed-rtorrent supervision in the server (ADR-0014), single-instance hand-off of magnet links, the `.desktop` registration the app writes for itself, and the user guide on GitHub Pages.

---

## Decisions needed first

| Decision | Options | Recommendation |
|---|---|---|
| **What "the app" is** for someone who downloads one file | (a) the desktop app, running its own rtorrent; (b) the web server, opened in a browser; (c) both, equal | **(a)**. A double-clicked file should open a window. The web console stays the product for servers, seedboxes and the container, reachable from the desktop app as an option ([U2.5](#u25-the-web-console-from-the-desktop-app)). The docs, README and release page lead with the desktop app. |
| **What "one binary" means**, given the licence reading in [backlog-docs.md](backlog-docs.md#can-a-blackbird-release-include-rtorrent): rtorrent must stay a separate executable, never inside Blackbird's own binary | A single-file container per platform that holds separate executables; or a self-extracting Blackbird binary carrying rtorrent | **A container format**: the AppImage on Linux and a `.dmg` holding `Blackbird.app` on macOS. Each is one file to download and holds rtorrent as its own executable, as today's `.app` already does. A self-extracting binary needs a lawyer's reading first. |
| **Windows** | Not supported; through WSL; a different engine on Windows | **Not now, and say so on the release page.** rtorrent has no native Windows build, and Blackbird is built around it. Revisit only with a real demand signal. |
| **Notarizing for macOS** | Keep ad-hoc signing; join the Apple Developer Program (US$99 a year) and notarize in CI | **Notarize** if macOS users matter at all. Without it, every first launch shows a malware-style warning. |
| **Who owns the managed rtorrent** when both apps are installed | Today: whichever started it; the desktop app leaves it running after quit | The desktop app starts it at launch and stops it at quit, unless the user asks to keep seeding in the background ([U4.2](#u42-quit-means-quit-or-keep-seeding-on-purpose)) or the server owns it. |

---

## U1 One download

#### U1.1 The AppImage carries rtorrent · P0 · S `[x]`
- **Done (branch `one-download`):** `build.sh` bundles the static rtorrent and the licences, strips debug info and leaves the CLI out: 23 MB. Run from an AppImage, the app runs a copy of rtorrent kept in its state folder, since rtorrent outlives the AppImage's mount.
- `packaging/appimage/build.sh` puts the static rtorrent (the one from `make dist-docker`) into the AppDir at `usr/libexec/blackbird/rtorrent`. `blackbird_core::managed::find_binary` already looks in `../libexec/blackbird/rtorrent` next to `usr/bin/blackbird-desktop`, so the app finds it with no code change.
- Add rtorrent's licence files and the notices to the AppDir, as the tarball has them.
- Done when: the release AppImage, on a machine with no rtorrent, offers to start Blackbird's rtorrent on first launch.

#### U1.2 A macOS disk image · P1 · S `[ ]`
- Ship `Blackbird-<version>.dmg` holding `Blackbird.app` (with its own rtorrent in `Contents/Helpers`, as now) and an Applications link to drag it to. Keep the tarball for people who want the server and CLI.
- Done when: the release has a `.dmg` per architecture, or one universal `.dmg` (`lipo` the desktop binary and rtorrent).

#### U1.3 Desktop binaries that run on older Linux · P0 · M `[~]`
- **Done (branch `one-download`), to verify in a release:** checked by hand: a bookworm build needs glibc 2.35 and starts on Debian 12, where v0.0.1 stops with "GLIBC_2.39 not found". The desktop app and CLI build on Debian bookworm in `docker/build/Dockerfile`, and `scripts/check_glibc.sh 2.36` fails the build above that floor. Bullseye (2.31) was tried and dropped: its packages are gone from Debian's security mirror. Ubuntu 22.04 (2.35) and RHEL 9 (2.34) stay below the floor.
- Build the Linux desktop app against an older glibc: build it in an Ubuntu 22.04 (glibc 2.35) or older image, or use `cargo zigbuild` with an explicit glibc target. Avoid the 2.39 symbols (`pidfd_spawnp` and `pidfd_getpid` come from std's process spawning; an older build target makes std fall back).
- Add a CI check that fails when the desktop binary needs a newer glibc than the chosen floor (`objdump -T … | grep GLIBC_`).
- Done when: the AppImage starts on Ubuntu 22.04 and Debian 12.

#### U1.4 Smaller downloads · P1 · S `[x]`
- **Done (branch `one-download`):** Linux archives and the AppImage are stripped of debug info (84 → 28 MB; 61 → 23 MB), macOS binaries before signing. No separate debug file is published yet.
- The release desktop binary is 250 MB, of which about 210 MB is debug info (`debug = "line-tables-only"`). Strip it in release artifacts (`strip = "debuginfo"`, or `split-debuginfo` and keep the debug file as a separate, optional release asset for crash reports). Stripped, it is 38 MB, and about 12 MB compressed.
- Drop `blackbird-cli` from the desktop-first downloads (AppImage, `.dmg`); it stays in the tarball.
- Done when: the AppImage is under 40 MB.

#### U1.5 A release page that points at the right file · P0 · S `[ ]`
- Release notes written for people, generated from a template: a table of "your system → the file to download" (Linux desktop: the AppImage; macOS: the `.dmg`; a server or NAS: the container or the tarball), then the checksums and rtorrent's source.
- Keep the changelog's "Unreleased" section as the body (docs-site/changelog.md), not GitHub's commit list alone.
- Done when: someone who reads only the release page picks the right file.

---

## U2 First run without a terminal

#### U2.1 The desktop app starts its own rtorrent by itself · P0 · M `[x]`
- **Done (branch `one-download`):** first launch with rtorrent bundled and no other rtorrent found saves a **This computer** profile and connects; **Connect to another rtorrent…** is in the ⋯ menu. The "Found an rtorrent… use it?" line is not done: a found rtorrent still opens the Connect sheet, pre-filled.
- On first launch, with no profile and no rtorrent answering on this machine, the app starts the bundled rtorrent itself and connects to it. No sheet, no click. The table shows an empty state with **Add torrent** and a drop zone.
- If an rtorrent socket *is* found (`detect_sockets`), say so in one line ("Found an rtorrent on this machine: use it?") rather than picking for the user.
- The Connect sheet (SSH, TCP, Unix socket, HTTP) moves to **Connect to another rtorrent…** in the server menu and Preferences. It is for seedbox users, who know what it means.
- Done when: launching the AppImage in an empty home folder shows a connected, empty Blackbird within a few seconds, with no dialog.

#### U2.2 A first-run sheet with two questions · P1 · S `[ ]`
- After U2.1 has it running, a small, skippable sheet: where to save downloads (`~/Downloads`, with a folder picker) and whether to start Blackbird at login (U4.3). Everything else uses defaults.
- Done when: both answers take effect without restarting the app.

#### U2.3 `blackbird` with no arguments does something useful · P1 · S `[ ]`
- `blackbird` alone runs `serve` with defaults: it starts rtorrent and the console and opens the browser at the one-time setup link (`xdg-open` / `open`), instead of printing usage and failing. In a terminal, print the address and setup link in plain text, not as a JSON log line.
- `blackbird init` stays, for scripts and servers.
- Done when: double-clicking `bin/blackbird` in a file manager ends in the browser on the "create your account" page.

#### U2.4 Ports that are free · P0 · S `[x]`
- **Done (branch `one-download`):** desktop and server move rtorrent off a taken 51413 to a free port, keep it in `rtorrent/port` and say which; `serve` tries 8081–8089 when the default 8080 is taken. A port set in `config.toml` is never moved. Still 51413 when free (not a random port).
- **Peer port:** at first run, pick a random free port from a high range and save it, instead of the fixed 51413 that other clients also use. If the saved port is taken at start, say so clearly (desktop: a banner with "Use another port"; server: one log line and the console's status bar). Never crash-loop rtorrent silently.
- **Console port:** if 8080 is taken and `listen` wasn't set explicitly, try the next few ports and print the one chosen.
- Done when: starting Blackbird while another client holds 51413 and something else holds 8080 still gives a working client, with both ports reported.

#### U2.5 The web console from the desktop app · P2 · M `[ ]`
- Preferences › Remote access: "Let me use Blackbird from my phone or another computer" starts the bundled web server against the same rtorrent, creates the first user, and shows the address (and a QR code). The desktop app needs the server binary inside the AppImage or `.app` for this.
- Done when: a desktop-only user can open the console on another device without a terminal.

---

## U3 It finds peers

#### U3.1 DHT bootstraps · P0 · S `[x]`
- **Done (branch `one-download`):** `dht.mode.set = on` and `schedule2` bootstrap lines (a `dht.add_node` in the rc itself is fatal: "DHT not enabled"), hourly. Checked with the real rtorrent: nodes within 15 s. The Why? tab and the nightly magnet smoke test are not done.
- Add bootstrap nodes to the generated `rtorrent.rc` (the server's `web/internal/daemon` and `blackbird-core`'s `managed.rs`, which both test against the golden file `docs/spec/managed-rtorrent.rc`): `dht.add_node` for `router.bittorrent.com:6881`, `dht.transmissionbt.com:6881` and `router.utorrent.com:6881`, run once DHT is up. Consider `dht.mode.set = on` rather than today's `auto`, so a magnet-only first session has DHT from the start.
- Show the DHT node count in the Why? tab's "Waiting for metadata" answer.
- Done when: in a fresh home folder, a trackerless magnet link fetches its metadata within two minutes (an install smoke test step with a public, legal torrent such as a Debian ISO, run nightly rather than on every PR).

#### U3.2 Open the port automatically · P1 · M `[ ]`
- rtorrent has no UPnP or NAT-PMP ([backlog.md](backlog.md#what-rtorrent-cant-do)), but Blackbird can do it for rtorrent: map the peer port (TCP and UDP) with UPnP-IGD or NAT-PMP/PCP from the server and the desktop app while they run, renew the lease, and remove it on quit. On by default for the desktop app, off for the container.
- Feed the result into the existing port status ("open", "probably closed").
- Done when: on a home router with UPnP enabled, the port shows open without the user touching the router.

#### U3.3 Sensible defaults for a first-time user · P2 · S `[ ]`
- Review the generated rc against what qBittorrent and Transmission ship: peers per torrent, global upload slots, encryption allowed or preferred, a seeding ratio default of none, and the global limits.
- Done when: a written comparison is in `docs/spec`, and the rc follows it.

---

## U4 It keeps working

#### U4.1 Reconnect means restart · P0 · S `[x]`
- **Done (branch `one-download`):** at launch and when the connection drops, the desktop app starts Blackbird's rtorrent again if its socket doesn't answer. Checked: after a simulated reboot, and after killing rtorrent mid-run (reconnected in 11 s).
- When the desktop app's profile is Blackbird's own rtorrent (its socket is `managed::socket()`) and nothing answers there, start it again rather than retrying the connection for ever. That covers reboots and crashes.
- Done when: after a reboot, launching the app shows the torrents from before, seeding, with no user action.

#### U4.2 Quit means quit, or keep seeding on purpose · P1 · S `[ ]`
- Today the desktop app's rtorrent keeps running after the app quits, and nothing in the app says so; on desktops without a tray (GNOME), the user can't see it at all.
- Quitting stops it cleanly (SIGTERM, as the server does), unless **Keep seeding in the background** is on (Preferences, and the close prompt). When it is on, the tray shows it; without a tray, offer it only together with start-at-login.
- Done when: quitting leaves no rtorrent behind unless the user chose that, and the choice is visible.

#### U4.3 Start at login from the app · P1 · S `[ ]`
- A Preferences toggle writes an XDG autostart entry (`~/.config/autostart/blackbird.desktop`, pointing at the AppImage path) on Linux and a login item (`SMAppService`) on macOS. `blackbird service install` stays for the server.
- Done when: the toggle survives an AppImage moving (the entry is rewritten at each launch, as `desktop_entry::ensure` does).

#### U4.4 Desktop settings survive a restart · P1 · S `[ ]`
- When the desktop app runs the managed rtorrent, write `settings.rc` the way the server does (every few minutes and on clean quit), so speed limits, the port and the ratio rule survive an rtorrent restart. The desktop app already builds those lines for Settings › Advanced (`settings::rc_snippet`); the server's writer is in `web/internal/daemon`.
- Done when: a limit set in the desktop app is still in force after a reboot.

#### U4.5 Updates · P2 · M `[ ]`
- Check the GitHub releases API at most once a day (off switch in Preferences; nothing is sent but the request) and show "Blackbird X.Y is available" with a link.
- For the AppImage, embed update information (`gh-releases-zsync|s4njee|blackbird|latest|Blackbird-*-x86_64.AppImage.zsync`) and publish the `.zsync` file, so AppImageUpdate and launchers can update it. For macOS, Sparkle-style updating can follow notarization.
- Done when: an older build shows the notice within a day of a release.

#### U4.6 Bundled tools for the extras · P2 · M `[ ]`
- MediaInfo needs `ffprobe`, and extraction needs `bsdtar` and `unrar`, from the host. In the AppImage and `.app`, either bundle static builds (check their licences: FFmpeg's LGPL build is fine as a separate executable; `unrar`'s licence forbids some uses) or hide those features with one line saying what to install.
- Done when: no feature in a fresh install fails with "command not found".

---

## U5 Release and trust

#### U5.1 The front page says how to get it · P0 · S `[~]`
- **README done (branch `one-download`):** icon, badges, a download table and the current state. The repository description and topics still need `gh repo edit`.
- README: a first screen with what Blackbird is, one screenshot, and **Download** linking to the latest release, then the per-system file table from U1.5. Building from source moves below, or to the guide's Developing section.
- The repository's description and topics: "A fast BitTorrent client for Linux and macOS, built on rtorrent", topics `bittorrent`, `torrent-client`, `rtorrent`.
- Done when: neither the README nor the repository page mentions plan milestones or "experimental".

#### U5.2 Smoke-test the desktop downloads · P0 · M `[ ]`
- In the release workflow, launch the AppImage on Ubuntu 22.04, Debian 12 and Fedora in a headless compositor (`weston --backend=headless` or `kwin_wayland --virtual`, as `scripts/desktop_shot.sh` does), with an empty home folder. Check that it starts its rtorrent (U2.1), connects, and adds a torrent handed to it on the command line, which then downloads from the smoke test's seeding rtorrent. Keep the screenshot as an artifact.
- The same on macOS for `Blackbird.app` from the `.dmg`.
- Done when: the release can't publish a desktop download that doesn't start.

#### U5.3 Notarized macOS builds · P1 · M `[ ]`
- After the decision above: sign with a Developer ID, notarize and staple in the macOS job; the secrets live in the repository's environment, not in workflows.
- Done when: a downloaded `.dmg` opens with no Gatekeeper warning.

#### U5.4 Signed checksums · P2 · S `[ ]`
- `SHA256SUMS` exists, and build provenance is attested. Add a signature people can check without GitHub's tooling (minisign or cosign keyless), and document the one command in the guide.

#### U5.5 Published Linux packages · P2 · M `[ ]`
- Publish the AUR packages, with a `-bin` package built from the release AppImage or tarball, so Arch users don't compile GPUI. Consider a Flatpak on Flathub later: it is where many desktop Linux users look first, but its sandbox needs a filesystem permission for the downloads folder and its own rtorrent build.

#### U5.6 A support path · P2 · S `[ ]`
- The desktop app's Diagnostics already builds redacted reports. Add "Report a problem" that opens a pre-filled GitHub issue (version, system, the report attached by the user), and issue templates for bugs and "it doesn't start".

---

## Suggested order

1. **Decisions:** the desktop app is the product; container formats are the "one file"; no Windows; notarize or not.
2. **Make the downloads work (P0):** U1.1 rtorrent in the AppImage, U1.3 older glibc, U3.1 DHT bootstrap, U2.4 free ports. Each is small and each alone can make Blackbird look broken.
3. **No terminal, no dialog (P0):** U2.1 start its own rtorrent, U4.1 restart it after a reboot, U5.2 smoke-test the desktop downloads, so the first two stay fixed.
4. **The front door (P0):** U5.1 README and repository page, U1.5 release page. Release 0.1.0 can ship here.
5. **The first week (P1):** U4.2 quit, U4.3 start at login, U4.4 desktop settings survive, U3.2 port mapping, U1.2 `.dmg`, U1.4 smaller downloads, U2.2 the first-run sheet, U2.3 `blackbird` with no arguments, U5.3 notarization.
6. **Polish (P2):** U4.5 updates, U2.5 the web console from the desktop app, U4.6 bundled tools, U3.3 defaults, U5.4–U5.6.

---

## How this was checked

On 2026-12-16, against release v0.0.1 (commit `6a99063`, `main` on GitHub). The local checkout's `main` is 11 commits behind GitHub, with uncommitted work; the code findings were checked against GitHub's `main`.

- Downloaded `blackbird-0.0.1-linux-x86_64.tar.gz`, `Blackbird-0.0.1-x86_64.AppImage` and `blackbird-0.0.1-macos-arm64.tar.gz`; all matched `SHA256SUMS`. Listed their contents.
- Ran the AppImage's and the tarball's desktop app in a headless KWin with an empty home folder and screenshotted the first run, then again with a saved profile for Blackbird's own rtorrent and no rtorrent running (the state after a reboot).
- Ran the tarball's `blackbird` with no arguments, and `blackbird serve` in an empty home folder: with ports 8080 and 51413 in use, with only 51413 in use, and with free ports.
- Added a trackerless magnet (Debian 13.8 netinst) to a fresh managed rtorrent, without and with `dht.add_node` bootstrap nodes, and watched DHT and the torrent's name for 90 seconds each.
- `objdump -T` for the desktop binary's newest glibc symbol; `strip` and `zstd -19` for its size.
- Searched GitHub `main` for UPnP or NAT-PMP, update checks, autostart, `settings.rc` writers and DHT bootstrap nodes; queried the AUR, ghcr.io, the docs site and the repository's metadata.

Not checked: the macOS app on a Mac (only the archive's contents), the aarch64 downloads, and whether the AppImage runtime needs FUSE on hosts without it.
