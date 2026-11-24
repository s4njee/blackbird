package spikes

import (
	"bytes"
	"encoding/json"
	"encoding/json/jsontext"
	"encoding/xml"
	"fmt"
	"io"
	"os"
	"strconv"
	"testing"
)

const fixtureBase = "../../../crates/rtorrent-rpc/tests/fixtures/d_multicall2_all"
const columns = 25
const rowStart = "<value><array><data>"
const rowEnd = "</data></array></value>"

type digest struct {
	cells, numbers, stringBytes, fingerprint int64
}

func (d *digest) addNumber(n int64) {
	d.cells++
	d.numbers += n
}

func (d *digest) addString(s []byte) {
	d.cells++
	d.stringBytes += int64(len(s))
	if len(s) != 0 {
		d.fingerprint += int64(s[0]) + int64(s[len(s)-1])
	}
}

func benchFixtures(b *testing.B) ([]byte, []byte) {
	b.Helper()
	xmlBytes, err := os.ReadFile(fixtureBase + ".xml")
	if err != nil {
		b.Fatal(err)
	}
	jsonBytes, err := os.ReadFile(fixtureBase + ".json")
	if err != nil {
		b.Fatal(err)
	}

	// Select the first 25 scalar fields from each recorded row, then repeat the
	// 50 distinct rows 200 times. Preparation is outside the timed region.
	open := bytes.Index(xmlBytes, []byte(rowStart))
	if open < 0 {
		b.Fatal("missing XML result array")
	}
	xmlPrefix, result := xmlBytes[:open+len(rowStart)], xmlBytes[open+len(rowStart):]
	var xmlRows, suffix []byte
	for bytes.HasPrefix(result, []byte(rowStart)) {
		end := bytes.Index(result, []byte(rowEnd))
		if end < 0 {
			b.Fatal("missing closing row tag")
		}
		row := result[:end]
		keep := len(rowStart)
		for range columns {
			cellEnd := bytes.Index(row[keep:], []byte("</value>"))
			if cellEnd < 0 {
				b.Fatal("missing recorded field")
			}
			keep += cellEnd + len("</value>")
		}
		xmlRows = append(xmlRows, row[:keep]...)
		xmlRows = append(xmlRows, rowEnd...)
		result = result[end+len(rowEnd):]
		suffix = result
	}
	x := append(bytes.Clone(xmlPrefix), bytes.Repeat(xmlRows, 200)...)
	x = append(x, suffix...)

	var envelope struct {
		Result [][]json.RawMessage `json:"result"`
	}
	if err := json.Unmarshal(jsonBytes, &envelope); err != nil {
		b.Fatal(err)
	}
	rows := make([][]json.RawMessage, 0, 10000)
	for range 200 {
		for _, row := range envelope.Result {
			rows = append(rows, row[:columns])
		}
	}
	j, err := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": 1, "result": rows})
	if err != nil {
		b.Fatal(err)
	}
	b.Logf("fixture bytes: XML %d; JSON %d", len(x), len(j))
	return x, j
}

func xmlStream(input []byte) (digest, error) {
	decoder := xml.NewDecoder(bytes.NewReader(input))
	var d digest
	var tag string
	for {
		token, err := decoder.Token()
		if err == io.EOF {
			return d, nil
		}
		if err != nil {
			return d, err
		}
		switch t := token.(type) {
		case xml.StartElement:
			tag = t.Name.Local
		case xml.EndElement:
			if tag == "string" {
				// Empty string has an EndElement with no CharData.
				d.addString(nil)
			}
			tag = ""
		case xml.CharData:
			switch tag {
			case "string":
				d.addString(t)
				tag = ""
			case "i4", "i8", "int", "boolean":
				n, err := strconv.ParseInt(string(t), 10, 64)
				if err != nil {
					return d, err
				}
				d.addNumber(n)
			}
		}
	}
}

