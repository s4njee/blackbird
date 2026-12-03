# Build all of Blackbird into dist/ (plan E34.2):
#
#   make                  rtorrent, the web server with its console, the desktop app and the CLI
#   make check            list missing toolchains and libraries, with install commands
#   make server|desktop|rtorrent   one part
#   make install PREFIX=~/.local   copy dist/ into a prefix (default /usr/local); on macOS,
#                                  Blackbird.app goes to APPDIR (default /Applications)
#   make uninstall PREFIX=…        remove what install copied; downloads are never touched
#   make dist-docker      the Linux build in pinned images (only Docker needed) into dist-docker/
#
# dist/ is laid out like an installed prefix: bin/blackbird, bin/blackbird-desktop,
# bin/blackbird-cli, libexec/blackbird/rtorrent, share/…, and the licences in
# share/licenses/blackbird. `blackbird` finds rtorrent at ../libexec/blackbird/rtorrent.
# On macOS the desktop app is dist/Blackbird.app instead, with its own copy of rtorrent.

DIST ?= $(CURDIR)/dist
PREFIX ?= /usr/local
APPDIR ?= /Applications
VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null || sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OS := $(shell uname -s)

.PHONY: all check server desktop rtorrent licences install uninstall clean dist-docker
# Each part already builds in parallel inside (cargo, go, the rtorrent script); running them
# one after another keeps `make check` first and the output readable.
.NOTPARALLEL:

all: check rtorrent server desktop licences
	@echo "Built Blackbird $(VERSION) into $(DIST)"

check:
	@scripts/check-deps.sh $(or $(PART),all)

# rtorrent: rebuilt only when the pins or the script change.
rtorrent: $(DIST)/libexec/blackbird/rtorrent
$(DIST)/libexec/blackbird/rtorrent: third_party/rtorrent/build.sh third_party/rtorrent/versions.env
	third_party/rtorrent/build.sh --dist $(DIST)

server:
	pnpm -C web/ui install --frozen-lockfile
	pnpm -C web/ui build
	mkdir -p $(DIST)/bin
	cd web && CGO_ENABLED=0 go build -trimpath -tags ui_dist -ldflags "-X main.version=$(VERSION)" -o $(DIST)/bin/blackbird ./cmd/blackbird

desktop:
	cargo build --release --locked -p blackbird-app -p blackbird-cli
ifeq ($(OS),Linux)
	packaging/linux/install.sh $(DIST) target/release
else
	install -d $(DIST)/bin
	install -m 755 target/release/blackbird-cli $(DIST)/bin/
	packaging/macos/bundle.sh $(DIST)/Blackbird.app target/release/blackbird-desktop \
		$(wildcard $(DIST)/libexec/blackbird/rtorrent)
endif

licences:
	install -d $(DIST)/share/licenses/blackbird
	install -m 644 LICENSE THIRD_PARTY_NOTICES.md $(DIST)/share/licenses/blackbird/

# Installs whatever dist/ holds, so `make server install` works without the desktop parts.
install:
	@test -d $(DIST) || { echo "Nothing built yet: run make first"; exit 1; }
	cd $(DIST) && find . -path ./Blackbird.app -prune -o -type f -print | while read -r file; do \
		mode=644; [ -x "$$file" ] && mode=755; \
		target="$(DESTDIR)$(PREFIX)/$${file#./}"; \
		mkdir -p "$$(dirname "$$target")" && install -m $$mode "$$file" "$$target" || exit 1; \
	done
	@echo "Installed into $(DESTDIR)$(PREFIX)"
	@if [ -d $(DIST)/Blackbird.app ]; then \
		mkdir -p "$(DESTDIR)$(APPDIR)" && rm -rf "$(DESTDIR)$(APPDIR)/Blackbird.app" && \
		cp -R $(DIST)/Blackbird.app "$(DESTDIR)$(APPDIR)/" && \
		echo "Installed the desktop app as $(DESTDIR)$(APPDIR)/Blackbird.app"; \
	fi

uninstall:
	@test -d $(DIST) || { echo "uninstall uses dist/ to know what was installed: run make first"; exit 1; }
	cd $(DIST) && find . -path ./Blackbird.app -prune -o -type f -print | while read -r file; do rm -f "$(DESTDIR)$(PREFIX)/$${file#./}"; done
	@if [ -d $(DIST)/Blackbird.app ]; then rm -rf "$(DESTDIR)$(APPDIR)/Blackbird.app"; fi
	@-rmdir "$(DESTDIR)$(PREFIX)/libexec/blackbird" "$(DESTDIR)$(PREFIX)/share/doc/blackbird/rtorrent" \
		"$(DESTDIR)$(PREFIX)/share/doc/blackbird" "$(DESTDIR)$(PREFIX)/share/blackbird/source" \
		"$(DESTDIR)$(PREFIX)/share/blackbird" "$(DESTDIR)$(PREFIX)/share/licenses/blackbird" 2>/dev/null
	@echo "Removed Blackbird from $(DESTDIR)$(PREFIX); config, state and downloads are left alone"

# Linux artifacts built in docker/build's pinned images, with a fully static rtorrent (E34.3).
# DOCKER_BUILD_FLAGS=--no-cache rebuilds every layer.
DIST_DOCKER ?= $(CURDIR)/dist-docker
dist-docker:
	docker build $(DOCKER_BUILD_FLAGS) -f docker/build/Dockerfile --build-arg VERSION=$(VERSION) --target dist \
		--output type=local,dest=$(DIST_DOCKER) .
	@echo "Built Blackbird $(VERSION) for Linux into $(DIST_DOCKER)"

clean:
	rm -rf $(DIST) $(DIST_DOCKER)
