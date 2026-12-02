package api

import (
	"context"
	"errors"
	"log/slog"
	"sync"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/rpc"
)

// errNoDaemon is returned by daemon calls when config has no [daemon] url.
var errNoDaemon = errors.New("no rtorrent daemon is configured; set [daemon] url")

// daemon owns the engine and a separate RPC client for REST requests. Both
// share one transport, so its concurrency limit protects rtorrent from
// polling and requests together.
type daemon struct {
	engine    *engine.Engine
	transport *rpc.Transport
	protocol  rpc.Protocol
	log       *slog.Logger

	mu     sync.Mutex
	client *rpc.Client
}

// Client returns a negotiated RPC client, connecting on first use.
func (d *daemon) Client(ctx context.Context) (*rpc.Client, error) {
	if d == nil || d.transport == nil {
		return nil, errNoDaemon
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.client != nil {
		return d.client, nil
	}
	client, err := rpc.Connect(ctx, d.transport, d.protocol, d.log)
	if err != nil {
		return nil, err
	}
	d.client = client
	return client, nil
}

// check forgets the client after a transport failure so the next call
// reconnects, and passes err through.
func (d *daemon) check(err error) error {
	var transport *rpc.TransportError
	if d != nil && errors.As(err, &transport) {
		d.mu.Lock()
		if d.client != nil {
			d.client.CloseIdleConnections()
		}
		d.client = nil
		d.mu.Unlock()
	}
	return err
}

// nullSource stands in for the engine when no daemon is configured, so the
// console still loads and shows rtorrent as disconnected.
type nullSource struct{}

func (nullSource) Epoch() string { return "none" }
func (nullSource) Snapshot() engine.Snapshot {
	return engine.Snapshot{Epoch: "none", Connection: engine.ConnectionState{Phase: engine.Disconnected, Error: errNoDaemon.Error()}}
}
func (nullSource) Rows([]engine.ID) []engine.Torrent      { return nil }
func (nullSource) Torrent(string) (engine.Torrent, bool)  { return engine.Torrent{}, false }
func (nullSource) RateHistory(string) []engine.RateSample { return nil }
func (nullSource) SetInterest(string, engine.Interest)    {}
func (nullSource) RemoveBrowser(string)                   {}
