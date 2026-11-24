//go:build integration

package rpc

import (
	"errors"
	"os"
	"testing"

	"rstorrent/web/internal/rpc/wire"
	"rstorrent/web/internal/rpc/xmlrpc"
)

func TestXMLRPCDockerMulticall(t *testing.T) {
	address := os.Getenv("RSTORRENT_SCGI_URL")
	if address == "" {
		port := os.Getenv("RSTORRENT_SCGI_PORT")
		if port == "" {
			port = "15000"
		}
		address = "scgi://127.0.0.1:" + port
	}
	transport := testTransport(t, address, TransportOptions{})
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
