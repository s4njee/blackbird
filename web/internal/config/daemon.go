package config

import (
	"errors"
	"os"
	"path/filepath"

	"rstorrent/web/internal/rpc"
)

// Daemon describes how to reach the RPC endpoint and where its password is stored.
type Daemon struct {
	URL          string `toml:"url"`
	Protocol     string `toml:"protocol"`
	Username     string `toml:"username"`
	PasswordFile string `toml:"password_file"`
	PasswordEnv  string `toml:"password_env"`
	CAFile       string `toml:"ca_file"`
	PinSHA256    string `toml:"pin_sha256"`
}

func (d *Daemon) configure(directory string) error {
	if value, ok := os.LookupEnv("RSTORRENT_WEB_DAEMON_URL"); ok {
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
