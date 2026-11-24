package xmlrpc

import (
	"bytes"
	"errors"
	"math"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"rstorrent/web/internal/rpc/wire"
)

func TestEncodeAndDecodeValues(t *testing.T) {
	encoded, err := EncodeCall("demo&echo", []any{wire.Struct{
		{Name: "methodName", Value: "say <café> & goodbye"},
		{Name: "params", Value: []any{"", int32(-9), int64(1 << 42), true, false, 1.25, []byte{0, 255}}},
	}})
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Contains(encoded, []byte("<methodName>demo&amp;echo</methodName>")) ||
		!bytes.Contains(encoded, []byte("<i4>-9</i4><")) || !bytes.Contains(encoded, []byte("<i8>4398046511104</i8>")) ||
		!bytes.Contains(encoded, []byte("<string></string>")) {
		t.Fatalf("unexpected XML: %s", encoded)
	}
	_, parameters, _ := bytes.Cut(encoded, []byte("<params>"))
	parameters, _, _ = bytes.Cut(parameters, []byte("</params>"))
	payload := append([]byte("<methodResponse><params>"), parameters...)
	payload = append(payload, "</params></methodResponse>"...)

	decoded, err := DecodeResponse(payload)
	want := map[string]any{
		"methodName": "say <café> & goodbye",
		"params":     []any{"", int64(-9), int64(1 << 42), true, false, 1.25, []byte{0, 255}},
	}
	if err != nil || !reflect.DeepEqual(decoded, want) {
		t.Fatalf("decoded = %#v, %v", decoded, err)
	}
	if _, err := EncodeCall("demo", []any{math.Inf(1)}); err == nil {
		t.Fatal("encoded non-finite double")
	}
}

func TestXMLFixtureFault(t *testing.T) {
	data := readFixture(t, "fault_unknown_hash")
	_, err := DecodeResponse(data)
	var fault *wire.Fault
	if !errors.As(err, &fault) || fault.Code == 0 || fault.Message == "" {
		t.Fatalf("expected a daemon fault, got %v", err)
	}
	_, err = DecodeRows(data, func([]wire.Cell) error { return errors.New("fault should not yield a row") })
	if !errors.As(err, &fault) || fault.Code == 0 {
		t.Fatalf("expected the same fault from the row path, got %v", err)
	}
}

func TestXMLFixtureMulticall(t *testing.T) {
	var results []wire.Result
	n, err := DecodeBatch(readFixture(t, "multicall_mixed"), nil, func(item wire.Result) error {
		results = append(results, item)
		return nil
	})
	if err != nil || n != 3 || results[0].Value != "0.15.7" ||
		results[1].Fault == nil || results[1].Fault.Code != -500 ||
		results[2].Fault == nil || results[2].Fault.Code != -506 {
		t.Fatalf("unexpected multicall response: %d, %+v, %v", n, results, err)
	}
}

func TestDecodeMulticallRowsInsideBatch(t *testing.T) {
	d := `<value><string>one</string></value><value><boolean>1</boolean></value>`
	batch := rowsOpen + rowOpen + rowOpen + rowOpen + d + rowClose + rowClose + rowClose +
		`<value><struct><member><name>faultCode</name><value><i4>10</i4></value></member></struct></value>` + rowsClose
	var captured [][]wire.Cell
	var results []wire.Result
	n, err := DecodeBatch([]byte(batch), map[int]wire.RowFunc{0: func(row []wire.Cell) error {
		captured = append(captured, append([]wire.Cell{}, row...))
		return nil
	}}, func(item wire.Result) error {
		results = append(results, item)
		return nil
	})
	if err != nil || n != 2 || results[0].Value != nil || results[0].Fault != nil || results[1].Fault == nil || results[1].Fault.Code != 10 ||
		!reflect.DeepEqual(captured, [][]wire.Cell{{wire.Text("one"), wire.Integer(1)}}) {
		t.Fatalf("got %d items, %+v, %v, rows %v", n, results, err, captured)
	}
}

func TestDecodeRowsFallbackDoesNotRepeat(t *testing.T) {
	first := rowOpen + "<value><string>first &amp; café</string></value>" + rowClose
	second := "<!-- spacing -->\n" + rowOpen + "<value><string><![CDATA[next<]]></string></value>" + rowClose
	third := rowOpen + "<value>last</value>" + rowClose
	body := []byte(rowsOpen + first + second + third + rowsClose)
	stop := errors.New("stop")
	var seen []string
	count, err := DecodeRows(body, func(cells []wire.Cell) error {
		value, ok := cells[0].String()
		if !ok {
			t.Error("expected a string")
		}
		seen = append(seen, value)
		if len(seen) == 3 {
			return stop
		}
		return nil
	})
	if err != stop || count != 2 || !reflect.DeepEqual(seen, []string{"first & café", "next<", "last"}) {
		t.Fatalf("decoded = %d, %q, %v", count, seen, err)
	}
}

