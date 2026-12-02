# ADR-0001: GPUI and mkit versions

- Status: accepted (M0)
- Date: 2026-10-31

## Context

GPUI has no stable release. mkit (`s4njee/mkit`), the component kit behind the design, pins a specific GPUI snapshot. Two GPUI versions in one binary would not link.

## Decision

- Depend on `gpui-pre =0.3.5` (crate alias `gpui`) and `gpui-pre-platform =0.3.5` with the `wayland` and `x11` features. These are exactly the versions mkit pins.
- Depend on mkit by git at rev `7d4511a3ae6948ce02e08ed507cc84eab6f2b1ad`, with `default-features = false` so only the components we use are compiled. (The `mkit` name on crates.io belongs to an unrelated crate.)
- Upgrade GPUI only together with mkit, in a dedicated PR.
- Only `blackbird-app` depends on GPUI. `rtorrent-rpc`, `blackbird-core`, `blackbird-cli` and `blackbird-testkit` stay GUI-free.

## Consequences

- `gpui-pre-platform` panics at start-up without a Linux backend feature. The workspace dependency enables both backends.
- CI needs the Wayland/X11/xkb/Vulkan development headers to build the app crate.
