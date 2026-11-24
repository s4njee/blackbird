package rpc

import (
	"errors"
	"net"
	"net/netip"
	"path/filepath"
	"strconv"
	"strings"
)

// Endpoint identifies the address of a daemon's RPC interface.
type Endpoint struct {
	scheme  string
	address string
}

// ParseEndpoint accepts a unix:// path, an absolute path, or a scgi://host:port URL.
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
	default:
		return Endpoint{}, errors.New("invalid endpoint: expected unix:///path or scgi://host:port")
	}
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
