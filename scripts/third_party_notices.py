#!/usr/bin/env python3
"""Generate THIRD_PARTY_NOTICES.md (plan E27.1, E36.1).

Lists every third-party component built into Blackbird's binaries and
reproduces its licence text:

- Rust crates linked into the desktop app and the CLI, for the release
  targets (Linux and macOS, x86_64 and aarch64), from `cargo metadata` and
  `cargo tree`;
- Go modules linked into the web server, from `go list -deps`, plus the Go
  standard library;
- JavaScript packages bundled into the web console, from `pnpm licenses`;
- the fonts and icons embedded in the desktop app;
- the rtorrent Blackbird bundles, a separate GPL program: rtorrent and libtorrent, and in
  release builds the libraries linked into it statically (third_party/rtorrent), with texts
  read from the pinned source tarballs.

Every licence must be allowed: deny.toml's list, plus OFL-1.1 for fonts.
A package without a licence file of its own gets the standard text of its
licence from scripts/licenses/.

    python3 scripts/third_party_notices.py          # write the file
    python3 scripts/third_party_notices.py --check  # fail if it's out of date

Needs cargo, go and pnpm (with web/ui's node_modules installed).
"""

from __future__ import annotations

import argparse
import difflib
import errno
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "THIRD_PARTY_NOTICES.md"
STANDARD = ROOT / "scripts" / "licenses"

# The shipped Rust binaries and the targets releases are built for (E36.2).
RUST_PACKAGES = ["blackbird-app", "blackbird-cli"]
RUST_TARGETS = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
]
GO_MAIN = "./cmd/blackbird"
GO_PLATFORMS = [("linux", "amd64"), ("linux", "arm64"), ("darwin", "amd64"), ("darwin", "arm64")]

# Fonts may use the SIL Open Font License; nothing else needs more than deny.toml allows.
EXTRA_ALLOWED = {"OFL-1.1"}

# Assets embedded in the desktop app: (name, licence, licence file).
ASSETS = [
    ("Inter font (Blackbird Sans)", "OFL-1.1", "crates/blackbird-app/assets/fonts/Inter-LICENSE.txt"),
    ("OpenMono font (Blackbird Mono)", "OFL-1.1", "crates/blackbird-app/assets/fonts/OpenMono-LICENSE.txt"),
    ("Lucide icons", "ISC", "crates/blackbird-app/assets/icons/LICENSE.txt"),
]

LICENCE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|COPYRIGHT|UNLICENSE|NOTICE)", re.IGNORECASE)

USED_IN = {
    "rust": "desktop app, CLI",
    "go": "web server",
    "js": "web console",
    "asset": "desktop app",
    "toolchain": "",
    "rtorrent": "bundled rtorrent",
}
ORDER = {"rust": 0, "go": 1, "js": 2, "asset": 3, "toolchain": 4, "rtorrent": 5}

# The bundled rtorrent is a separate program, so its licences are checked against their own
# list: rtorrent and libtorrent are GPL-2.0-or-later (with an OpenSSL linking exception), and
# what a static build links in must be GPL-compatible.
RTORRENT_DIR = ROOT / "third_party" / "rtorrent"
RTORRENT_ALLOWED = {"GPL-2.0-or-later", "Zlib", "Apache-2.0", "curl", "X11-distribute-modifications-variant", "MIT"}
# name in versions.env, display name, licence, release builds only
RTORRENT_STACK = [
    ("rtorrent", "rtorrent", "GPL-2.0-or-later", False),
    ("libtorrent", "libtorrent", "GPL-2.0-or-later", False),
    ("zlib", "zlib", "Zlib", True),
    ("openssl", "OpenSSL", "Apache-2.0", True),
    ("curl", "curl (libcurl)", "curl", True),
    ("ncurses", "ncurses", "X11-distribute-modifications-variant", True),
]


@dataclass
class Component:
    kind: str
    name: str
    version: str
    licence: str
    texts: list[str] = field(default_factory=list)
    # Set when the texts are standard ones: who holds the copyright.
    holders: str = ""
    used_in: str = ""


