// Package config loads and validates the web server's configuration.
package config

import (
	"crypto/tls"
	"errors"
	"fmt"
	"io/fs"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"

	"github.com/pelletier/go-toml/v2"
)

type Config struct {
	// renamedEnv are old variable names read in place of new ones (E33.2).
	renamedEnv []string

	// Listen is an IP:port. An empty host listens on every interface.
	Listen string `toml:"listen"`
	// BasePath serves the console below a prefix such as /rtorrent behind a
	// reverse proxy. Load normalizes it to "" or "/name" without a trailing slash.
	BasePath string `toml:"base_path"`
	// TrustedProxies lists the reverse proxies (CIDRs or IPs) allowed to
	// forward client details and, with auth.trusted_header, the user name.
	TrustedProxies []string       `toml:"trusted_proxies"`
	Proxies        []netip.Prefix `toml:"-"`

	TLS    TLS    `toml:"tls"`
	Daemon Daemon `toml:"daemon"`
	// Rtorrent is the rtorrent Blackbird runs when Daemon.URL is empty.
	Rtorrent Rtorrent `toml:"rtorrent"`
	Auth     Auth     `toml:"auth"`

	// DownloadRoots are the directories the server may move or delete torrent
	// data in. Empty disables those actions.
	DownloadRoots []string `toml:"download_roots"`
	// StateFile keeps the server's own settings (alternative limits, their
	// schedule, the queue, write-only rtorrent values). Defaults to
	// $XDG_STATE_HOME/blackbird/state.json.
	StateFile string `toml:"state_file"`
	// TrashDir, when set, receives deleted torrent data instead of it being
	// removed outright.
	TrashDir string `toml:"trash_dir"`
	// SessionDir is where this server can read rtorrent's session folder
	// (session.path), for .torrent details such as the comment. Empty means
	// the path rtorrent reports, which works when both share a filesystem.
	SessionDir string    `toml:"session_dir"`
	Volumes    []Volume  `toml:"volumes"`
	Fetch      Fetch     `toml:"fetch"`
	Polling    Polling   `toml:"polling"`
	Live       Live      `toml:"live"`
	PortCheck  PortCheck `toml:"port_check"`
	// QBittorrent serves a qBittorrent-compatible API under /api/v2 for
	// Sonarr, Radarr and similar tools (E32.2). Off by default.
	QBittorrent QBittorrent `toml:"qbittorrent"`
}

// QBittorrent turns the qBittorrent-compatible API on.
type QBittorrent struct {
	// Enabled serves the API at /api/v2 (docs: integrations). Default false.
	Enabled bool `toml:"enabled"`
}

// PortCheck tunes the port check (E32.3). Zero durations keep the defaults.
type PortCheck struct {
	// Interval between samples of incoming peers. Default 5 minutes.
	Interval Duration `toml:"interval"`
	// Window without an incoming peer, while torrents are active, after
	// which the port counts as probably closed. Default 1 hour.
	Window Duration `toml:"window"`
	// ExternalURL, when set, is asked whether the port is reachable from
	// outside; {port} is replaced by rtorrent's listening port. It answers
	// JSON with a boolean "open", or text containing "open" or "closed".
	// Off by default: it tells a third party your address and port.
	ExternalURL string `toml:"external_url"`
}

// Live limits WebSocket connections to /api/live. Zero keeps the default.
type Live struct {
	MaxBrowsers        int `toml:"max_browsers"`          // default 100
	MaxBrowsersPerUser int `toml:"max_browsers_per_user"` // default 20
}

// TLS serves HTTPS directly. Set both files or neither.
type TLS struct {
	// Cert is the certificate chain, PEM.
	Cert string `toml:"cert"`
	// Key is its private key, PEM.
	Key string `toml:"key"`
}

func (t TLS) Enabled() bool { return t.Cert != "" }

// Volume is a filesystem whose usage the stats page reports.
type Volume struct {
	// Path is any folder on the filesystem to report.
	Path string `toml:"path"`
	// Name labels it on the statistics page. Default: the folder's name.
	Name string `toml:"name"`
}

// Fetch controls server-side downloads of .torrent URLs.
type Fetch struct {
	// AllowPrivate permits URLs that resolve to private, loopback or
	// link-local addresses. Off by default to prevent request forgery.
	AllowPrivate bool `toml:"allow_private"`
}

// DefaultPath is the config file used without --config:
// $XDG_CONFIG_HOME/blackbird/config.toml or the platform's equivalent.
func DefaultPath() (string, error) {
	dir, err := os.UserConfigDir()
	if err != nil {
		return "", fmt.Errorf("locate default config: %w", err)
	}
	return filepath.Join(dir, Folder, "config.toml"), nil
}

// DefaultListen is the console's address when the config file sets none.
const DefaultListen = "127.0.0.1:8080"

