// Package rpc communicates with a daemon's RPC interface.
package rpc

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"net"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	DefaultTimeout      = 10 * time.Second
	DefaultBatchTimeout = 30 * time.Second
	DefaultConcurrency  = 2
	MaxBody             = 1 << 30
)

// ErrorKind identifies transport failures independently of their user-facing text.
type ErrorKind string

const (
	SocketNotFound    ErrorKind = "socket_not_found"
	PermissionDenied  ErrorKind = "permission_denied"
	ConnectionRefused ErrorKind = "connection_refused"
	NotRtorrent       ErrorKind = "not_rtorrent"
	Interrupted       ErrorKind = "interrupted"
	Timeout           ErrorKind = "timeout"
	Unauthorized      ErrorKind = "unauthorized"
	TLSFailure        ErrorKind = "tls"
	TransportIO       ErrorKind = "io"
)

// TransportError carries the endpoint, optional response status, and original error.
type TransportError struct {
	Kind       ErrorKind
	Endpoint   Endpoint
	Detail     string
	StatusCode int
	Timeout    time.Duration
	Err        error
}

func (e *TransportError) Error() string {
	switch e.Kind {
	case SocketNotFound:
		return fmt.Sprintf("socket not found: %s (is rtorrent running with network.scgi.open_local?)", e.Endpoint.address)
	case PermissionDenied:
		return fmt.Sprintf("permission denied: %s (check the socket's owner and mode)", e.Endpoint)
	case ConnectionRefused:
		return fmt.Sprintf("connection refused by %s (is rtorrent listening there?)", e.Endpoint)
	case NotRtorrent:
		return fmt.Sprintf("%s answered, but not like rtorrent: %s", e.Endpoint, e.Detail)
	case Interrupted:
		return fmt.Sprintf("%s stopped mid-response (%s); is the daemon restarting or overloaded?", e.Endpoint, e.Detail)
	case Timeout:
		return fmt.Sprintf("no answer from %s within %s", e.Endpoint, e.Timeout)
	case Unauthorized:
		return "wrong user name or password (HTTP 401)"
	case TLSFailure:
		return fmt.Sprintf("TLS: %s", e.Detail)
	default:
		return fmt.Sprintf("%s: %v", e.Endpoint, e.Err)
	}
}

func (e *TransportError) Unwrap() error { return e.Err }

// TransportOptions overrides timeouts. Zero values use the desktop defaults.
type TransportOptions struct {
	RequestTimeout time.Duration
	BatchTimeout   time.Duration
	HTTP           HTTPOptions
}

// Transport is safe to use concurrently. Requests to the same endpoint share
// an in-flight limit, including requests made through separate transports.
type Transport struct {
	endpoint Endpoint
	options  TransportOptions
	http     *httpTransport
}

func NewTransport(endpoint Endpoint, options TransportOptions) (*Transport, error) {
	if options.RequestTimeout < 0 || options.BatchTimeout < 0 {
		return nil, errors.New("RPC timeouts must be positive")
	}
	if options.RequestTimeout == 0 {
		options.RequestTimeout = DefaultTimeout
	}
	if options.BatchTimeout == 0 {
		options.BatchTimeout = DefaultBatchTimeout
	}
	t := &Transport{endpoint: endpoint, options: options}
	switch endpoint.scheme {
	case "unix", "scgi":
	case "http", "https":
		http, err := newHTTPTransport(endpoint, options.HTTP)
		if err != nil {
			return nil, err
		}
		t.http = http
	default:
		return nil, errors.New("invalid RPC endpoint")
	}
	return t, nil
}

func (t *Transport) Endpoint() Endpoint { return t.endpoint }

