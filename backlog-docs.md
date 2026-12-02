# Blackbird backlog: installation and documentation

Blackbird has grown a desktop app, a web console, automation and integrations, but installing it still takes five toolchains and a separately built rtorrent, and its documentation is a README per component plus developer specs. This backlog covers making it easy to get running and then documenting it in a VitePress wiki.

Installation comes first on purpose: documentation written for today's install steps would be rewritten as soon as they get simpler. Phase 1 makes `git clone` and one build command produce everything, rtorrent included, and makes a release binary that bundles rtorrent possible. Phase 2 builds the wiki on top.

It is a backlog, not a plan: items graduate into `plan.md` as epics when they are picked up, as in [backlog.md](backlog.md#graduating-an-item).

**Status (2026-12-02):** both phases are done, as plan.md's M23 (installation: E33–E36 and E27.1) and M24 (the wiki: E37–E39). What's left needs the repository on GitHub: the first runs of the release, build and docs workflows (including the macOS builds and the GitHub Pages deployment).

**Contents**
1. [Can a Blackbird release include rtorrent?](#can-a-blackbird-release-include-rtorrent)
2. [Where we start from](#where-we-start-from)
3. [Decisions needed first](#decisions-needed-first)
4. [I1 Simple installation](#i1-simple-installation)
5. [D1 The VitePress wiki](#d1-the-vitepress-wiki)
6. [Suggested order](#suggested-order)

Priorities and sizes mean what they do in [backlog.md](backlog.md#how-to-read-this): **P1** needed before the docs can be written or the first release ships, **P2** expected, **P3** later; sizes **S** (a day or two) to **XL**.

---

## Can a Blackbird release include rtorrent?

**Yes, with conditions.** This is a reading of the licences, not legal advice; if Blackbird is ever sold or shipped by a company, have a lawyer confirm it.

What the licences say, checked in rtorrent 0.15.7's source:

- **rtorrent and libtorrent (rakshasa) are GPL-2.0-or-later**, and both carry an explicit exception allowing them to be linked with OpenSSL and distributed together. Anyone may distribute rtorrent binaries, modified or not, under the GPL.
- **Blackbird can keep its own licence.** Blackbird talks to rtorrent over RPC as a separate process; it never links rtorrent's code. Two separate programs shipped together, communicating through sockets, are an *aggregate* under the GPL (the GPL FAQ's "mere aggregation"), so the GPL covers the rtorrent binary only, not Blackbird. This holds as long as rtorrent stays its own executable. Don't link it into Blackbird or embed it in Blackbird's binary.
- **rtorrent's dependencies** each need their notice: libcurl (curl licence), OpenSSL 3 (Apache-2.0, fine thanks to the exception and "or later"), zlib, ncurses (MIT-style) and tinyxml2 (zlib). A fully static build should use musl (MIT) rather than glibc, whose LGPL makes static linking awkward.

What a release that bundles rtorrent must do (item [I1.9](#i19-licence-compliance)):

1. Ship rtorrent as a separate executable, for example `libexec/blackbird/rtorrent`, never inside Blackbird's binary.
2. Include the GPL text, rtorrent's and libtorrent's copyright notices, and every dependency's licence in the archive.
3. Provide the **complete corresponding source** for the exact rtorrent and libtorrent build: the source tarballs, plus Blackbird's build script and any patches. Attaching them to the same GitHub release satisfies this simply, rather than a written offer.
4. Say clearly that rtorrent is rakshasa's project, unmodified (or how it was changed), and where its upstream lives.

GitHub itself has no rule against it; many projects ship GPL binaries in releases. Blackbird still has no licence of its own (plan E27.1), and choosing one comes first: the release needs it, and a GPL-compatible choice makes the whole archive simpler to explain.

---

## Where we start from

- **Five toolchains to build from source:** Rust 1.98 (desktop app, CLI), Go 1.27 (web server), Node 22.13+ with pnpm 12 (web UI), and a C++ toolchain with autotools, libcurl, OpenSSL, zlib and ncurses for rtorrent, which today only the Docker files build.
- **Separate build commands:** `cargo build` at the top, `make build` in `web/`, `docker compose` for rtorrent.
- **Two names:** the repository and interface say **Blackbird**; the binaries, config folders and packages say **rstorrent** (`rstorrent`, `rstorrent-cli`, `rstorrent-web`, `~/.config/rstorrent-web`).
- **rtorrent is the user's problem:** they install and configure 0.15.x themselves, open an RPC socket with the right permissions, and point Blackbird at it. `docker/rtorrent-daemon` helps, but needs Docker.
- **Packaging:** AUR PKGBUILDs and an AppImage script for the desktop app. There are no release builds, no web server packages, and no Docker image of the web server.
- **Docs:** README.md (desktop), web/README.md (server), docs/ (ADRs, specs, spikes): written for developers, not users.

---

## Decisions needed first

**Decided on 2026-12-02:** MIT for Blackbird; everything renamed to Blackbird; Blackbird starts its bundled rtorrent; Linux and macOS first; the wiki is published on GitHub Pages. Phase 1 is now plan.md's **M23** (E33–E36, with E27.1) and phase 2 its **M24** (E37–E39).

| Decision | Options | Recommendation |
|---|---|---|
| **Blackbird's licence** (E27.1) | GPL-3.0, AGPL-3.0, MIT/Apache-2.0, … | Pick before the first release; anything works with bundled rtorrent as an aggregate. |
| **One name** | Keep `rstorrent` binaries, or rename everything to `blackbird` | Rename to `blackbird` (`blackbird` server, `blackbird-desktop`, `blackbird-cli`) with old names kept as aliases for a release, before the docs freeze the old ones. |
| **Who runs rtorrent** | The user (today), or Blackbird starts a bundled rtorrent | Blackbird manages a bundled rtorrent by default; an existing rtorrent stays supported. |
| **Platforms** | Linux x86_64 and aarch64; macOS later | Linux first; rtorrent builds on macOS, so it can follow. |

---

## I1 Simple installation

#### I1.1 One name everywhere · P1 · M
- Binaries, config and state folders, environment variables (`RSTORRENT_WEB_*` → `BLACKBIRD_*`), systemd units, packages and the desktop app's identifiers use **Blackbird**.
- The old names keep working for one release: binaries as symlinks, environment variables read as fallbacks, and config folders moved on first start, with a log line.
- Done when: a fresh install mentions no `rstorrent`, and an existing install upgrades without losing its config or sessions.

#### I1.2 rtorrent built from a pinned source · P1 · M
- `third_party/rtorrent/build.sh` fetches the tagged libtorrent and rtorrent releases (0.15.7 today), checks SHA-256 sums recorded in the repo, and builds them with the same options as the Docker harness, including the tinyxml2 XML-RPC backend.
- The output goes to `dist/libexec/blackbird/rtorrent`. A static build (musl, in a container) needs no system libraries at run time.
- The same script feeds the Docker harness, so tests and releases run the same rtorrent.
- Done when: `third_party/rtorrent/build.sh` works on a fresh Debian, Fedora and Arch with the listed packages, and in the builder container.

#### I1.3 One build command · P1 · M
- A top-level `Makefile` (`make` or `make all`) builds rtorrent (I1.2), the web UI, the web server with the UI embedded, the desktop app and the CLI into `dist/`. `make install PREFIX=~/.local` installs them.
- `make check` lists missing toolchains and libraries, with each distribution's install command, before anything runs. Parts can be built alone: `make server`, `make desktop`, `make rtorrent`.
- Done when: `git clone … && cd blackbird && make` on a supported distribution with the documented packages produces a working `dist/`, checked in CI on a clean image.

#### I1.4 Build in a container · P1 · S
- `make dist-docker` builds everything inside a pinned builder image, so only Docker is needed. The same image builds releases in CI, so release builds are reproducible.

#### I1.5 Blackbird runs rtorrent for you · P1 · L
- With no `[daemon] url` in its config, `blackbird serve` starts the bundled rtorrent itself.
  - It generates rtorrent's config: an RPC socket in Blackbird's state folder, readable only by the user; session and download folders; the listening port; DHT and PeX.
  - It restarts rtorrent with backoff if it exits, and stops it cleanly (saving the session) on shutdown.
- `[daemon] url` keeps working for an existing rtorrent. The managed rtorrent's settings are still edited in Settings, as now.
- The desktop app can use the same managed rtorrent, or start one itself when the server isn't installed.
- Done when: a user with only the release archive gets a working client with `blackbird serve`, and the generated rtorrent config matches what docs/spec/automation.md and the rc snippet expect.

#### I1.6 First run · P1 · S
- `blackbird init` asks for (or takes flags for) the downloads folder, the listening port and the first user, then writes `config.toml` and prints the console's address. Today's one-time setup link stays for unattended installs.
- Done when: install to first torrent is three commands: download, `blackbird init`, `blackbird serve`.

#### I1.7 Running as a service · P2 · S
- `blackbird service install` writes a systemd user unit (or a system unit with `--system`), enables it and explains `loginctl enable-linger` for headless machines.

#### I1.8 Release builds · P1 · M
- On a version tag, GitHub Actions builds:
  - tarballs for Linux x86_64 and aarch64 with `bin/blackbird`, `bin/blackbird-cli`, `libexec/blackbird/rtorrent`, `share/` (desktop entry, icons) and `licenses/`;
  - the desktop app as an AppImage;
  - a container image (`ghcr.io/…/blackbird`) with the server and rtorrent;
  - `SHA256SUMS` and signatures.
- The rtorrent and libtorrent source tarballs and the build script are attached to the same release (I1.9).
- The AUR packages follow the release.
- Done when: a tag produces a release whose tarball works on a clean machine (I1.11).

#### I1.9 Licence compliance · P1 · S
- Blackbird's licence chosen and added (E27.1).
- `THIRD_PARTY_NOTICES` generated from `cargo about` (or `cargo deny`), `go-licenses` and `pnpm licenses`, plus the rtorrent stack. Release archives carry it with the full licence texts.
- Every release attaches the corresponding source for the bundled rtorrent build, and `blackbird --version` names the rtorrent version and where its source is.
- Done when: a check in CI fails if a dependency's licence isn't in the notices.

#### I1.10 Upgrades and uninstalling · P2 · S
- Where config, state, sessions and the managed rtorrent's session live, what an upgrade changes, and `make uninstall` / package removal that leaves downloads alone.
- A newer bundled rtorrent keeps the existing session.

#### I1.11 Install smoke test · P1 · S
- In CI, on clean Debian, Fedora and Arch containers:
  - from source: clone, `make`, run;
  - from a release: download the tarball, `blackbird init`, `blackbird serve`.
- Each then signs in, adds a .torrent with a local tracker, and sees it download from a seeding rtorrent.

---

## D1 The VitePress wiki

#### D1.1 Site skeleton · P1 · S
- VitePress (version pinned), built with pnpm, in `docs-site/`, separate from `docs/`, which stays the developer specs and ADRs.
- Local search, Blackbird's logo and colours (light and dark, from `design/tokens.json`), and "edit this page" links.
- Built and link-checked in CI.
- **Published to GitHub Pages (required).** A workflow (`.github/workflows/docs.yml`) builds the site on every push to `main` that touches it, and deploys it with GitHub's Pages actions (`actions/upload-pages-artifact`, `actions/deploy-pages`); the repository's Pages source is "GitHub Actions". The site works under the project path (`https://<owner>.github.io/<repo>/`, VitePress `base` set from the repository name), and the README links to it. Pull requests build the site but don't deploy.

#### D1.2 Structure · P1 · S

| Section | Pages |
|---|---|
| **Getting started** | What Blackbird is; installing (release archive, container, AUR, from source); first run; using an rtorrent you already have; upgrading |
| **Web console** | The torrent list (columns, sorting, selection); filters, labels and tags; adding torrents; the detail panel (General, Files, Peers, Trackers, Transfer, Pieces, Why?); moving and downloading data; statistics; keyboard shortcuts; settings, section by section |
| **Desktop app** | Connecting; the main window; settings; notifications and the tray |
| **Automation** | Share limits; seeding ratio (rtorrent's group); move on complete; the incomplete folder; watched folders; the download queue |
| **Integrations** | Sonarr, Radarr and other qBittorrent clients; reverse proxies and base paths; TLS; signing in through a proxy |
| **Running it** | Users and sessions; port forwarding (from docs/port-forwarding.md); security model; backups; logs and troubleshooting |
| **Reference** | `config.toml`; settings; the CLI; the HTTP and live API; the qBittorrent API; the rtorrent config snippet; glossary |
| **Developing** | Building, testing, the Docker harness, the mock daemon, and where the specs and ADRs are |

#### D1.3 Getting started pages · P1 · M
- Written against the simplified install (I1), for each install path, and tested by following them on a clean machine (I1.11's steps, as prose).

#### D1.4 Feature guides · P1 · L
- One page per area of the web console and the desktop app. Each covers what it is for, how to use it, what rtorrent does underneath when it matters (for example, share limits being enforced by rtorrent or the server), and its limits.
- Sources: the stories' italic notes in plan.md and the specs, rewritten for users.
- Illustrated with D1.6's live screenshots, not drawings.

#### D1.5 Generated reference · P1 · M
- These pages are generated, so they can't drift: a test fails when they're out of date.
  - `config.toml`: from the Go config structs and their comments.
  - Settings: from the settings catalogue (`settings.Describe`).
  - CLI: from each command's `--help`.
  - HTTP and live API: from `protocol/schema.json` and `protocol/protocol.md`.

#### D1.6 Live screenshots · P1 · M
- Every picture of Blackbird in the site is a live screenshot: taken by a script from the current build, running, never a design mock-up or a hand-made image. Where a live capture isn't possible, the page says so and the image carries the version it shows.
- Web console: the script starts the mock daemon with a realistic, fixed set of torrents (names, labels, tags, a few errors and stalls) and the server, drives the console with Playwright (as the e2e specs do) into each state a page describes (a filter applied, a dialog open, the Why? tab explaining a stalled torrent), and writes captures at a fixed size and clock, so reruns differ only where the interface changed. (The console has one, dark, theme; done in plan E38.1.)
- Desktop app: the same scenes through its screenshot harness (`BLACKBIRD_DEMO_COMMAND`), on Linux and macOS.
- Integrations: Sonarr and Radarr's download-client pages captured from the containers used to verify E32.2.
- Pages name captures by scene (`<!-- shot: share-limits-dialog -->`), so a missing or stale one fails the site build. CI regenerates them on `main` before publishing; a pull request that changes the interface shows the changed captures as a diff.

#### D1.7 Troubleshooting and FAQ · P2 · M
- From the README's troubleshooting list, the Why? tab's answers, the port check, and common rtorrent problems (socket permissions, magnets with DHT off, full disks), each with what to check.

#### D1.8 Keeping the docs current · P2 · S
- plan.md's Definition of Done gains "user docs updated" for stories that change behaviour, and docs-site has a changelog page per release.
- Versioned docs (one set per release) wait until there are releases worth keeping docs for.

---

## Suggested order

1. **Decisions:** licence, name, managed rtorrent by default, platforms.
2. **I1.1, I1.2, I1.3, I1.4:** one name, one build, rtorrent included.
3. **I1.5, I1.6:** Blackbird runs rtorrent; three-command first run.
4. **I1.9, I1.8, I1.11:** compliance, release builds, smoke test. The first release can ship here.
5. **D1.1, D1.2, D1.5:** site skeleton and generated reference, since they don't depend on prose.
6. **D1.6, D1.3, D1.4:** the live screenshot script first, then getting started and the feature guides that use it.
7. **I1.7, I1.10, D1.7, D1.8:** services, upgrades, troubleshooting, upkeep.