// Load applies defaults, the TOML file, and environment overrides in that order.
// A missing default file is normal on the first run.
func Load(path string) (Config, error) {
	cfg := Config{Listen: DefaultListen, Auth: defaultAuth()}
	implicit := path == ""
	if implicit {
		var err error
		if path, err = DefaultPath(); err != nil {
			return Config{}, err
		}
	}

	if err := readFile(path, &cfg); err != nil && !(implicit && errors.Is(err, fs.ErrNotExist)) {
		return Config{}, fmt.Errorf("load config %q: %w", path, err)
	}
	if err := cfg.configure(filepath.Dir(path)); err != nil {
		return Config{}, err
	}
	return cfg, nil
}

func (c *Config) configure(directory string) error {
	env := &environment{}
	defer func() { c.renamedEnv = env.renamed }()
	source := "listen"
	if value, name, ok := env.lookup("LISTEN"); ok {
		c.Listen = value
		source = name
	}
	if err := validateListen(c.Listen); err != nil {
		return fmt.Errorf("%s: %w", source, err)
	}

	source = "base_path"
	if value, name, ok := env.lookup("BASE_PATH"); ok {
		c.BasePath = value
		source = name
	}
	base, err := normalizeBasePath(c.BasePath)
	if err != nil {
		return fmt.Errorf("%s: %w", source, err)
	}
	c.BasePath = base

	c.Proxies = c.Proxies[:0]
	for _, entry := range c.TrustedProxies {
		prefix, err := parsePrefix(entry)
		if err != nil {
			return fmt.Errorf("trusted_proxies: %q: %w", entry, err)
		}
		c.Proxies = append(c.Proxies, prefix)
	}

	if err := c.TLS.configure(directory); err != nil {
		return fmt.Errorf("tls: %w", err)
	}
	if err := c.Daemon.configure(directory, env); err != nil {
		return fmt.Errorf("daemon: %w", err)
	}
	if err := c.Auth.configure(directory, len(c.Proxies) > 0); err != nil {
		return fmt.Errorf("auth: %w", err)
	}
	if err := c.Rtorrent.configure(directory); err != nil {
		return fmt.Errorf("rtorrent: %w", err)
	}
	if c.ManagesRtorrent() && len(c.DownloadRoots) == 0 {
		// The managed rtorrent downloads here; serve creates it before starting.
		c.DownloadRoots = []string{c.Rtorrent.Downloads}
	} else if err := c.configureRoots(directory); err != nil {
		return fmt.Errorf("download_roots: %w", err)
	}
	if c.StateFile == "" {
		state, err := StateHome()
		if err != nil {
			return fmt.Errorf("state_file: %w", err)
		}
		c.StateFile = filepath.Join(state, Folder, "state.json")
	} else {
		c.StateFile = resolve(directory, c.StateFile)
	}
	if c.TrashDir != "" {
		dir, err := absoluteDirectory(directory, c.TrashDir, true)
		if err != nil {
			return fmt.Errorf("trash_dir: %q: %w", c.TrashDir, err)
		}
		c.TrashDir = dir
	}
	if c.SessionDir != "" {
		dir, err := absoluteDirectory(directory, c.SessionDir, false)
		if err != nil {
			return fmt.Errorf("session_dir: %q: %w", c.SessionDir, err)
		}
		c.SessionDir = dir
	}
	if err := c.configureVolumes(directory); err != nil {
		return fmt.Errorf("volumes: %w", err)
	}
	if err := c.Polling.validate(); err != nil {
		return fmt.Errorf("polling: %w", err)
	}
	if c.Live.MaxBrowsers < 0 || c.Live.MaxBrowsersPerUser < 0 {
		return errors.New("live: limits can't be negative")
	}
	if c.PortCheck.Interval < 0 || c.PortCheck.Window < 0 {
		return errors.New("port_check: durations can't be negative")
	}
	if u := c.PortCheck.ExternalURL; u != "" && !strings.HasPrefix(u, "https://") && !strings.HasPrefix(u, "http://") {
		return errors.New("port_check.external_url must be an http(s) URL")
	}
	return nil
}

// Warnings describes valid but risky settings, for `config check` and startup.
func (c Config) Warnings() []string {
	warnings := append([]string(nil), c.renamedEnv...)
	if !c.Loopback() && !c.TLS.Enabled() && len(c.Proxies) == 0 {
		warnings = append(warnings, fmt.Sprintf(
			"listen %s accepts connections from other machines over plain HTTP; "+
				"set [tls] cert and key, or put a TLS reverse proxy in front and list it in trusted_proxies",
			c.Listen))
	}
	if c.Fetch.AllowPrivate {
		warnings = append(warnings,
			"fetch.allow_private lets anyone signed in make the server request addresses on your local network")
	}
	return warnings
}

// Loopback reports whether Listen only accepts connections from this machine.
func (c Config) Loopback() bool {
	host, _, err := net.SplitHostPort(c.Listen)
	if err != nil {
		return false
	}
	addr, err := netip.ParseAddr(host)
	return err == nil && addr.IsLoopback()
}