func xmlSpecialized(input []byte) (digest, error) {
	var d digest
	i := bytes.Index(input, []byte(rowStart))
	if i < 0 {
		return d, fmt.Errorf("missing result")
	}
	input = input[i+len(rowStart):]
	for bytes.HasPrefix(input, []byte(rowStart)) {
		input = input[len(rowStart):]
		for range columns {
			if !bytes.HasPrefix(input, []byte("<value><")) {
				return d, fmt.Errorf("missing field")
			}
			input = input[len("<value><"):]
			tagEnd := bytes.IndexByte(input, '>')
			if tagEnd < 1 {
				return d, fmt.Errorf("invalid field tag")
			}
			tag := input[:tagEnd]
			input = input[tagEnd+1:]
			closing := bytes.IndexByte(input, '<')
			if closing < 0 || len(input) < closing+len(tag)+len("</></value>") {
				return d, fmt.Errorf("truncated field")
			}
			value := input[:closing]
			switch string(tag) {
			case "i4", "i8", "int", "boolean":
				n, err := strconv.ParseInt(string(value), 10, 64)
				if err != nil {
					return d, err
				}
				d.addNumber(n)
			case "string":
				if bytes.IndexByte(value, '&') >= 0 {
					wrapped := append(append([]byte("<s>"), value...), "</s>"...)
					var s string
					if err := xml.Unmarshal(wrapped, &s); err != nil {
						return d, err
					}
					value = []byte(s)
				}
				d.addString(value)
			default:
				return d, fmt.Errorf("unsupported tag %s", tag)
			}
			input = input[closing+len(tag)+len("</></value>"):]
		}
		if !bytes.HasPrefix(input, []byte(rowEnd)) {
			return d, fmt.Errorf("missing row end")
		}
		input = input[len(rowEnd):]
	}
	return d, nil
}

func jsonTree(input []byte) (digest, error) {
	var d digest
	var envelope struct{ Result [][]any }
	if err := json.Unmarshal(input, &envelope); err != nil {
		return d, err
	}
	for _, row := range envelope.Result {
		for _, value := range row {
			switch value := value.(type) {
			case float64:
				d.addNumber(int64(value))
			case string:
				d.addString([]byte(value))
			}
		}
	}
	return d, nil
}

func jsonStream(input []byte) (digest, error) {
	var d digest
	decoder := jsontext.NewDecoder(bytes.NewReader(input))
	for {
		token, err := decoder.ReadToken()
		if err != nil {
			return d, err
		}
		if token.Kind() == '"' && token.String() == "result" {
			break
		}
	}
	if token, err := decoder.ReadToken(); err != nil || token.Kind() != '[' {
		return d, fmt.Errorf("missing result array")
	}
	for decoder.PeekKind() != ']' {
		if token, err := decoder.ReadToken(); err != nil || token.Kind() != '[' {
			return d, fmt.Errorf("missing row")
		}
		for range columns {
			token, err := decoder.ReadToken()
			if err != nil {
				return d, err
			}
			switch token.Kind() {
			case '0':
				n, err := token.Int()
				if err != nil {
					return d, err
				}
				d.addNumber(n)
			case '"':
				d.addString([]byte(token.String()))
			default:
				return d, fmt.Errorf("unexpected cell type")
			}
		}
		if token, err := decoder.ReadToken(); err != nil || token.Kind() != ']' {
			return d, fmt.Errorf("missing row end")
		}
	}
	return d, nil
}

func BenchmarkRPCDecode(b *testing.B) {
	x, j := benchFixtures(b)
	for _, suite := range []struct {
		data      []byte
		name      string
		baseline  func([]byte) (digest, error)
		candidate func([]byte) (digest, error)
	}{
		{x, "XML", xmlStream, xmlSpecialized},
		{j, "JSON", jsonTree, jsonStream},
	} {
		want, err := suite.baseline(suite.data)
		if err != nil || want.cells != 10000*columns {
			b.Fatalf("%s fixture: %#v %v", suite.name, want, err)
		}
		for _, spec := range []struct {
			name string
			fn   func([]byte) (digest, error)
		}{{"stdlib", suite.baseline}, {"candidate", suite.candidate}} {
			b.Run(suite.name+"/"+spec.name, func(b *testing.B) {
				b.ReportAllocs()
				b.SetBytes(int64(len(suite.data)))
				for b.Loop() {
					got, err := spec.fn(suite.data)
					if err != nil || got != want {
						b.Fatalf("invalid reduction: %#v, expected %#v (%v)", got, want, err)
					}
				}
			})
		}
	}
}