class Failure(Exception):
    pass


def run(args: list[str], cwd: Path = ROOT, env: dict[str, str] | None = None) -> str:
    try:
        try:
            result = subprocess.run(args, cwd=cwd, env=env, check=True, capture_output=True, text=True)
        except OSError as err:
            # A launcher script without a shebang (some pnpm installs): run it as the shell would.
            if err.errno != errno.ENOEXEC:
                raise
            program = shutil.which(args[0]) or args[0]
            result = subprocess.run(["sh", program, *args[1:]], cwd=cwd, env=env, check=True,
                                    capture_output=True, text=True)
        return result.stdout
    except FileNotFoundError:
        raise Failure(f"{args[0]} is not installed")
    except subprocess.CalledProcessError as err:
        raise Failure(f"{' '.join(args)} failed:\n{err.stderr.strip()}")


def read_text(path: Path) -> str:
    text = path.read_bytes().decode("utf-8", errors="replace")
    text = text.replace("\r\n", "\n").replace("\r", "\n").lstrip("﻿")
    return "\n".join(line.rstrip() for line in text.split("\n")).strip("\n")


def licence_files(directory: Path) -> list[str]:
    names = sorted(
        (p for p in directory.iterdir() if p.is_file() and LICENCE_FILE.match(p.name)),
        key=lambda p: p.name.lower(),
    )
    return [read_text(p) for p in names]


# ---- SPDX expressions -------------------------------------------------------


def parse_spdx(expression: str):
    """Parses an SPDX expression (and Cargo's old "A/B") into a tree:
    ("or", [...]), ("and", [...]) or ("id", "Apache-2.0 WITH LLVM-exception")."""
    tokens = re.findall(r"\(|\)|[^\s()]+", expression.replace("/", " OR "))
    position = 0

    def peek():
        return tokens[position] if position < len(tokens) else None

    def take():
        nonlocal position
        if position >= len(tokens):
            raise Failure(f"incomplete licence expression {expression!r}")
        position += 1
        return tokens[position - 1]

    def either():
        parts = [both()]
        while peek() == "OR":
            take()
            parts.append(both())
        return parts[0] if len(parts) == 1 else ("or", parts)

    def both():
        parts = [atom()]
        while peek() == "AND":
            take()
            parts.append(atom())
        return parts[0] if len(parts) == 1 else ("and", parts)

    def atom():
        token = take()
        if token == "(":
            inner = either()
            if take() != ")":
                raise Failure(f"unbalanced licence expression {expression!r}")
            return inner
        if token in (")", "AND", "OR", "WITH"):
            raise Failure(f"bad licence expression {expression!r}")
        if peek() == "WITH":
            take()
            token = f"{token} WITH {take()}"
        return ("id", token)

    tree = either()
    if peek() is not None:
        raise Failure(f"bad licence expression {expression!r}")
    return tree


def satisfied(tree, allowed: set[str]) -> bool:
    kind, value = tree
    if kind == "or":
        return any(satisfied(t, allowed) for t in value)
    if kind == "and":
        return all(satisfied(t, allowed) for t in value)
    return value in allowed


def standard_choice(tree, allowed: set[str], standard: dict[str, str]) -> list[str] | None:
    """The allowed licences, with standard texts, that satisfy the expression."""
    kind, value = tree
    if kind == "or":
        for t in value:
            choice = standard_choice(t, allowed, standard)
            if choice is not None:
                return choice
        return None
    if kind == "and":
        out: list[str] = []
        for t in value:
            choice = standard_choice(t, allowed, standard)
            if choice is None:
                return None
            out += choice
        return out
    return [value] if value in allowed and value in standard else None


