package config

import (
	"errors"
	"fmt"
	"net/textproto"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

// Auth configures sign-in (ADR-0010).
type Auth struct {
	// UsersFile holds user records with argon2id hashes. Defaults to
	// $XDG_DATA_HOME/rstorrent-web/users.toml.
	UsersFile string `toml:"users_file"`
	// SessionsFile keeps signed-in sessions across restarts (hashed ids only).
	// Defaults to $XDG_STATE_HOME/rstorrent-web/sessions.json.
	SessionsFile string `toml:"sessions_file"`
	// SessionIdle ends a session after this long without requests.
	SessionIdle Duration `toml:"session_idle"`
	// SessionMax ends a session this long after sign-in, regardless of use.
	SessionMax Duration `toml:"session_max"`
	// TrustedHeader names a header carrying the user name set by a reverse
	// proxy that authenticates. Honoured only from trusted_proxies.
	TrustedHeader string `toml:"trusted_header"`
}

func defaultAuth() Auth {
	return Auth{
		SessionIdle: Duration(7 * 24 * time.Hour),
		SessionMax:  Duration(30 * 24 * time.Hour),
	}
}

func (a *Auth) configure(directory string, haveProxies bool) error {
	if a.UsersFile == "" {
		data, err := dataHome()
		if err != nil {
			return fmt.Errorf("locate users_file: %w", err)
		}
		a.UsersFile = filepath.Join(data, "rstorrent-web", "users.toml")
	} else {
		a.UsersFile = resolve(directory, a.UsersFile)
	}
	if a.SessionsFile == "" {
		state, err := StateHome()
		if err != nil {
			return fmt.Errorf("locate sessions_file: %w", err)
		}
		a.SessionsFile = filepath.Join(state, "rstorrent-web", "sessions.json")
	} else {
		a.SessionsFile = resolve(directory, a.SessionsFile)
	}
	if a.SessionIdle <= 0 || a.SessionMax <= 0 {
		return errors.New("session_idle and session_max must be positive")
	}
	if a.SessionIdle > a.SessionMax {
		return errors.New("session_idle can't be longer than session_max")
	}
	if a.TrustedHeader != "" {
		if !haveProxies {
			return errors.New("trusted_header needs trusted_proxies, or any client could claim to be any user")
		}
		a.TrustedHeader = textproto.CanonicalMIMEHeaderKey(a.TrustedHeader)
		if !validHeaderName(a.TrustedHeader) {
			return fmt.Errorf("trusted_header %q is not a valid header name", a.TrustedHeader)
		}
	}
	return nil
}

func validHeaderName(name string) bool {
	for _, r := range name {
		if !(r == '-' || r >= '0' && r <= '9' || r >= 'A' && r <= 'Z' || r >= 'a' && r <= 'z') {
			return false
		}
	}
	return name != ""
}

// StateHome is $XDG_STATE_HOME, defaulting to ~/.local/state.
func StateHome() (string, error) {
	if dir := os.Getenv("XDG_STATE_HOME"); filepath.IsAbs(dir) {
		return dir, nil
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(home, ".local", "state"), nil
}

func dataHome() (string, error) {
	if dir := os.Getenv("XDG_DATA_HOME"); filepath.IsAbs(dir) {
		return dir, nil
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(home, ".local", "share"), nil
}

// Duration is a TOML string such as "90s", "15m", "12h" or "7d".
type Duration time.Duration

func (d *Duration) UnmarshalText(text []byte) error {
	value := string(text)
	if days, ok := strings.CutSuffix(value, "d"); ok {
		n, err := strconv.ParseUint(days, 10, 16)
		if err != nil {
			return fmt.Errorf("invalid duration %q", value)
		}
		*d = Duration(time.Duration(n) * 24 * time.Hour)
		return nil
	}
	parsed, err := time.ParseDuration(value)
	if err != nil {
		return fmt.Errorf("invalid duration %q: use values like \"5s\", \"10m\", \"12h\" or \"7d\"", value)
	}
	*d = Duration(parsed)
	return nil
}

func (d Duration) Std() time.Duration { return time.Duration(d) }
