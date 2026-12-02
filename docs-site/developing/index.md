# Building

Blackbird is Rust (the desktop app and CLI), Go (the web server), SolidJS (the console) and C++ (the bundled rtorrent). `make check` lists what's missing; `make` builds everything into `dist/`:

```bash
make check
make
```

`make server`, `make desktop` and `make rtorrent` build one part. `make dist-docker` builds the Linux programs in pinned containers, reproducibly: two builds of one commit give identical files.

The web console has a development mode with hot reload:

```bash
make -C web dev
```
