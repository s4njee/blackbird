# Architecture decision log

## Web server dependencies

| Component | Choice | Why |
|---|---|---|
| HTTP | Go standard library `net/http` | Routing, handler tests, timeouts and graceful shutdown |
| Configuration | `github.com/pelletier/go-toml/v2` | TOML decoding with unknown-field checks |
| Terminal detection | `golang.org/x/term` | Select text logs only when stderr is a terminal |
| WebSocket | `github.com/coder/websocket` | Live protocol with compression and context-aware I/O |
| Schema validation | `github.com/santhosh-tekuri/jsonschema/v6` (tests only) | Check Go wire samples against the same JSON Schema that generates browser types |
| Password hashing | `golang.org/x/crypto/argon2` (planned for E15.2) | Argon2id for stored passwords |
