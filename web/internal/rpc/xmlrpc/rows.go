package xmlrpc

import (
	"bytes"
	"encoding/xml"
	"io"
	"strconv"
	"strings"
	"unicode/utf8"

	"blackbird/web/internal/rpc/wire"
)

const (
	rowsOpen  = "<methodResponse><params><param><value><array><data>"
	rowsClose = "</data></array></value></param></params></methodResponse>"
	rowOpen   = "<value><array><data>"
	rowClose  = "</data></array></value>"
)

// DecodeRows streams multicall scalars to yield one row at a time. The compact
// rtorrent format takes the fast path. The token decoder handles general XML.
func DecodeRows(body []byte, yield wire.RowFunc) (int, error) {
	compact := bytes.TrimSpace(body)
	compact = bytes.TrimPrefix(compact, []byte(declaration))
	rest, ok := bytes.CutPrefix(compact, []byte(rowsOpen))
	if !ok {
		return decodeRowsXML(bytes.NewReader(body), yield)
	}

	count := 0
	row := make([]wire.Cell, 0, 32)
	for bytes.HasPrefix(rest, []byte(rowOpen)) {
		next, cells, ok := compactRow(rest[len(rowOpen):], row[:0])
		if !ok {
			break
		}
		if err := yield(cells); err != nil {
			return count, err
		}
		count++
		rest, row = next, cells
	}
	if bytes.Equal(bytes.TrimRight(rest, " \t\r\n"), []byte(rowsClose)) {
		return count, nil
	}
	// Restart at the first unconsumed row without delivering previous rows
	// twice. The synthetic prefix restores the token decoder's element stack.
	remaining, err := decodeRowsXML(io.MultiReader(strings.NewReader(rowsOpen), bytes.NewReader(rest)), yield)
	return count + remaining, err
}

func compactRow(rest []byte, row []wire.Cell) ([]byte, []wire.Cell, bool) {
	for {
		if next, ok := bytes.CutPrefix(rest, []byte(rowClose)); ok {
			return next, row, true
		}
		if next, ok := bytes.CutPrefix(rest, []byte("<value/>")); ok {
			row, rest = append(row, wire.Text("")), next
			continue
		}
		value, ok := bytes.CutPrefix(rest, []byte("<value>"))
		if !ok {
			return nil, nil, false
		}
		cell, next, ok := compactCell(value)
		if !ok {
			return nil, nil, false
		}
		row, rest = append(row, cell), next
	}
}

func compactCell(raw []byte) (wire.Cell, []byte, bool) {
	if next, ok := bytes.CutPrefix(raw, []byte("<string/></value>")); ok {
		return wire.Text(""), next, true
	}
	if len(raw) == 0 {
		return wire.Cell{}, nil, false
	}
	start, tag := 0, ""
	if raw[0] == '<' && !bytes.HasPrefix(raw, []byte("</value>")) {
		end := bytes.IndexByte(raw, '>')
		if end < 2 {
			return wire.Cell{}, nil, false
		}
		tag, start = string(raw[1:end]), end+1
	}
	textEnd := bytes.IndexByte(raw[start:], '<')
	if textEnd < 0 {
		return wire.Cell{}, nil, false
	}
	textEnd += start
	end := textEnd
	if tag != "" {
		close := "</" + tag + ">"
		if !bytes.HasPrefix(raw[end:], []byte(close)) {
			return wire.Cell{}, nil, false
		}
		end += len(close)
	}
	next, ok := bytes.CutPrefix(raw[end:], []byte("</value>"))
	if !ok {
		return wire.Cell{}, nil, false
	}
	text := raw[start:textEnd]
	switch tag {
	case "i8", "i4", "int", "ex:i8":
		if n, err := strconv.ParseInt(string(bytes.TrimSpace(text)), 10, 64); err == nil {
			return wire.Integer(n), next, true
		}
	case "boolean":
		switch string(bytes.TrimSpace(text)) {
		case "0":
			return wire.Integer(0), next, true
		case "1":
			return wire.Integer(1), next, true
		}
	case "string", "":
		if compactText(text) {
			return wire.Text(string(text)), next, true
		}
		var value string
		if tag == "string" && xml.Unmarshal(raw[:end], &value) == nil {
			return wire.Text(value), next, true
		}
	}
	return wire.Cell{}, nil, false
}

func compactText(text []byte) bool {
	if bytes.Contains(text, []byte("]]>")) {
		return false
	}
	for len(text) != 0 {
		c := text[0]
		if c < utf8.RuneSelf {
			if c == '&' || (c < ' ' && c != '\n' && c != '\t') {
				return false
			}
			text = text[1:]
			continue
		}
		r, size := utf8.DecodeRune(text)
		if size == 1 || r == '\ufffe' || r == '\uffff' {
			return false
		}
		text = text[size:]
	}
	return true
}

func decodeRowsXML(input io.Reader, yield wire.RowFunc) (int, error) {
	p := newParser(input)
	count := 0
	err := p.response(func() error {
		if err := p.start("value"); err != nil {
			return err
		}
		if err := p.start("array"); err != nil {
			return err
		}
		var err error
		count, err = p.rows(yield)
		if err != nil {
			return err
		}
		return p.end("value")
	})
	return count, err
}

func (p *parser) rows(yield wire.RowFunc) (int, error) {
	count := 0
	var row []wire.Cell
	err := p.array(func() error {
		if err := p.start("array"); err != nil {
			return err
		}
		row = row[:0]
		err := p.array(func() error {
			value, err := p.readValue(0, true)
			if err != nil {
				return err
			}
			switch v := value.(type) {
			case string:
				row = append(row, wire.Text(v))
			case int64:
				row = append(row, wire.Integer(v))
			case bool:
				n := int64(0)
				if v {
					n = 1
				}
				row = append(row, wire.Integer(n))
			default:
				return malformed("unsupported multicall cell")
			}
			return nil
		})
		if err != nil {
			return err
		}
		if err := p.end("value"); err != nil {
			return err
		}
		if err := yield(row); err != nil {
			return err
		}
		count++
		return nil
	})
	return count, err
}
