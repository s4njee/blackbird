package rpc

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"

	"rstorrent/web/internal/rpc/jsonrpc"
	"rstorrent/web/internal/rpc/wire"
	"rstorrent/web/internal/rpc/xmlrpc"
)

type Protocol string

const (
	Auto Protocol = "auto"
	XML  Protocol = "xml"
	JSON Protocol = "json"
)

func ParseProtocol(value string) (Protocol, error) {
	switch p := Protocol(value); p {
	case "", Auto:
		return Auto, nil
	case XML, JSON:
		return p, nil
	default:
		return "", errors.New("RPC protocol must be auto, xml, or json")
	}
}

// DaemonInfo is connection metadata available after negotiation.
type DaemonInfo struct {
	Version    string   `json:"version"`
	LibTorrent string   `json:"libtorrent"`
	Protocol   Protocol `json:"rpc"`
}

type Call = wire.Call
type Result = wire.Result
type Cell = wire.Cell
type RowFunc = wire.RowFunc

// Client is a negotiated RPC connection and can be used by concurrent callers.
type Client struct {
	transport *Transport
	info      DaemonInfo
}

// Connect negotiates a codec and reads daemon metadata. A connection or
// authentication failure aborts probing because it applies to both protocols.
func Connect(ctx context.Context, transport *Transport, preference Protocol, logger *slog.Logger) (*Client, error) {
	protocol, err := ParseProtocol(string(preference))
	if err != nil {
		return nil, err
	}
	if transport == nil {
		return nil, errors.New("RPC transport is required")
	}
	preferred := protocol
	if protocol == Auto {
		preferred = JSON
	}
	c := &Client{transport: transport, info: DaemonInfo{Protocol: preferred}}
	version, err := c.version(ctx, "system.client_version")
	if err != nil && protocol == Auto && canRetryXML(err) {
		c.info.Protocol = XML
		version, err = c.version(ctx, "system.client_version")
	}
	if err != nil {
		return nil, err
	}
	c.info.Version = version
	c.info.LibTorrent, err = c.version(ctx, "system.library_version")
	if err != nil {
		return nil, err
	}
	if logger == nil {
		logger = slog.Default()
	}
	logger.Info("connected to rtorrent", "endpoint", c.Endpoint().String(), "version", c.info.Version,
		"libtorrent", c.info.LibTorrent, "rpc", c.info.Protocol)
	return c, nil
}

func canRetryXML(err error) bool {
	var decode *wire.DecodeError
	var fault *Fault
	var transport *TransportError
	return errors.As(err, &decode) || errors.As(err, &fault) ||
		(errors.As(err, &transport) && transport.Kind == NotRtorrent)
}

func (c *Client) version(ctx context.Context, method string) (string, error) {
	value, err := c.Call(ctx, method)
	if err != nil {
		return "", err
	}
	version, ok := value.(string)
	if !ok || strings.TrimSpace(version) == "" {
		return "", &wire.DecodeError{Detail: method + " returned no version"}
	}
	return version, nil
}

func (c *Client) Info() DaemonInfo      { return c.info }
func (c *Client) Endpoint() Endpoint    { return c.transport.Endpoint() }
func (c *Client) CloseIdleConnections() { c.transport.CloseIdleConnections() }

// Call returns a scalar, array or struct. Commands with a target take it as
// their first positional argument. Use an empty string for a global target.
func (c *Client) Call(ctx context.Context, method string, params ...any) (any, error) {
	body, protocol, err := c.roundTrip(ctx, method, params)
	if err != nil {
		return nil, err
	}
	if protocol == XML {
		return xmlrpc.DecodeResponse(body)
	}
	return jsonrpc.DecodeResponse(body)
}

// CallRows decodes a multicall directly into a row consumer.
func (c *Client) CallRows(ctx context.Context, call Call, yield RowFunc) (int, error) {
	body, protocol, err := c.roundTrip(ctx, call.Method, call.Params)
	if err != nil {
		return 0, err
	}
	if protocol == XML {
		return xmlrpc.DecodeRows(body, yield)
	}
	return jsonrpc.DecodeRows(body, yield)
}

func (c *Client) roundTrip(ctx context.Context, method string, params []any) ([]byte, Protocol, error) {
	protocol := c.info.Protocol
	if protocol == JSON && !xmlOnly(method) {
		request, err := jsonrpc.EncodeCall(0, method, params)
		if err == nil {
			body, err := c.transport.RoundTrip(ctx, method, request, jsonrpc.ContentType)
			return body, JSON, err
		}
		if !errors.Is(err, jsonrpc.ErrBinary) {
			return nil, JSON, err
		}
	}
	request, err := xmlrpc.EncodeCall(method, params)
	if err != nil {
		return nil, XML, err
	}
	body, err := c.transport.RoundTrip(ctx, method, request, xmlrpc.ContentType)
	return body, XML, err
}

func xmlOnly(method string) bool { return strings.HasPrefix(method, "load.raw") }

// Batch sends a JSON batch or XML system.multicall. Row sinks replace the
// corresponding success values with streamed rows. Per-call faults are kept
// in the result and preserve request order.
func (c *Client) Batch(ctx context.Context, calls []Call, rowSinks map[int]RowFunc) ([]Result, error) {
	if len(calls) == 0 {
		return []Result{}, nil
	}
	for index := range rowSinks {
		if index < 0 || index >= len(calls) {
			return nil, fmt.Errorf("row sink index %d outside RPC batch", index)
		}
	}
	if c.info.Protocol == JSON && !slices.ContainsFunc(calls, func(call Call) bool { return xmlOnly(call.Method) }) {
		request, err := jsonrpc.EncodeBatch(calls)
		if err == nil {
			body, err := c.transport.RoundTrip(ctx, "system.multicall", request, jsonrpc.ContentType)
			if err != nil {
				return nil, err
			}
			return jsonrpc.DecodeBatch(body, len(calls), rowSinks)
		}
		if !errors.Is(err, jsonrpc.ErrBinary) {
			return nil, err
		}
	}

	return c.systemBatch(ctx, calls, rowSinks)
}

// SystemBatch sends one XML system.multicall, retaining each member's result.
// rtorrent's JSON protocol has no system.multicall method.
func (c *Client) SystemBatch(ctx context.Context, calls []Call) ([]Result, error) {
	if len(calls) == 0 {
		return []Result{}, nil
	}
	return c.systemBatch(ctx, calls, nil)
}

func (c *Client) systemBatch(ctx context.Context, calls []Call, rowSinks map[int]RowFunc) ([]Result, error) {
	batch := SystemMulticall(calls)
	request, err := xmlrpc.EncodeCall(batch.Method, batch.Params)
	if err != nil {
		return nil, err
	}
	body, err := c.transport.RoundTrip(ctx, "system.multicall", request, xmlrpc.ContentType)
	if err != nil {
		return nil, err
	}
	results := make([]Result, 0, len(calls))
	n, err := xmlrpc.DecodeBatch(body, rowSinks, func(result Result) error {
		results = append(results, result)
		return nil
	})
	if err != nil {
		return nil, err
	}
	if n != len(calls) {
		return nil, &wire.DecodeError{Detail: fmt.Sprintf("system.multicall returned %d results for %d calls", n, len(calls))}
	}
	return results, nil
}
