.PHONY: build dev test e2e

build:
	pnpm -C ui build
	mkdir -p bin
	go build -tags ui_dist -o bin/blackbird ./cmd/blackbird

dev:
	mkdir -p bin
	go build -o bin/blackbird-dev ./cmd/blackbird
	@BLACKBIRD_LISTEN="$${BLACKBIRD_LISTEN:-127.0.0.1:8080}" bin/blackbird-dev serve --dev & \
		server_pid=$$!; \
		trap 'kill "$$server_pid" 2>/dev/null || true' EXIT; \
		pnpm -C ui dev

test:
	go test -race ./...
	pnpm -C ui test

e2e:
	pnpm -C ui e2e
