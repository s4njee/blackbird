// Package jsonrpc implements the daemon's positional JSON-RPC 2.0 protocol.
package jsonrpc

import (
	"encoding/json"
	"errors"
	"fmt"

	"rstorrent/web/internal/rpc/wire"
)

const ContentType = "application/json"
const maxDepth = 128

var ErrBinary = errors.New("binary parameters require XML-RPC")

type request struct {
	Version string `json:"jsonrpc"`
	ID      int    `json:"id"`
	Method  string `json:"method"`
	Params  []any  `json:"params"`
}

func EncodeCall(id int, method string, args []any) ([]byte, error) {
	call, err := newRequest(id, wire.Call{Method: method, Params: args})
	if err != nil {
		return nil, err
	}
	return json.Marshal(call)
}

func EncodeBatch(calls []wire.Call) ([]byte, error) {
	batch := make([]request, len(calls))
	for id, call := range calls {
		encoded, err := newRequest(id, call)
		if err != nil {
			return nil, err
		}
		batch[id] = encoded
	}
	return json.Marshal(batch)
}

func newRequest(id int, call wire.Call) (request, error) {
	args := make([]any, len(call.Params))
	for i, value := range call.Params {
		param, err := normalizeParam(value, 0)
		if err != nil {
			return request{}, err
		}
		args[i] = param
	}
	return request{Version: "2.0", ID: id, Method: call.Method, Params: args}, nil
}

func normalizeParam(value any, depth int) (any, error) {
	if depth > maxDepth {
		return nil, errors.New("cannot encode JSON-RPC value: exceeded nesting limit")
	}
	switch value := value.(type) {
	case []byte:
		return nil, ErrBinary
	case []any:
		array := make([]any, len(value))
		for i, element := range value {
			v, err := normalizeParam(element, depth+1)
			if err != nil {
				return nil, err
			}
			array[i] = v
		}
		return array, nil
	case wire.Struct:
		object := make(map[string]any, len(value))
		for _, field := range value {
			v, err := normalizeParam(field.Value, depth+1)
			if err != nil {
				return nil, err
			}
			object[field.Name] = v
		}
		return object, nil
	case map[string]any:
		object := make(map[string]any, len(value))
		for field, element := range value {
			v, err := normalizeParam(element, depth+1)
			if err != nil {
				return nil, err
			}
			object[field] = v
		}
		return object, nil
	case string, bool, int, int32, int64, uint32, uint64, float64, nil:
		return value, nil
	default:
		return nil, fmt.Errorf("cannot encode JSON-RPC value of type %T", value)
	}
}