def classify(text: str) -> str | None:
    """Names the licence of a licence file, for sources without metadata."""
    flat = " ".join(text.split())
    if "SIL OPEN FONT LICENSE VERSION 1.1" in flat.upper():
        return "OFL-1.1"
    if "Apache License" in flat and "Version 2.0" in flat:
        return "Apache-2.0"
    if "Mozilla Public License Version 2.0" in flat:
        return "MPL-2.0"
    if re.search(r"Permission to use, copy, modify, (and/or|and) distribute this software", flat):
        return "ISC"
    if "Permission is hereby granted, free of charge" in flat:
        return "MIT"
    if "Redistribution and use in source and binary forms" in flat:
        return "BSD-3-Clause" if "Neither the name" in flat else "BSD-2-Clause"
    return None


# ---- Sources -----------------------------------------------------------------


def rust_components(standard: dict[str, str], allowed: set[str]) -> list[Component]:
    metadata = json.loads(run(["cargo", "metadata", "--format-version", "1", "--locked"]))
    workspace = set(metadata["workspace_members"])
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    args = ["cargo", "tree", "--locked", "-e", "normal", "--prefix", "none", "--format", "{p}"]
    for package in RUST_PACKAGES:
        args += ["-p", package]
    for target in RUST_TARGETS:
        args += ["--target", target]
    shipped = set()
    for line in run(args).splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[1].startswith("v"):
            shipped.add((parts[0], parts[1][1:]))

    out = []
    for key in sorted(shipped):
        package = packages.get(key)
        if package is None:
            raise Failure(f"cargo tree lists {key[0]} {key[1]}, cargo metadata doesn't")
        if package["id"] in workspace:
            continue
        directory = Path(package["manifest_path"]).parent
        texts = licence_files(directory)
        expression = package.get("license")
        if package.get("license_file"):
            path = directory / package["license_file"]
            text = read_text(path)
            if text not in texts:
                texts.append(text)
            expression = expression or classify(text)
        if not expression:
            raise Failure(f"crate {key[0]} {key[1]} has no licence")
        component = Component("rust", key[0], key[1], expression, texts)
        if not texts:
            fill_standard(component, ", ".join(package.get("authors") or []), standard, allowed)
        out.append(component)
    return out


def go_components() -> list[Component]:
    web = ROOT / "web"
    modules: dict[tuple[str, str], Path] = {}
    template = "{{with .Module}}{{if not .Main}}{{.Path}}\t{{.Version}}\t{{.Dir}}{{end}}{{end}}"
    for goos, goarch in GO_PLATFORMS:
        env = dict(os.environ, GOOS=goos, GOARCH=goarch, CGO_ENABLED="0")
        listing = run(["go", "list", "-deps", "-f", template, GO_MAIN], cwd=web, env=env)
        for line in listing.splitlines():
            if line.strip():
                path, version, directory = line.split("\t")
                modules[(path, version.lstrip("v"))] = Path(directory)

    out = []
    for (path, version), directory in sorted(modules.items()):
        texts = licence_files(directory)
        if not texts:
            raise Failure(f"Go module {path} {version} has no licence file")
        licence = classify(texts[0])
        if licence is None:
            raise Failure(f"can't tell the licence of Go module {path} {version}")
        out.append(Component("go", path, version, licence, texts))

    goroot = Path(run(["go", "env", "GOROOT"], cwd=web).strip())
    text = read_text(goroot / "LICENSE")
    out.append(
        Component("toolchain", "Go standard library and runtime", "", classify(text) or "", [text],
                  used_in="web server")
    )
    return out


def js_components(standard: dict[str, str], allowed: set[str]) -> list[Component]:
    ui = ROOT / "web" / "ui"
    if not (ui / "node_modules").is_dir():
        raise Failure("web/ui/node_modules is missing: run pnpm -C web/ui install")
    listing = json.loads(run(["pnpm", "licenses", "list", "--prod", "--json"], cwd=ui))
    out = []
    for licence, packages in listing.items():
        for package in packages:
            for version, path in zip(package["versions"], package["paths"]):
                component = Component("js", package["name"], version, licence,
                                      licence_files(Path(path)))
                if not component.texts:
                    fill_standard(component, npm_author(Path(path)), standard, allowed)
                out.append(component)
    return out


