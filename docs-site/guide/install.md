# Installing

Blackbird runs on Linux (x86_64 and aarch64) and macOS (Apple silicon and Intel).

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
| `bin/blackbird-desktop` | The desktop app |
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
