package rpc

import (
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"blackbird/web/internal/rpc/jsonrpc"
	"blackbird/web/internal/rpc/wire"
	"blackbird/web/internal/rpc/xmlrpc"
)

func TestConformanceRecordedFixtures(t *testing.T) {
	dir := filepath.Join("..", "..", "..", "crates", "rtorrent-rpc", "tests", "fixtures")
	xmlFiles, err := filepath.Glob(filepath.Join(dir, "*.xml"))
	if err != nil || len(xmlFiles) == 0 {
		t.Fatalf("missing recorded XML fixtures: %v", err)
	}
	jsonFiles, err := filepath.Glob(filepath.Join(dir, "*.json"))
	if err != nil || len(xmlFiles) != len(jsonFiles) {
		t.Fatalf("missing JSON peers for recorded fixtures: %v", err)
	}
	for _, file := range xmlFiles {
		base := strings.TrimSuffix(filepath.Base(file), ".xml")
		t.Run(base, func(t *testing.T) {
			xml := readRecording(t, file)
			json := readRecording(t, filepath.Join(dir, base+".json"))
			switch base {
			case "client_version":
				checkSameValue(t, xml, json, "0.15.7")
			case "dht_statistics":
				checkSameValue(t, xml, json, map[string]any{"active": int64(0), "dht": "disable", "throttle": ""})
			case "fault_no_method":
				checkFault(t, xml, json, -506, -32601, "no.such.method")
			case "fault_unknown_hash":
				checkFault(t, xml, json, -500, -32602, "info-hash not found")
			case "multicall_mixed":
				checkMixedBatch(t, xml, json)
			case "d_multicall2_all", "f_multicall_all", "p_multicall_all", "t_multicall_all":
				checkRows(t, base, xml, json)
			default:
				t.Fatalf("no conformance expectation for %s", base)
			}
		})
	}
}

func readRecording(t *testing.T, path string) []byte {
	t.Helper()
	body, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return body
}

func checkSameValue(t *testing.T, xml, json []byte, want any) {
	t.Helper()
	x, err := xmlrpc.DecodeResponse(xml)
	if err != nil {
		t.Fatal(err)
	}
	j, err := jsonrpc.DecodeResponse(json)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(x, want) || !reflect.DeepEqual(j, want) {
		t.Fatalf("got XML %v and JSON %v; want %v", x, j, want)
	}
}

func checkFault(t *testing.T, xml, json []byte, xCode, jCode int64, text string) {
	t.Helper()
	_, xerr := xmlrpc.DecodeResponse(xml)
	_, jerr := jsonrpc.DecodeResponse(json)
	var xf, jf *Fault
	if !errors.As(xerr, &xf) || !errors.As(jerr, &jf) || xf.Code != xCode || jf.Code != jCode ||
		!strings.Contains(xf.Message, text) || !strings.Contains(jf.Message, text) {
		t.Fatalf("unexpected errors XML %v and JSON %v", xerr, jerr)
	}
}

func checkMixedBatch(t *testing.T, xml, json []byte) {
	t.Helper()
	var x []Result
	if _, err := xmlrpc.DecodeBatch(xml, nil, func(r Result) error {
		x = append(x, r)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	j, err := jsonrpc.DecodeBatch(json, 3, nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(x) != len(j) || x[0].Value != "0.15.7" || j[0].Value != x[0].Value || x[0].Fault != nil || j[0].Fault != nil ||
		x[1].Fault == nil || j[1].Fault == nil || x[1].Fault.Code != -500 || j[1].Fault.Code != -32602 ||
		x[2].Fault == nil || j[2].Fault == nil || x[2].Fault.Code != -506 || j[2].Fault.Code != -32601 {
		t.Fatalf("unexpected results XML %+v and JSON %+v", x, j)
	}
}

func checkRows(t *testing.T, base string, xml, json []byte) {
	t.Helper()
	var boundaries [][][]Cell
	for _, codec := range []struct {
		body   []byte
		scalar func([]byte) (any, error)
		rows   func([]byte, RowFunc) (int, error)
	}{
		{xml, xmlrpc.DecodeResponse, xmlrpc.DecodeRows},
		{json, jsonrpc.DecodeResponse, jsonrpc.DecodeRows},
	} {
		tree, err := codec.scalar(codec.body)
		if err != nil {
			t.Fatal(err)
		}
		array, ok := tree.([]any)
		if !ok {
			t.Fatal("expected recorded response to be an array")
		}
		var received [][]Cell
		n, err := codec.rows(codec.body, func(row []Cell) error {
			received = append(received, append([]Cell{}, row...))
			return nil
		})
		if err != nil || n != len(array) {
			t.Fatalf("received %d rows; want %d: %v", n, len(array), err)
		}
		for i, entry := range array {
			fields, ok := entry.([]any)
			if !ok || len(fields) != len(received[i]) {
				t.Fatalf("recorded row %d has wrong width", i)
			}
			for j, field := range fields {
				var cell Cell
				switch value := field.(type) {
				case string:
					cell = wire.Text(value)
				case int64:
					cell = wire.Integer(value)
				case bool:
					valueInt := int64(0)
					if value {
						valueInt = 1
					}
					cell = wire.Integer(valueInt)
				default:
					t.Fatalf("unexpected recorded cell type %T", value)
				}
				if cell != received[i][j] {
					t.Fatalf("row %d, field %d disagrees with tree", i, j)
				}
			}
		}
		boundaries = append(boundaries, received)
	}
	x, j := boundaries[0], boundaries[1]
	if len(x) != len(j) {
		t.Fatal("recording row counts differ")
	}
	if base == "d_multicall2_all" {
		for i, row := range x {
			// The recordings were made a moment apart. Compare stable fields.
			for _, col := range []int{0, 1, 2, 21} {
				if row[col] != j[i][col] {
					t.Fatalf("stable field differs in row %d column %d", i, col)
				}
			}
		}
	}
}