// RoundTrip sends an encoded RPC payload. Method also selects the deadline for
// bulk calls. Use system.multicall for a JSON-RPC batch.
func (t *Transport) RoundTrip(ctx context.Context, method string, body []byte, contentType string) ([]byte, error) {
	if len(body) > MaxBody {
		return nil, fmt.Errorf("RPC request exceeds the %d-byte limit", MaxBody)
	}
	if strings.ContainsRune(contentType, 0) {
		return nil, errors.New("invalid RPC content type")
	}
	timeout := t.options.RequestTimeout
	if strings.HasSuffix(method, "multicall") || strings.HasSuffix(method, "multicall2") ||
		method == "d.multicall.filtered" || method == "view.filter_all" {
		timeout = t.options.BatchTimeout
	}
	requestTimeout := timeout
	if deadline, ok := ctx.Deadline(); ok {
		timeout = min(timeout, max(0, time.Until(deadline).Round(time.Millisecond)))
	}
	ctx, cancel := context.WithTimeout(ctx, requestTimeout)
	defer cancel()

	release, err := acquire(ctx, t.endpoint.gateKey())
	if err != nil {
		return nil, t.classify(ctx, err, timeout)
	}
	defer release()

	var response []byte
	if t.http != nil {
		response, err = t.http.post(ctx, body, contentType)
	} else {
		response, err = t.scgi(ctx, body, contentType)
	}
	if err != nil {
		return nil, t.classify(ctx, err, timeout)
	}
	return response, nil
}

// CloseIdleConnections closes pooled HTTP connections. It leaves in-flight calls alone.
func (t *Transport) CloseIdleConnections() {
	if t.http != nil {
		t.http.client.CloseIdleConnections()
	}
}

func unexpectedStatus(endpoint Endpoint, status int) error {
	kind := NotRtorrent
	if status == 401 {
		kind = Unauthorized
	}
	return &TransportError{
		Kind: kind, Endpoint: endpoint, StatusCode: status, Detail: fmt.Sprintf("HTTP status %d", status),
	}
}

func (t *Transport) classify(ctx context.Context, err error, timeout time.Duration) error {
	switch {
	case errors.Is(ctx.Err(), context.Canceled):
		return ctx.Err()
	case errors.Is(ctx.Err(), context.DeadlineExceeded) || errors.Is(err, context.DeadlineExceeded):
		return &TransportError{Kind: Timeout, Endpoint: t.endpoint, Timeout: timeout, Err: context.DeadlineExceeded}
	}
	var ne net.Error
	if errors.As(err, &ne) && ne.Timeout() {
		return &TransportError{Kind: Timeout, Endpoint: t.endpoint, Timeout: timeout, Err: context.DeadlineExceeded}
	}
	var typed *TransportError
	if errors.As(err, &typed) {
		return err
	}
	kind := TransportIO
	switch {
	case t.endpoint.scheme == "unix" && errors.Is(err, fs.ErrNotExist):
		kind = SocketNotFound
	case errors.Is(err, fs.ErrPermission):
		kind = PermissionDenied
	case errors.Is(err, syscall.ECONNREFUSED):
		kind = ConnectionRefused
	}
	return &TransportError{Kind: kind, Endpoint: t.endpoint, Err: err}
}

type gate struct {
	slots chan struct{}
	users int // includes queued requests
}

var gates = struct {
	sync.Mutex
	entries map[string]*gate
}{entries: make(map[string]*gate)}

func acquire(ctx context.Context, key string) (func(), error) {
	gates.Lock()
	g := gates.entries[key]
	if g == nil {
		g = &gate{slots: make(chan struct{}, DefaultConcurrency)}
		gates.entries[key] = g
	}
	g.users++
	gates.Unlock()

	select {
	case g.slots <- struct{}{}:
		if ctx.Err() == nil {
			return func() {
				<-g.slots
				releaseGate(key, g)
			}, nil
		}
		<-g.slots
	case <-ctx.Done():
	}
	releaseGate(key, g)
	return nil, ctx.Err()
}

func releaseGate(key string, g *gate) {
	gates.Lock()
	defer gates.Unlock()
	g.users--
	if g.users == 0 {
		delete(gates.entries, key)
	}
}