func TestDecodeRowsRejectsBrokenSuffix(t *testing.T) {
	for _, malformed := range []string{
		rowsOpen + rowOpen + "<value><i8>1</int></value>" + rowClose + rowsClose,
		rowsOpen + rowOpen + "<value><i8>1</i8></value>" + rowClose + "</data>",
		rowsOpen + rowsClose + "<trailing/>",
	} {
		if _, err := DecodeRows([]byte(malformed), func([]wire.Cell) error { return nil }); err == nil {
			t.Errorf("accepted malformed XML: %s", malformed)
		}
	}
}

func readFixture(t testing.TB, name string) []byte {
	t.Helper()
	path := filepath.Join("..", "..", "..", "..", "crates", "rtorrent-rpc", "tests", "fixtures", name+".xml")
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

type typedFixtureRow struct {
	Text    [5]string
	Numbers [20]int64
}

func appendFixtureRows(body []byte, rows []typedFixtureRow) ([]typedFixtureRow, error) {
	_, err := DecodeRows(body, func(cells []wire.Cell) error {
		if len(cells) != 25 {
			return errors.New("fixture row should have 25 fields")
		}
		var row typedFixtureRow
		text, numbers := 0, 0
		for i, cell := range cells {
			switch i {
			case 0, 1, 16, 21, 24:
				value, ok := cell.String()
				if !ok {
					return errors.New("expected a string")
				}
				row.Text[text] = value
				text++
			default:
				value, ok := cell.Int()
				if !ok {
					return errors.New("expected an integer")
				}
				row.Numbers[numbers] = value
				numbers++
			}
		}
		rows = append(rows, row)
		return nil
	})
	return rows, err
}

func fixture10k(t testing.TB) []byte {
	t.Helper()
	source := bytes.TrimSpace(readFixture(t, "d_multicall2_all"))
	source = bytes.TrimPrefix(source, []byte(declaration))
	rest, ok := bytes.CutPrefix(source, []byte(rowsOpen))
	if !ok {
		t.Fatal("unexpected recorded XML envelope")
	}
	var rows bytes.Buffer
	count := 0
	for bytes.HasPrefix(rest, []byte(rowOpen)) {
		current, remaining, ok := bytes.Cut(rest[len(rowOpen):], []byte(rowClose))
		if !ok {
			t.Fatal("missing row end")
		}
		fields := current
		keep := 0
		for range 25 {
			i := bytes.Index(fields, []byte("</value>"))
			if i < 0 {
				t.Fatal("unexpected recording field count")
			}
			n := i + len("</value>")
			keep += n
			fields = fields[n:]
		}
		rows.WriteString(rowOpen)
		rows.Write(current[:keep])
		rows.WriteString(rowClose)
		rest = remaining
		count++
	}
	if count != 50 || !bytes.Equal(rest, []byte(rowsClose)) {
		t.Fatalf("expected 50 recorded rows, got %d", count)
	}
	output := make([]byte, 0, rows.Len()*200+len(rowsOpen)+len(rowsClose))
	output = append(output, rowsOpen...)
	for range 200 {
		output = append(output, rows.Bytes()...)
	}
	return append(output, rowsClose...)
}

func TestXMLFixture10k(t *testing.T) {
	rows, err := appendFixtureRows(fixture10k(t), make([]typedFixtureRow, 0, 10000))
	if err != nil || len(rows) != 10000 {
		t.Fatalf("decoded %d rows, %v", len(rows), err)
	}
	if len(rows[0].Text[0]) != 40 || !strings.HasPrefix(rows[0].Text[1], "Internet Archive") || rows[0] != rows[9950] {
		t.Fatal("unexpected decoded fixture data")
	}
}

func BenchmarkFixture10kTypedXML(b *testing.B) {
	body := fixture10k(b)
	b.SetBytes(int64(len(body)))
	b.ReportAllocs()
	for b.Loop() {
		rows, err := appendFixtureRows(body, make([]typedFixtureRow, 0, 10000))
		if err != nil || len(rows) != 10000 {
			b.Fatalf("decoded %d rows, %v", len(rows), err)
		}
	}
}

func FuzzXMLRPCResponse(f *testing.F) {
	for _, name := range []string{"client_version", "multicall_mixed", "fault_no_method", "f_multicall_all"} {
		f.Add(readFixture(f, name))
	}
	f.Add([]byte(rowsOpen + rowOpen + "<value><i4>1</i4></value>" + rowClose + rowsClose))
	f.Fuzz(func(t *testing.T, input []byte) {
		DecodeResponse(input)
		DecodeRows(input, func([]wire.Cell) error { return nil })
		DecodeBatch(input, nil, func(wire.Result) error { return nil })
	})
}