func readFile(path string, cfg *Config) error {
	file, err := os.Open(path)
	if err != nil {
		return err
	}
	defer file.Close()

	err = toml.NewDecoder(file).DisallowUnknownFields().Decode(cfg)
	var unknown *toml.StrictMissingError
	if errors.As(err, &unknown) {
		keys := make([]string, 0, len(unknown.Errors))
		for _, field := range unknown.Errors {
			keys = append(keys, strings.Join(field.Key(), "."))
		}
		return fmt.Errorf("unknown TOML keys: %s", strings.Join(keys, ", "))
	}
	return err
}

func validateListen(listen string) error {
	host, port, err := net.SplitHostPort(listen)
	if err != nil {
		return errors.New("expected an address like 127.0.0.1:8080, [::1]:8080 or :8080")
	}
	if host != "" {
		addr, err := netip.ParseAddr(host)
		if err != nil {
			return fmt.Errorf("%q is not an IP address; use an IP such as 127.0.0.1 or 0.0.0.0, or leave it empty for every interface", host)
		}
		if addr.Zone() != "" {
			return errors.New("IPv6 zones are not supported")
		}
	}
	if _, err := strconv.ParseUint(port, 10, 16); err != nil {
		return errors.New("expected a numeric port between 0 and 65535")
	}
	return nil
}

var basePathSegment = regexp.MustCompile(`^[A-Za-z0-9._~-]+$`)

func normalizeBasePath(value string) (string, error) {
	trimmed := strings.Trim(value, "/")
	if trimmed == "" {
		return "", nil
	}
	if !strings.HasPrefix(value, "/") {
		return "", errors.New(`must start with "/", like "/rtorrent"`)
	}
	for segment := range strings.SplitSeq(trimmed, "/") {
		if segment == "." || segment == ".." || !basePathSegment.MatchString(segment) {
			return "", fmt.Errorf("%q: use letters, digits and . _ ~ - separated by single slashes", value)
		}
	}
	return "/" + trimmed, nil
}

func parsePrefix(entry string) (netip.Prefix, error) {
	if strings.Contains(entry, "/") {
		prefix, err := netip.ParsePrefix(entry)
		if err != nil {
			return netip.Prefix{}, errors.New("expected a CIDR such as 10.0.0.0/8 or an IP address")
		}
		return prefix.Masked(), nil
	}
	addr, err := netip.ParseAddr(entry)
	if err != nil {
		return netip.Prefix{}, errors.New("expected a CIDR such as 10.0.0.0/8 or an IP address")
	}
	return netip.PrefixFrom(addr, addr.BitLen()), nil
}

func (t *TLS) configure(directory string) error {
	if (t.Cert == "") != (t.Key == "") {
		return errors.New("set both cert and key, or neither")
	}
	if t.Cert == "" {
		return nil
	}
	t.Cert = resolve(directory, t.Cert)
	t.Key = resolve(directory, t.Key)
	if _, err := tls.LoadX509KeyPair(t.Cert, t.Key); err != nil {
		return fmt.Errorf("load certificate and key: %w", err)
	}
	return nil
}

func (c *Config) configureRoots(directory string) error {
	for i, root := range c.DownloadRoots {
		path, err := absoluteDirectory(directory, root, true)
		if err != nil {
			return fmt.Errorf("%q: %w", root, err)
		}
		if path == filepath.Dir(path) {
			return fmt.Errorf("%q: a filesystem root can't be a download root", root)
		}
		c.DownloadRoots[i] = path
	}
	return nil
}

func (c *Config) configureVolumes(directory string) error {
	for i := range c.Volumes {
		volume := &c.Volumes[i]
		if volume.Path == "" {
			return fmt.Errorf("entry %d: path is required", i+1)
		}
		path, err := absoluteDirectory(directory, volume.Path, false)
		if err != nil {
			return fmt.Errorf("%q: %w", volume.Path, err)
		}
		volume.Path = path
		if volume.Name == "" {
			volume.Name = path
		}
	}
	return nil
}

// absoluteDirectory cleans a configured directory. Download roots must exist,
// because the server acts on them; volumes may be absent (shown as unknown).
func absoluteDirectory(directory, value string, mustExist bool) (string, error) {
	if !filepath.IsAbs(value) {
		return "", errors.New("must be an absolute path")
	}
	path := resolve(directory, value)
	if !mustExist {
		return path, nil
	}
	info, err := os.Stat(path)
	if err != nil {
		return "", fmt.Errorf("can't be read: %w", err)
	}
	if !info.IsDir() {
		return "", errors.New("is not a directory")
	}
	return path, nil
}

func resolve(directory, path string) string {
	if !filepath.IsAbs(path) {
		path = filepath.Join(directory, path)
	}
	return filepath.Clean(path)
}