def npm_author(directory: Path) -> str:
    author = json.loads((directory / "package.json").read_text()).get("author") or ""
    if isinstance(author, dict):
        author = author.get("name", "")
    return re.sub(r"\s*[<(].*?[>)]", "", author).strip()


def asset_components() -> list[Component]:
    out = []
    for name, licence, path in ASSETS:
        text = read_text(ROOT / path)
        if classify(text) != licence:
            raise Failure(f"{path} doesn't read as {licence}")
        out.append(Component("asset", name, "", licence, [text]))
    return out


def rtorrent_components() -> list[Component]:
    """rtorrent's stack, from the pinned tarballs (fetched and checked by build.sh --fetch)."""
    import tarfile
    run([str(RTORRENT_DIR / "build.sh"), "--fetch", "--static"])
    pins = dict(
        line.split("=", 1)
        for line in (RTORRENT_DIR / "versions.env").read_text().splitlines()
        if "=" in line and not line.startswith("#")
    )
    cache = Path(os.environ.get("BLACKBIRD_RTORRENT_CACHE", RTORRENT_DIR / ".cache"))
    out = []
    for key, name, licence, static_only in RTORRENT_STACK:
        version = pins["RTORRENT_VERSION"] if key in ("rtorrent", "libtorrent") else pins[f"{key.upper()}_VERSION"]
        texts = []
        with tarfile.open(cache / f"{key}-{version}.tar.gz") as tar:
            for member in sorted(tar.getmembers(), key=lambda m: m.name):
                parts = member.name.split("/")
                if member.isfile() and len(parts) == 2 and LICENCE_FILE.match(parts[1]):
                    texts.append(read_bytes_text(tar.extractfile(member).read()))
        if not texts:
            raise Failure(f"{key}-{version}.tar.gz has no licence file")
        used = "bundled rtorrent (release builds link it in)" if static_only else ""
        out.append(Component("rtorrent", name, version, licence, texts, used_in=used))
    musl = STANDARD / "bundled" / "musl-1.2.5-COPYRIGHT.txt"
    out.append(Component("rtorrent", "musl (C library)", "1.2.5", "MIT", [read_text(musl)],
                         used_in="bundled rtorrent (release builds link it in)"))
    return out


def read_bytes_text(data: bytes) -> str:
    text = data.decode("utf-8", errors="replace").replace("\r\n", "\n").replace("\r", "\n").lstrip("\ufeff")
    return "\n".join(line.rstrip() for line in text.split("\n")).strip("\n")


def rust_std(standard: dict[str, str], allowed: set[str]) -> Component:
    component = Component("toolchain", "Rust standard library", "", "MIT OR Apache-2.0",
                          used_in="desktop app, CLI")
    fill_standard(component, "The Rust Project Developers", standard, allowed)
    return component


def fill_standard(component: Component, holders: str, standard: dict[str, str], allowed: set[str]):
    tree = parse_spdx(component.licence)
    if not satisfied(tree, allowed):
        return  # main reports it with the other refused licences
    choice = standard_choice(tree, allowed, standard)
    if choice is None:
        raise Failure(
            f"{component.name} {component.version} has no licence file, and there's no standard "
            f"text in scripts/licenses/ for {component.licence}"
        )
    component.texts = [standard[c] for c in choice]
    # Names only: authors fields often carry e-mail addresses.
    component.holders = re.sub(r"\s*<[^>]*>", "", holders).strip() or "its authors"


# ---- Output ------------------------------------------------------------------


def text_key(text: str) -> str:
    return hashlib.sha256(" ".join(text.split()).encode()).hexdigest()


def cell(text: str) -> str:
    return text.replace("|", "\\|")


