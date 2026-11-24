//go:build integration

package rpc

import (
	"errors"
	"os"
	"testing"

	"rstorrent/web/internal/rpc/wire"
	"rstorrent/web/internal/rpc/xmlrpc"
)

func integrationSCGI(t *testing.T) *Transport {
	t.Helper()
	address := os.Getenv("RSTORRENT_SCGI_URL")
	if address == "" {
		port := os.Getenv("RSTORRENT_SCGI_PORT")
		if port == "" {
			port = "15000"
		}
		address = "scgi://127.0.0.1:" + port
	}
	return testTransport(t, address, TransportOptions{})
}

func TestXMLRPCDockerMulticall(t *testing.T) {
	transport := integrationSCGI(t)
	call := func(method string, params ...any) []byte {
		t.Helper()
		body, err := xmlrpc.EncodeCall(method, params)
		if err != nil {
			t.Fatal(err)
		}
		response, err := transport.RoundTrip(t.Context(), method, body, xmlrpc.ContentType)
		if err != nil {
			t.Fatal(err)
		}
		return response
	}

	rowsCall := []any{"", "main", "d.hash=", "d.name="}
	want, err := xmlrpc.DecodeResponse(call("view.size", "", "main"))
	if err != nil {
		t.Fatal(err)
	}
	checkRow := func(row []wire.Cell) error {
		if len(row) != 2 {
			return errors.New("invalid row width")
		}
		hash, hashOK := row[0].String()
		name, nameOK := row[1].String()
		if !hashOK || len(hash) != 40 || !nameOK || name == "" {
			return errors.New("invalid fixture hash or name")
		}
		return nil
	}
	n, err := xmlrpc.DecodeRows(call("d.multicall2", rowsCall...), checkRow)
	if err != nil || int64(n) != want {
		t.Fatalf("decoded %d rows, want %v: %v", n, want, err)
	}

	requests := []any{
		wire.Struct{{Name: "methodName", Value: "d.multicall2"}, {Name: "params", Value: rowsCall}},
		wire.Struct{{Name: "methodName", Value: "system.client_version"}, {Name: "params", Value: []any{}}},
	}
	streamedRows := 0
	var results []wire.Result
	count, err := xmlrpc.DecodeBatch(call("system.multicall", requests), map[int]wire.RowFunc{
		0: func(row []wire.Cell) error {
			streamedRows++
			return checkRow(row)
		},
	}, func(item wire.Result) error {
		results = append(results, item)
		return nil
	})
	if err != nil || count != 2 || streamedRows != n || results[0].Value != nil || results[0].Fault != nil ||
		results[1].Value != "0.15.7" || results[1].Fault != nil {
		t.Fatalf("decoded %d results and %d nested rows: %+v, %v", count, streamedRows, results, err)
	}
	t.Logf("decoded %d rows in separate and embedded XML multicalls", n)
}

func TestConformanceDockerCodecs(t *testing.T) {
	transport := integrationSCGI(t)
	for _, tc := range []struct{ preference, protocol Protocol }{{Auto, JSON}, {XML, XML}} {
		t.Run(string(tc.preference), func(t *testing.T) {
			c, err := Connect(t.Context(), transport, tc.preference, nil)
			if err != nil {
				t.Fatal(err)
			}
			if metadata := c.Info(); metadata.Protocol != tc.protocol || metadata.Version != "0.15.7" || metadata.LibTorrent == "" {
				t.Fatalf("unexpected daemon info %+v", metadata)
			}
			count := 0
			results, err := c.Batch(t.Context(), []Call{
				{Method: "view.size", Params: []any{"", "main"}},
				{Method: "d.multicall2", Params: []any{"", "main", "d.hash="}},
			}, map[int]RowFunc{1: func(row []Cell) error {
				if len(row) != 1 {
					return errors.New("expected one column")
				}
				count++
				return nil
			}})
			if err != nil || len(results) != 2 || results[0].Fault != nil || results[0].Value != int64(count) || results[1].Fault != nil {
				t.Fatalf("unexpected daemon batch (%d rows): %+v, %v", count, results, err)
			}
		})
	}
}

func TestFieldsDocker(t *testing.T) {
	c, err := Connect(t.Context(), integrationSCGI(t), Auto, nil)
	if err != nil {
		t.Fatal(err)
	}
	request, err := DownloadMulticall("main", DownloadFields()...)
	if err != nil {
		t.Fatal(err)
	}
	var firstHash, previousLabel string
	n, err := c.ReadRows(t.Context(), request, func(row []Cell) error {
		if firstHash == "" {
			firstHash, _ = row[DownloadHash].String()
			previousLabel, _ = row[DownloadCustom1].String()
		}
		return nil
	})
	if err != nil || n == 0 {
		t.Fatalf("expected at least one download row from Docker fixtures; got %d rows: %v", n, err)
	}
	f, ferr := FileMulticall(firstHash, FileFields()...)
	p, perr := PeerMulticall(firstHash, PeerFields()...)
	tr, terr := TrackerMulticall(firstHash, TrackerFields()...)
	if ferr != nil || perr != nil || terr != nil {
		t.Fatalf("build detail multicalls: %v %v %v", ferr, perr, terr)
	}
	for _, call := range []RowRequest{f, p, tr} {
		if _, err := c.ReadRows(t.Context(), call, func([]Cell) error { return nil }); err != nil {
			t.Fatal(err)
		}
	}
	const label = "M11 integration test"
	changed := DownloadLabelSet(firstHash, label)
	if _, err := c.Call(t.Context(), changed.Method, changed.Params...); err != nil {
		t.Fatal(err)
	}
	defer func() {
		restore := DownloadLabelSet(firstHash, previousLabel)
		if _, err := c.Call(t.Context(), restore.Method, restore.Params...); err != nil {
			t.Error(err)
		}
	}()
	get, err := DownloadGet(firstHash, DownloadCustom1)
	if err != nil {
		t.Fatal(err)
	}
	if result, err := c.Call(t.Context(), get.Method, get.Params...); err != nil || result != label {
		t.Fatalf("label did not round trip: %v, %v", result, err)
	}
	t.Logf("validated all download columns for %d Docker fixture torrents", n)
}
