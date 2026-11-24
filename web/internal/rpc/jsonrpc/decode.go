package jsonrpc

import (
	"bytes"
	"encoding/json"
	"encoding/json/jsontext"
	"fmt"
	"io"

	"rstorrent/web/internal/rpc/wire"
)

func DecodeResponse(body []byte) (any, error) {
	var result any
	err := envelope(jsontext.NewDecoder(bytes.NewReader(body)), func(d *jsontext.Decoder) error {
		value, err := readValue(d, 0)
		result = value
		return err
	})
	return result, err
}

func DecodeRows(body []byte, yield wire.RowFunc) (int, error) {
	var count int
	err := envelope(jsontext.NewDecoder(bytes.NewReader(body)), func(d *jsontext.Decoder) error {
		if err := expect(d, '['); err != nil {
			return err
		}
		var row []wire.Cell
		for d.PeekKind() != ']' {
			if err := expect(d, '['); err != nil {
				return err
			}
			row = row[:0]
			for d.PeekKind() != ']' {
				token, err := d.ReadToken()
				if err != nil {
					return malformed("read cell: %v", err)
				}
				var cell wire.Cell
				switch token.Kind() {
				case '"':
					cell = wire.Text(token.String())
				case '0':
					value, err := token.Int()
					if err != nil {
						return malformed("expected an integer multicall cell")
					}
					cell = wire.Integer(value)
				case 't':
					cell = wire.Integer(1)
				case 'f', 'n':
					cell = wire.Integer(0)
				default:
					return malformed("unexpected multicall cell type")
				}
				row = append(row, cell)
			}
			if err := expect(d, ']'); err != nil {
				return err
			}
			if err := yield(row); err != nil {
				return err
			}
			count++
		}
		return expect(d, ']')
	})
	return count, err
}

// DecodeBatch orders results by their request IDs. Entries in rowSinks stream
// the corresponding result into a row consumer.
func DecodeBatch(body []byte, size int, rowSinks map[int]wire.RowFunc) ([]wire.Result, error) {
	d := jsontext.NewDecoder(bytes.NewReader(body))
	if d.PeekKind() == '{' {
		_, err := DecodeResponse(body)
		if err == nil {
			err = malformed("batch response is not an array")
		}
		return nil, err
	}
	if err := expect(d, '['); err != nil {
		return nil, err
	}
	results := make([]wire.Result, size)
	seen := make([]bool, size)
	count := 0
	for d.PeekKind() != ']' {
		raw, err := d.ReadValue()
		if err != nil {
			return nil, malformed("read batch item: %v", err)
		}
		var item struct {
			ID *int `json:"id"`
		}
		if json.Unmarshal(raw, &item) != nil || item.ID == nil || *item.ID < 0 || *item.ID >= size {
			return nil, malformed("batch response item has a missing or unknown id")
		}
		id := *item.ID
		if seen[id] {
			return nil, malformed("duplicate batch response id %d", id)
		}
		seen[id] = true
		count++

		var value any
		if rows := rowSinks[id]; rows != nil {
			_, err = DecodeRows(raw, rows)
		} else {
			value, err = DecodeResponse(raw)
		}
		if err != nil {
			if fault, ok := err.(*wire.Fault); ok {
				results[id].Fault = fault
				continue
			}
			return nil, err
		}
		results[id].Value = value
	}
	if err := expect(d, ']'); err != nil {
		return nil, err
	}
	if count != size {
		return nil, malformed("batch returned %d results for %d calls", count, size)
	}
	return results, finish(d)
}

func envelope(d *jsontext.Decoder, decode func(*jsontext.Decoder) error) error {
	if err := expect(d, '{'); err != nil {
		return err
	}
	var fault *wire.Fault
	result := false
	for d.PeekKind() != '}' {
		key, err := d.ReadToken()
		if err != nil {
			return malformed("read response member: %v", err)
		}
		switch key.String() {
		case "result":
			result = true
			if err := decode(d); err != nil {
				return err
			}
		case "error":
			value, err := d.ReadValue()
			if err != nil {
				return malformed("read fault: %v", err)
			}
			if bytes.Equal(value, []byte("null")) {
				continue
			}
			var item struct {
				Code    int64   `json:"code"`
				Message *string `json:"message"`
			}
			if err := json.Unmarshal(value, &item); err != nil {
				return malformed("invalid fault object")
			}
			msg := "unknown error"
			if item.Message != nil {
				msg = *item.Message
			}
			fault = &wire.Fault{Code: item.Code, Message: msg}
		default:
			if err := d.SkipValue(); err != nil {
				return malformed("read response member value: %v", err)
			}
		}
	}
	if err := expect(d, '}'); err != nil {
		return err
	}
	if err := finish(d); err != nil {
		return err
	}
	if fault != nil {
		return fault
	}
	if !result {
		return malformed("response has neither result nor error")
	}
	return nil
}

func readValue(d *jsontext.Decoder, depth int) (any, error) {
	if depth > maxDepth {
		return nil, malformed("value exceeds nesting limit")
	}
	token, err := d.ReadToken()
	if err != nil {
		return nil, malformed("read value: %v", err)
	}
	switch token.Kind() {
	case 'n':
		return int64(0), nil // mirrors rtorrent's default Object value
	case 't', 'f':
		return token.Bool(), nil
	case '"':
		return token.String(), nil
	case '0':
		if n, err := token.Int(); err == nil {
			return n, nil
		}
		f, err := token.Float()
		if err != nil {
			return nil, malformed("bad JSON-RPC number")
		}
		return f, nil
	case '[':
		values := []any{}
		for d.PeekKind() != ']' {
			value, err := readValue(d, depth+1)
			if err != nil {
				return nil, err
			}
			values = append(values, value)
		}
		return values, expect(d, ']')
	case '{':
		object := make(map[string]any)
		for d.PeekKind() != '}' {
			key, err := d.ReadToken()
			if err != nil {
				return nil, malformed("read object key: %v", err)
			}
			name := key.String()
			value, err := readValue(d, depth+1)
			if err != nil {
				return nil, err
			}
			object[name] = value
		}
		return object, expect(d, '}')
	}
	return nil, malformed("unexpected JSON-RPC value")
}

func expect(d *jsontext.Decoder, kind jsontext.Kind) error {
	token, err := d.ReadToken()
	if err != nil {
		return malformed("expected %q: %v", kind, err)
	}
	if token.Kind() != kind {
		return malformed("expected %q, got %q", kind, token.Kind())
	}
	return nil
}

func finish(d *jsontext.Decoder) error {
	if _, err := d.ReadToken(); err != io.EOF {
		return malformed("unexpected data after response")
	}
	return nil
}

func malformed(format string, args ...any) *wire.DecodeError {
	return &wire.DecodeError{Detail: "json: " + fmt.Sprintf(format, args...)}
}
