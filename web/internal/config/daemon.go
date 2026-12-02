package config

import (
	"errors"
	"path/filepath"

	"blackbird/web/internal/rpc"
)

// Daemon describes how to reach the RPC endpoint and where its password is stored.
type Daemon struct {
	// URL is the address of an rtorrent you run yourself: unix:///path/rpc.socket,
	// scgi://host:port or https://host/RPC2. Empty: Blackbird runs its own
	// ([rtorrent]). BLACKBIRD_DAEMON_URL overrides it.
	URL string `toml:"url"`
	// Protocol is "auto" (JSON-RPC, falling back to XML-RPC), "json" or "xml".
	Protocol string `toml:"protocol"`
	// Username for HTTP(S) basic authentication.
	Username string `toml:"username"`
	// PasswordFile holds the HTTP(S) password. Use it or password_env.
	PasswordFile string `toml:"password_file"`
	// PasswordEnv names an environment variable holding the password.
	PasswordEnv string `toml:"password_env"`
	// CAFile adds a certificate authority to trust for HTTPS.
	CAFile string `toml:"ca_file"`
	// PinSHA256 trusts exactly this certificate (its SHA-256 fingerprint).
	PinSHA256 string `toml:"pin_sha256"`
}

func (d *Daemon) configure(directory string, env *environment) error {
	if value, _, ok := env.lookup("DAEMON_URL"); ok {
		d.URL = value
	}
	if d.URL != "" {
		if _, err := rpc.ParseEndpoint(d.URL); err != nil {
			return err
		}
	}
	if _, err := rpc.ParseProtocol(d.Protocol); err != nil {
		return err
	}
	for _, key := range []*string{&d.PasswordFile, &d.CAFile} {
		if *key != "" && !filepath.IsAbs(*key) {
			*key = filepath.Join(directory, *key)
		}
	}
	if d.PasswordEnv != "" && d.PasswordFile != "" {
		return errors.New("choose either password_file or password_env")
	}
	return nil
}

// Transport loads referenced credentials and creates an RPC transport.
// url overrides the configured address when supplied.
func (d Daemon) Transport(url string) (*rpc.Transport, error) {
	if url == "" {
		url = d.URL
	}
	if url == "" {
		return nil, errors.New("set daemon.url or specify an RPC URL")
	}
	endpoint, err := rpc.ParseEndpoint(url)
	if err != nil {
		return nil, err
	}
	return rpc.NewTransport(endpoint, rpc.TransportOptions{HTTP: rpc.HTTPOptions{
		Username: d.Username, PasswordFile: d.PasswordFile, PasswordEnv: d.PasswordEnv,
		CAFile: d.CAFile, PinSHA256: d.PinSHA256,
	}})
}
