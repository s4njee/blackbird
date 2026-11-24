package jsonrpc

import (
	"errors"
	"reflect"
	"strings"
	"testing"

	"rstorrent/web/internal/rpc/wire"
)

func TestJSONEncodePositionalAndBinary(t *testing.T) {
	body, err := EncodeCall(0, "system.client_version", nil)
	if err != nil || !strings.Contains(string(body), `"params":[]`) {
		t.Fatalf("unexpected request: %q %v", body, err)
	}
	if _, err := EncodeCall(0, "demo", []any{map[string]any{"value": []byte{0, 255}}}); !errors.Is(err, ErrBinary) {
		t.Fatalf("expected binary parameter rejection, got %v", err)
	}
}

func TestJSONBatchUsesIDsAndStreamsRows(t *testing.T) {
	body := []byte(`[{"result":[["café",true,6]],"id":2},{"id":1,"error":{"code":-32601,"message":"missing"}},{"id":0,"result":1.25}]`)
	var captured []wire.Cell
	results, err := DecodeBatch(body, 3, map[int]wire.RowFunc{
		2: func(row []wire.Cell) error {
			captured = append(captured, row...)
			return nil
		},
	})
	if err != nil || len(results) != 3 || results[0].Value != 1.25 || results[1].Fault == nil ||
		results[1].Fault.Code != -32601 || results[2].Value != nil ||
		!reflect.DeepEqual(captured, []wire.Cell{wire.Text("café"), wire.Integer(1), wire.Integer(6)}) {
		t.Fatalf("unexpected batch: %+v, rows %v, err %v", results, captured, err)
	}
	for _, bad := range []string{
		`[{"id":2,"result":"unknown id"}]`,
		`[{"id":0,"result":0},{"id":0,"result":1}]`,
		`[{"id":0,"result":0}]`,
	} {
		if _, err := DecodeBatch([]byte(bad), 2, nil); err == nil {
			t.Errorf("accepted invalid batch: %s", bad)
		}
	}
}
