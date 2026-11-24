package xmlrpc

import (
	"bytes"
	"encoding/base64"
	"encoding/xml"
	"fmt"
	"io"
	"math"
	"strconv"
	"strings"

	"rstorrent/web/internal/rpc/wire"
)

// DecodeResponse reads a scalar or structured response. A daemon fault is
// returned as *rpc.Fault through the shared wire type.
func DecodeResponse(body []byte) (any, error) {
	p := newParser(bytes.NewReader(body))
	var value any
	err := p.response(func() error {
		if err := p.start("value"); err != nil {
			return err
		}
		var err error
		value, err = p.value(0)
		return err
	})
	return value, err
}

// DecodeBatch reads one system.multicall item at a time. Entries in rowSinks
// stream that call's row array instead of returning a tree as its Value.
func DecodeBatch(body []byte, rowSinks map[int]wire.RowFunc, yield func(wire.Result) error) (int, error) {
	p := newParser(bytes.NewReader(body))
	var count int
	err := p.response(func() error {
		if err := p.start("value"); err != nil {
			return err
		}
		if err := p.start("array"); err != nil {
			return err
		}
		if err := p.array(func() error {
			result, err := p.batchItem(rowSinks[count])
			if err != nil {
				return err
			}
			if err := yield(result); err != nil {
				return err
			}
			count++
			return nil
		}); err != nil {
			return err
		}
		return p.end("value")
	})
	return count, err
}

func (p *parser) batchItem(rows wire.RowFunc) (wire.Result, error) {
	var result wire.Result
	token, err := p.structural()
	if err != nil {
		return result, malformed("unterminated multicall item")
	}
	tag, _ := token.(xml.StartElement)
	switch tag.Name.Local {
	case "struct":
		fields, err := p.object(0)
		if err != nil {
			return result, err
		}
		result.Fault = readFault(fields)
	case "array":
		seen := false
		err := p.array(func() error {
			if seen {
				return malformed("expected one value in a multicall success")
			}
			seen = true
			if rows != nil {
				if err := p.start("array"); err != nil {
					return err
				}
				if _, err := p.rows(rows); err != nil {
					return err
				}
				return p.end("value")
			}
			var err error
			result.Value, err = p.value(0)
			return err
		})
		if err != nil {
			return result, err
		}
		if !seen {
			return result, malformed("empty multicall success")
		}
	default:
		return result, malformed("expected an array or a fault struct in a multicall item")
	}
	return result, p.end("value")
}

type parser struct{ xml *xml.Decoder }

func newParser(r io.Reader) *parser { return &parser{xml: xml.NewDecoder(r)} }

func malformed(format string, args ...any) *wire.DecodeError {
	return &wire.DecodeError{Detail: "xml: " + fmt.Sprintf(format, args...)}
}

func (p *parser) token() (xml.Token, error) {
	tag, err := p.xml.Token()
	if err == io.EOF {
		return nil, err
	}
	if err != nil {
		return nil, malformed("%v", err)
	}
	if _, ok := tag.(xml.Directive); ok {
		return nil, malformed("XML directives are unsupported")
	}
	return tag, nil
}

func (p *parser) structural() (xml.Token, error) {
	for {
		tag, err := p.token()
		if err != nil {
			return nil, err
		}
		switch t := tag.(type) {
		case xml.StartElement, xml.EndElement:
			return tag, nil
		case xml.CharData:
			if len(bytes.Trim(t, " \t\r\n")) != 0 {
				return nil, malformed("unexpected XML text")
			}
		}
	}
}

func (p *parser) expect(name string, start bool) error {
	token, err := p.structural()
	if err != nil && err != io.EOF {
		return err
	}
	switch tag := token.(type) {
	case xml.StartElement:
		if start && tag.Name.Local == name {
			return nil
		}
	case xml.EndElement:
		if !start && tag.Name.Local == name {
			return nil
		}
	}
	if start {
		return malformed("expected <%s>", name)
	}
	return malformed("expected </%s>", name)
}

func (p *parser) start(name string) error { return p.expect(name, true) }
func (p *parser) end(name string) error   { return p.expect(name, false) }

func (p *parser) response(success func() error) error {
	if err := p.start("methodResponse"); err != nil {
		return err
	}
	next, err := p.structural()
	if err != nil {
		return malformed("expected <params> or <fault> in method response")
	}
	tag, _ := next.(xml.StartElement)
	switch tag.Name.Local {
	case "fault":
		if err := p.start("value"); err != nil {
			return err
		}
		value, err := p.value(0)
		if err != nil {
			return err
		}
		if err := p.end("fault"); err != nil {
			return err
		}
		if err := p.finish(); err != nil {
			return err
		}
		fields, _ := value.(map[string]any)
		return readFault(fields)
	case "params":
		if err := p.start("param"); err != nil {
			return err
		}
		if err := success(); err != nil {
			return err
		}
		if err := p.end("param"); err != nil {
			return err
		}
		if err := p.end("params"); err != nil {
			return err
		}
		return p.finish()
	default:
		return malformed("expected <params> or <fault> in method response")
	}
}

