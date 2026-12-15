// Package fetch downloads .torrent files for the add endpoint without
// letting users make the server reach its own network (SSRF).
package fetch

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"syscall"
	"time"
)

const (
	DefaultTimeout  = 10 * time.Second
	DefaultMaxBytes = 10 << 20
	maxRedirects    = 3
)

// ErrBlocked is returned for addresses on the server's own networks.
var ErrBlocked = errors.New("that address is on a private, loopback or link-local network")

// blocked lists special-purpose ranges beyond what netip classifies.
var blocked = []netip.Prefix{
	netip.MustParsePrefix("0.0.0.0/8"),     // "this network"
	netip.MustParsePrefix("100.64.0.0/10"), // carrier-grade NAT
	netip.MustParsePrefix("192.0.0.0/24"),  // IETF protocol assignments
	netip.MustParsePrefix("198.18.0.0/15"), // benchmarking
	netip.MustParsePrefix("240.0.0.0/4"),   // reserved, and broadcast
	netip.MustParsePrefix("64:ff9b::/96"),
	netip.MustParsePrefix("64:ff9b:1::/48"),
}

// Public reports whether a connection to addr may leave the server's networks.
func Public(addr netip.Addr) bool {
	addr = addr.Unmap()
	if !addr.IsValid() || addr.IsLoopback() || addr.IsPrivate() || addr.IsLinkLocalUnicast() ||
		addr.IsLinkLocalMulticast() || addr.IsInterfaceLocalMulticast() || addr.IsMulticast() || addr.IsUnspecified() {
		return false
	}
	for _, prefix := range blocked {
		if prefix.Contains(addr) {
			return false
		}
	}
	return true
}

type Fetcher struct {
	client   *http.Client
	maxBytes int64
}

// New returns a fetcher. allowPrivate lifts the address check.
func New(allowPrivate bool, timeout time.Duration, maxBytes int64) *Fetcher {
	dialer := &net.Dialer{Timeout: timeout}
	if !allowPrivate {
		// Check the address actually dialed, after DNS, so a name that
		// resolves to 127.0.0.1 or changes between lookups is caught too.
		dialer.Control = func(network, address string, _ syscall.RawConn) error {
			host, _, err := net.SplitHostPort(address)
			if err != nil {
				return err
			}
			addr, err := netip.ParseAddr(host)
			if err != nil || !Public(addr) {
				return ErrBlocked
			}
			return nil
		}
	}
	transport := &http.Transport{
		Proxy:               nil, // a proxy would hide the real destination from the check
		DialContext:         dialer.DialContext,
		TLSHandshakeTimeout: timeout,
		MaxIdleConns:        4,
		IdleConnTimeout:     30 * time.Second,
	}
	return &Fetcher{maxBytes: maxBytes, client: &http.Client{
		Transport: transport,
		Timeout:   timeout,
		CheckRedirect: func(request *http.Request, via []*http.Request) error {
			if len(via) >= maxRedirects {
				return fmt.Errorf("more than %d redirects", maxRedirects)
			}
			if (request.URL.Scheme != "http" && request.URL.Scheme != "https") || request.URL.User != nil {
				return errors.New("redirected to a non-HTTP URL or a URL with credentials")
			}
			// Private tracker feed/attachment URLs can put passkeys in the query or path.
			request.Header.Del("Referer")
			return nil
		},
	}}
}

// Get downloads an http(s) URL of at most maxBytes.
func (f *Fetcher) Get(ctx context.Context, raw string) ([]byte, error) {
	data, _, err := f.GetResource(ctx, raw, "application/x-bittorrent, */*;q=0.5")
	return data, err
}

// GetResource returns the final URL for resolving relative feed references.
func (f *Fetcher) GetResource(ctx context.Context, raw, accept string) ([]byte, *url.URL, error) {
	parsed, err := url.Parse(raw)
	if err != nil || (parsed.Scheme != "http" && parsed.Scheme != "https") || parsed.Host == "" {
		return nil, nil, errors.New("not an http(s) URL")
	}
	if parsed.User != nil {
		return nil, nil, errors.New("URLs with credentials are not fetched")
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, parsed.String(), nil)
	if err != nil {
		return nil, nil, err
	}
	request.Header.Set("User-Agent", "Blackbird")
	request.Header.Set("Accept", accept)
	response, err := f.client.Do(request)
	if err != nil {
		if errors.Is(err, ErrBlocked) {
			return nil, nil, ErrBlocked
		}
		var timeout interface{ Timeout() bool }
		if errors.As(err, &timeout) && timeout.Timeout() {
			return nil, nil, errors.New("the download timed out")
		}
		return nil, nil, fmt.Errorf("download failed: %w", err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return nil, nil, fmt.Errorf("the server answered %s", response.Status)
	}
	if response.ContentLength > f.maxBytes {
		return nil, nil, fmt.Errorf("the file is larger than %d MiB", f.maxBytes>>20)
	}
	data, err := io.ReadAll(io.LimitReader(response.Body, f.maxBytes+1))
	if err != nil {
		return nil, nil, fmt.Errorf("download failed: %w", err)
	}
	if int64(len(data)) > f.maxBytes {
		return nil, nil, fmt.Errorf("the file is larger than %d MiB", f.maxBytes>>20)
	}
	return data, response.Request.URL, nil
}