def render(components: list[Component]) -> str:
    components.sort(key=lambda c: (ORDER[c.kind], c.name.lower(), c.version))
    numbers: dict[str, int] = {}
    texts: list[str] = []
    users: dict[int, list[str]] = {}
    rows = []
    for c in components:
        refs = []
        for text in c.texts:
            key = text_key(text)
            if key not in numbers:
                numbers[key] = len(texts) + 1
                texts.append(text)
            n = numbers[key]
            label = f"{c.name} {c.version}".strip()
            if c.holders:
                label += f" (standard text; copyright {c.holders})"
            if label not in users.setdefault(n, []):
                users[n].append(label)
            if f"[{n}](#text-{n})" not in refs:
                refs.append(f"[{n}](#text-{n})")
        used_in = c.used_in or USED_IN[c.kind]
        rows.append(
            f"| {cell(c.name)} | {c.version} | {cell(c.licence)} | {used_in} | {', '.join(refs)} |"
        )

    lines = [
        "# Third-party notices",
        "",
        "Blackbird is under the MIT License ([LICENSE](LICENSE)). Its binaries include the "
        "open-source components below, and this file reproduces their licences as those "
        "licences require. Where a component offers a choice of licences, Blackbird uses it "
        "under any one of them.",
        "",
        "The bundled rtorrent is a separate program under the GPL (version 2 or later), not "
        "part of Blackbird's code; its components are listed last. Each release offers its "
        "complete source, and that of every library linked into it, as "
        "`rtorrent-source-<version>.tar.gz`, built by `third_party/rtorrent/build.sh`.",
        "",
        "Generated by `scripts/third_party_notices.py`; don't edit it by hand. CI runs "
        "`python3 scripts/third_party_notices.py --check`, which fails when this file is out "
        "of date or a component's licence isn't allowed.",
        "",
        f"{len(components)} components, {len(texts)} distinct licence texts.",
        "",
        "## Components",
        "",
        "| Component | Version | Licence | Used in | Licence text |",
        "|---|---|---|---|---|",
        *rows,
        "",
        "## Licence texts",
    ]
    for n, text in enumerate(texts, start=1):
        fence = "````"
        while fence in text:
            fence += "`"
        lines += [
            "",
            f'### <a id="text-{n}"></a>Text {n}',
            "",
            "Used by: " + "; ".join(users[n]) + ".",
            "",
            fence + "text",
            text,
            fence,
        ]
    return "\n".join(lines) + "\n"


def allowed_licences() -> set[str]:
    deny = tomllib.loads((ROOT / "deny.toml").read_text())
    return set(deny["licenses"]["allow"]) | EXTRA_ALLOWED


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--check", action="store_true",
                        help="fail if THIRD_PARTY_NOTICES.md is out of date, instead of writing it")
    options = parser.parse_args()

    try:
        allowed = allowed_licences()
        standard = {p.stem: read_text(p) for p in sorted(STANDARD.glob("*.txt"))}
        components = (
            rust_components(standard, allowed)
            + [rust_std(standard, allowed)]
            + go_components()
            + js_components(standard, allowed)
            + asset_components()
            + rtorrent_components()
        )
        refused = [
            f"{c.name} {c.version}: {c.licence}".strip()
            for c in components
            if not satisfied(parse_spdx(c.licence), RTORRENT_ALLOWED if c.kind == "rtorrent" else allowed)
        ]
        if refused:
            raise Failure("licences that aren't allowed (deny.toml):\n  " + "\n  ".join(refused))
        notices = render(components)
    except Failure as err:
        print(f"third_party_notices: {err}", file=sys.stderr)
        return 1

    if options.check:
        current = OUTPUT.read_text() if OUTPUT.exists() else ""
        if current != notices:
            diff = difflib.unified_diff(
                current.splitlines(), notices.splitlines(),
                "THIRD_PARTY_NOTICES.md", "generated", lineterm="", n=0,
            )
            print("\n".join(list(diff)[:40]), file=sys.stderr)
            print("third_party_notices: THIRD_PARTY_NOTICES.md is out of date; run "
                  "python3 scripts/third_party_notices.py", file=sys.stderr)
            return 1
        print(f"THIRD_PARTY_NOTICES.md is up to date ({len(components)} components)")
        return 0

    OUTPUT.write_text(notices)
    print(f"wrote THIRD_PARTY_NOTICES.md ({len(components)} components, {len(notices) // 1024} KiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
