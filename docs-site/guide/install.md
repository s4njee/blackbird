# Installing

Blackbird runs on Linux (x86_64 and aarch64) and macOS (Apple silicon and Intel). Pick one way to install it:

| Way | Best for |
|---|---|
| [A release archive](#from-a-release) | Most people: download, unpack, run |
| [The container image](#in-a-container) | Servers that run everything in containers |
| [Arch Linux](#arch-linux) | The desktop app from the AUR |
| [From source](#from-source) | Building it yourself |

## From a release

Each [release](https://github.com/s4njee/blackbird/releases) has an archive per system: `blackbird-<version>-linux-x86_64.tar.gz`, `-linux-aarch64`, `-macos-arm64` and `-macos-x86_64`. Each holds everything, rtorrent included, and runs from wherever you unpack it:

```bash
tar -xzf blackbird-*-linux-x86_64.tar.gz
mkdir -p ~/.local/opt && mv blackbird-*/ ~/.local/opt/blackbird
export PATH="$HOME/.local/opt/blackbird/bin:$PATH"   # add this to your shell's profile
```

Check the download against `SHA256SUMS` from the same release (`sha256sum -c SHA256SUMS --ignore-missing`). Then go on to the [first run](./first-run).

On macOS the desktop app is `Blackbird.app` in the archive: drag it to Applications. It carries its own rtorrent, opens `magnet:` links and `.torrent` files, and isn't notarized, so the first time, open it with **Open** from the Finder's context menu (or run `xattr -dr com.apple.quarantine Blackbird.app`).

The Linux rtorrent is built fully static, so it runs on any distribution. The desktop app also comes as an AppImage (`Blackbird-<version>-x86_64.AppImage`), the one file a desktop needs: it carries rtorrent too, and starts it on first launch ([Blackbird's own rtorrent](../desktop/#blackbird-s-own-rtorrent)). Make it executable (`chmod +x`) and open it. It needs glibc 2.36 or newer (Debian 12, Ubuntu 23.04, Fedora 37 and later), and Vulkan, Wayland or X11 and fontconfig from your system. When no package has installed Blackbird's menu entry, the desktop app adds one for itself on first start (`~/.local/share/applications/blackbird.desktop`, with its icons), so the window and taskbar show the Blackbird icon on Wayland. It leaves an entry from a package or `make install` alone.

## In a container

The image `ghcr.io/s4njee/blackbird` runs the web console and its rtorrent:

```bash
docker run -d --name blackbird --restart unless-stopped \
  -p 8080:8080 -p 51413:51413 -p 51413:51413/udp \
  -v blackbird:/data -v ~/Downloads:/downloads \
  ghcr.io/s4njee/blackbird:latest
```

`/data` keeps the settings, users and rtorrent's session; `/downloads` receives the downloads. Create the first user with `docker exec -it blackbird blackbird user add NAME`, or open the setup link in `docker logs blackbird`. The console listens on port 8080 inside the container; put TLS in front before exposing it beyond your network ([TLS](../integrations/tls)).

## From source

You need Git and a few toolchains. `make check` tells you what's missing and the command that installs it on your system.

```bash
git clone https://github.com/s4njee/blackbird
cd blackbird
make check
```

Then build and install everything, including rtorrent, into `~/.local` (or any prefix):

```bash
make
make install PREFIX=~/.local
```

This builds:

| Program | What it is |
|---|---|
| `bin/blackbird` | The web console's server, with the console built in |
| `bin/blackbird-desktop` | The desktop app (Linux) |
| `Blackbird.app` | The desktop app (macOS), which `make install` puts in `/Applications` (`APPDIR=~/Applications` for your own) |
| `bin/blackbird-cli` | The command-line client |
| `libexec/blackbird/rtorrent` | rtorrent 0.15.7, built from its official release |

`make server`, `make desktop` and `make rtorrent` build one part. If only Docker is available, `make dist-docker` builds the Linux programs inside a container into `dist-docker/`.

Make sure `~/.local/bin` is on your `PATH`, then go on to the [first run](./first-run).

## Arch Linux

The desktop app has AUR packages: `blackbird` (releases) and `blackbird-git` (the latest code). Until they're published, build one from a checkout:

```bash
cd packaging/aur/blackbird-git && makepkg -si
```

## Removing it

```bash
make uninstall PREFIX=~/.local
```

This removes the programs only. Your settings, users, rtorrent's session and your downloads stay where they are; see [Upgrading](./upgrading) for where they live.
