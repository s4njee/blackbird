// Package torrentfile reads .torrent files and magnet links: bencode,
// info hashes, file lists and libtorrent fast-resume data.
package torrentfile

import (
	"bytes"
	"errors"
	"fmt"
	"slices"
	"strconv"
)

// Value is a decoded bencode value: int64, []byte, []Value or Dict.
type Value any

// Dict keeps keys in file order and the raw bytes of each value, so the
// info dictionary can be hashed exactly as it was written.
type Dict struct {
	Keys   []string
	Values []Value
	Raw    [][]byte
}

func (d Dict) Get(key string) (Value, []byte, bool) {
	for i, k := range d.Keys {
		if k == key {
			return d.Values[i], d.Raw[i], true
		}
	}
	return nil, nil, false
}

const maxDepth = 64

// Decode parses one bencoded value that must fill data exactly.
func Decode(data []byte) (Value, error) {
	d := decoder{data: data}
	value, err := d.value(0)
	if err != nil {
		return nil, err
	}
	if d.pos != len(data) {
		return nil, fmt.Errorf("bencode: %d bytes after the value", len(data)-d.pos)
	}
	return value, nil
}

type decoder struct {
	data []byte
	pos  int
}

func (d *decoder) errorf(format string, args ...any) error {
	return fmt.Errorf("bencode at byte %d: "+format, append([]any{d.pos}, args...)...)
}

func (d *decoder) value(depth int) (Value, error) {
	if depth > maxDepth {
		return nil, d.errorf("nested too deeply")
	}
	if d.pos >= len(d.data) {
		return nil, d.errorf("unexpected end")
	}
	switch c := d.data[d.pos]; {
	case c == 'i':
		end := bytes.IndexByte(d.data[d.pos:], 'e')
		if end < 0 {
			return nil, d.errorf("unterminated integer")
		}
		digits := string(d.data[d.pos+1 : d.pos+end])
		if digits == "" || digits == "-0" || len(digits) > 1 && (digits[0] == '0' || digits[:2] == "-0") {
			return nil, d.errorf("malformed integer %q", digits)
		}
		n, err := strconv.ParseInt(digits, 10, 64)
		if err != nil {
			return nil, d.errorf("malformed integer %q", digits)
		}
		d.pos += end + 1
		return n, nil
	case c >= '0' && c <= '9':
		return d.bytes()
	case c == 'l':
		d.pos++
		list := []Value{}
		for {
			if d.pos >= len(d.data) {
				return nil, d.errorf("unterminated list")
			}
			if d.data[d.pos] == 'e' {
				d.pos++
				return list, nil
			}
			item, err := d.value(depth + 1)
			if err != nil {
				return nil, err
			}
			list = append(list, item)
		}
	case c == 'd':
		d.pos++
		var dict Dict
		for {
			if d.pos >= len(d.data) {
				return nil, d.errorf("unterminated dictionary")
			}
			if d.data[d.pos] == 'e' {
				d.pos++
				return dict, nil
			}
			key, err := d.bytes()
			if err != nil {
				return nil, err
			}
			start := d.pos
			item, err := d.value(depth + 1)
			if err != nil {
				return nil, err
			}
			dict.Keys = append(dict.Keys, string(key))
			dict.Values = append(dict.Values, item)
			dict.Raw = append(dict.Raw, d.data[start:d.pos])
		}
	default:
		return nil, d.errorf("unexpected byte %q", c)
	}
}

func (d *decoder) bytes() ([]byte, error) {
	colon := bytes.IndexByte(d.data[d.pos:], ':')
	if colon < 1 || colon > 10 {
		return nil, d.errorf("malformed string length")
	}
	n, err := strconv.Atoi(string(d.data[d.pos : d.pos+colon]))
	if err != nil || n < 0 || d.pos+colon+1+n > len(d.data) {
		return nil, d.errorf("string runs past the end")
	}
	start := d.pos + colon + 1
	d.pos = start + n
	return d.data[start:d.pos], nil
}

// Encode writes a value. Dictionary keys are sorted, as bencode requires.
func Encode(value Value) ([]byte, error) {
	var b bytes.Buffer
	if err := encode(&b, value); err != nil {
		return nil, err
	}
	return b.Bytes(), nil
}

func encode(b *bytes.Buffer, value Value) error {
	switch v := value.(type) {
	case int64:
		fmt.Fprintf(b, "i%de", v)
	case int:
		fmt.Fprintf(b, "i%de", v)
	case []byte:
		fmt.Fprintf(b, "%d:", len(v))
		b.Write(v)
	case string:
		fmt.Fprintf(b, "%d:%s", len(v), v)
	case []Value:
		b.WriteByte('l')
		for _, item := range v {
			if err := encode(b, item); err != nil {
				return err
			}
		}
		b.WriteByte('e')
	case Dict:
		order := make([]int, len(v.Keys))
		for i := range order {
			order[i] = i
		}
		slices.SortStableFunc(order, func(a, c int) int { return bytes.Compare([]byte(v.Keys[a]), []byte(v.Keys[c])) })
		b.WriteByte('d')
		for _, i := range order {
			fmt.Fprintf(b, "%d:%s", len(v.Keys[i]), v.Keys[i])
			if v.Raw != nil && v.Raw[i] != nil {
				b.Write(v.Raw[i]) // unchanged values keep their exact bytes
			} else if err := encode(b, v.Values[i]); err != nil {
				return err
			}
		}
		b.WriteByte('e')
	default:
		return errors.New("bencode: unsupported value")
	}
	return nil
}
