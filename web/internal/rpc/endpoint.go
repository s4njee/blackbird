package rpc

import (
	"errors"
	"net"
	"net/netip"
	"net/url"
	"path/filepath"
	"strconv"
	"strings"
)

// Endpoint identifies the address of a daemon's RPC interface.
type Endpoint struct {
	scheme  string
	address string
	httpURL *url.URL
}

// ParseEndpoint accepts Unix sockets, SCGI/TCP addresses, and HTTP(S) URLs.
func ParseEndpoint(value string) (Endpoint, error) {
	switch {
	case strings.HasPrefix(value, "unix://"):
		path := strings.TrimPrefix(value, "unix://")
		if path == "" {
			return Endpoint{}, errors.New("invalid endpoint: missing socket path")
		}
		return Endpoint{scheme: "unix", address: path}, nil
	case strings.HasPrefix(value, "/"):
		return Endpoint{scheme: "unix", address: value}, nil
	case strings.HasPrefix(value, "scgi://"):
		address := strings.TrimRight(strings.TrimPrefix(value, "scgi://"), "/")
		host, port, ok := splitAddress(address)
		if !ok {
			return Endpoint{}, errors.New("invalid endpoint: expected scgi://host:port")
		}
		return Endpoint{scheme: "scgi", address: net.JoinHostPort(host, strconv.Itoa(int(port)))}, nil
	case strings.HasPrefix(value, "http://"), strings.HasPrefix(value, "https://"):
		return parseHTTPURL(value)
	default:
		return Endpoint{}, errors.New("invalid endpoint: expected unix:///path, scgi://host:port or http(s)://host/RPC2")
	}
}

func parseHTTPURL(value string) (Endpoint, error) {
	u, err := url.Parse(value)
	if err != nil || u.Hostname() == "" || strings.HasSuffix(u.Host, ":") || u.Fragment != "" {
		return Endpoint{}, errors.New("invalid endpoint: invalid HTTP authority or path")
	}
	if u.User != nil {
		return Endpoint{}, errors.New("invalid endpoint: put credentials in daemon configuration")
	}
	port := u.Port()
	if port == "" {
		port = "80"
		if u.Scheme == "https" {
			port = "443"
		}
	}
	n, err := strconv.ParseUint(port, 10, 16)
	if err != nil {
		return Endpoint{}, errors.New("invalid endpoint: bad host or port")
	}
	if u.Path == "" {
		u.Path = "/RPC2"
	}
	return Endpoint{scheme: u.Scheme, address: net.JoinHostPort(u.Hostname(), strconv.Itoa(int(n))), httpURL: u}, nil
}

func splitAddress(address string) (string, uint16, bool) {
	if address == "" {
		return "", 0, false
	}
	var host, port string
	if address[0] == '[' {
		close := strings.IndexByte(address, ']')
		if close < 0 || !strings.HasPrefix(address[close+1:], ":") {
			return "", 0, false
		}
		host, port = address[1:close], address[close+2:]
	} else {
		colon := strings.LastIndexByte(address, ':')
		if colon < 0 {
			return "", 0, false
		}
		host, port = address[:colon], address[colon+1:]
	}
	n, err := strconv.ParseUint(strings.TrimPrefix(port, "+"), 10, 16)
	return host, uint16(n), err == nil
}

func (e Endpoint) String() string {
	if e.httpURL != nil {
		// A configured path may have a query used by its reverse proxy.
		// Keep query values out of user-facing errors and diagnostic logs.
		u := *e.httpURL
		u.RawQuery, u.ForceQuery = "", false
		return u.String()
	}
	return e.scheme + "://" + e.address
}

func (e Endpoint) gateKey() string {
	if e.scheme == "unix" {
		if path, err := filepath.Abs(e.address); err == nil {
			return e.scheme + "://" + path
		}
	} else {
		host, port, err := net.SplitHostPort(e.address)
		if err == nil {
			if ip, err := netip.ParseAddr(host); err == nil {
				host = ip.Unmap().String()
			} else {
				host = strings.ToLower(host)
			}
			return e.scheme + "://" + net.JoinHostPort(host, port)
		}
	}
	return e.String()
}