func (p *parser) finish() error {
	if err := p.end("methodResponse"); err != nil {
		return err
	}
	if _, err := p.structural(); err != io.EOF {
		return malformed("unexpected content after method response")
	}
	return nil
}

func readFault(fields map[string]any) *wire.Fault {
	code, _ := fields["faultCode"].(int64)
	message, ok := fields["faultString"].(string)
	if !ok {
		message = "unknown fault"
	}
	return &wire.Fault{Code: code, Message: message}
}

// value processes the content of a <value> whose opening tag was consumed.
func (p *parser) value(depth int) (any, error) {
	return p.readValue(depth, false)
}

func (p *parser) readValue(depth int, scalarOnly bool) (any, error) {
	if depth > maxDepth {
		return nil, malformed("value exceeds nesting limit")
	}
	var text strings.Builder
	for {
		tag, err := p.token()
		if err != nil {
			return nil, malformed("unterminated <value>: %v", err)
		}
		switch t := tag.(type) {
		case xml.CharData:
			text.Write(t)
		case xml.EndElement:
			return text.String(), nil
		case xml.StartElement:
			if strings.TrimSpace(text.String()) != "" {
				return nil, malformed("text before typed value")
			}
			if scalarOnly && (t.Name.Local == "array" || t.Name.Local == "struct") {
				return nil, malformed("non-scalar multicall cell")
			}
			value, err := p.typed(t.Name.Local, depth)
			if err != nil {
				return nil, err
			}
			return value, p.end("value")
		}
	}
}

func (p *parser) typed(name string, depth int) (any, error) {
	switch name {
	case "array":
		items := []any{}
		err := p.array(func() error {
			item, err := p.value(depth + 1)
			if err == nil {
				items = append(items, item)
			}
			return err
		})
		return items, err
	case "struct":
		return p.object(depth)
	}
	text, err := p.text(name)
	if err != nil {
		return nil, err
	}
	switch name {
	case "string":
		return text, nil
	case "int", "i4", "i8":
		n, err := strconv.ParseInt(strings.TrimSpace(text), 10, 64)
		if err != nil {
			return nil, malformed("bad XML-RPC integer")
		}
		return n, nil
	case "boolean":
		switch strings.TrimSpace(text) {
		case "1":
			return true, nil
		case "0":
			return false, nil
		default:
			return nil, malformed("bad XML-RPC boolean")
		}
	case "double":
		n, err := strconv.ParseFloat(strings.TrimSpace(text), 64)
		if err != nil || math.IsNaN(n) || math.IsInf(n, 0) {
			return nil, malformed("bad XML-RPC double")
		}
		return n, nil
	case "base64":
		compact := strings.Map(func(r rune) rune {
			if r == ' ' || r == '\t' || r == '\r' || r == '\n' {
				return -1
			}
			return r
		}, text)
		data, err := base64.StdEncoding.DecodeString(compact)
		if err != nil {
			return nil, malformed("bad XML-RPC base64")
		}
		return data, nil
	case "nil":
		if strings.TrimSpace(text) == "" {
			return "", nil
		}
	}
	return nil, malformed("unsupported XML-RPC value type <%s>", name)
}

func (p *parser) array(item func() error) error {
	if err := p.start("data"); err != nil {
		return err
	}
	if err := p.children("value", "data", item); err != nil {
		return err
	}
	return p.end("array")
}

func (p *parser) object(depth int) (map[string]any, error) {
	result := make(map[string]any)
	err := p.children("member", "struct", func() error {
		if err := p.start("name"); err != nil {
			return err
		}
		key, err := p.text("name")
		if err != nil {
			return err
		}
		if err := p.start("value"); err != nil {
			return err
		}
		value, err := p.value(depth + 1)
		if err != nil {
			return err
		}
		result[key] = value
		return p.end("member")
	})
	return result, err
}

func (p *parser) children(child, close string, accept func() error) error {
	for {
		tag, err := p.structural()
		if err != nil {
			return malformed("unterminated <%s>: %v", close, err)
		}
		switch t := tag.(type) {
		case xml.StartElement:
			if t.Name.Local == child {
				if err := accept(); err != nil {
					return err
				}
				continue
			}
		case xml.EndElement:
			if t.Name.Local == close {
				return nil
			}
		}
		return malformed("expected <%s> or </%s>", child, close)
	}
}

func (p *parser) text(name string) (string, error) {
	var result strings.Builder
	for {
		tag, err := p.token()
		if err != nil {
			return "", malformed("unterminated <%s>: %v", name, err)
		}
		switch t := tag.(type) {
		case xml.CharData:
			result.Write(t)
		case xml.EndElement:
			return result.String(), nil
		case xml.StartElement:
			return "", malformed("nested element inside <%s>", name)
		}
	}
}
