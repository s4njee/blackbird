// Package xmlrpc implements rTorrent's compact XML-RPC format.
package xmlrpc

import (
	"bytes"
	"encoding/base64"
	"encoding/xml"
	"fmt"
	"maps"
	"math"
	"slices"
	"strconv"

	"rstorrent/web/internal/rpc/wire"
)

const ContentType = "text/xml"
const declaration = `<?xml version="1.0"?>`
const maxDepth = 128

// EncodeCall emits a methodCall that the tinyxml2 backend accepts. The type
// tag follows <value> directly, with explicit string tags even for empty text.
func EncodeCall(method string, params []any) ([]byte, error) {
	var out bytes.Buffer
	out.WriteString(declaration + "<methodCall><methodName>")
	xml.EscapeText(&out, []byte(method))
	out.WriteString("</methodName><params>")
	for _, param := range params {
		out.WriteString("<param>")
		if err := appendValue(&out, param, 0); err != nil {
			return nil, err
		}
		out.WriteString("</param>")
	}
	out.WriteString("</params></methodCall>")
	return out.Bytes(), nil
}

func appendValue(out *bytes.Buffer, value any, depth int) error {
	if depth > maxDepth {
		return fmt.Errorf("cannot encode XML-RPC value: exceeded nesting limit")
	}
	out.WriteString("<value>")
	switch v := value.(type) {
	case string:
		out.WriteString("<string>")
		xml.EscapeText(out, []byte(v))
		out.WriteString("</string>")
	case int32:
		appendInt(out, "i4", int64(v))
	case int:
		appendInt(out, "i8", int64(v))
	case int64:
		appendInt(out, "i8", v)
	case uint32:
		appendInt(out, "i8", int64(v))
	case uint64:
		if v > math.MaxInt64 {
			return fmt.Errorf("cannot encode XML-RPC value: integer exceeds i8 range")
		}
		appendInt(out, "i8", int64(v))
	case bool:
		if v {
			out.WriteString("<boolean>1</boolean>")
		} else {
			out.WriteString("<boolean>0</boolean>")
		}
	case float64:
		if math.IsNaN(v) || math.IsInf(v, 0) {
			return fmt.Errorf("cannot encode XML-RPC value: non-finite double")
		}
		out.WriteString("<double>")
		out.Write(strconv.AppendFloat(out.AvailableBuffer(), v, 'g', -1, 64))
		out.WriteString("</double>")
	case []byte:
		out.WriteString("<base64>")
		out.Write(base64.StdEncoding.AppendEncode(out.AvailableBuffer(), v))
		out.WriteString("</base64>")
	case []any:
		out.WriteString("<array><data>")
		for _, item := range v {
			if err := appendValue(out, item, depth+1); err != nil {
				return err
			}
		}
		out.WriteString("</data></array>")
	case wire.Struct:
		out.WriteString("<struct>")
		for _, member := range v {
			if err := appendMember(out, member.Name, member.Value, depth); err != nil {
				return err
			}
		}
		out.WriteString("</struct>")
	case map[string]any:
		out.WriteString("<struct>")
		for _, name := range slices.Sorted(maps.Keys(v)) {
			if err := appendMember(out, name, v[name], depth); err != nil {
				return err
			}
		}
		out.WriteString("</struct>")
	default:
		return fmt.Errorf("cannot encode XML-RPC value of type %T", v)
	}
	out.WriteString("</value>")
	return nil
}

func appendInt(out *bytes.Buffer, tag string, n int64) {
	out.WriteString("<" + tag + ">")
	out.Write(strconv.AppendInt(out.AvailableBuffer(), n, 10))
	out.WriteString("</" + tag + ">")
}

func appendMember(out *bytes.Buffer, name string, value any, depth int) error {
	out.WriteString("<member><name>")
	xml.EscapeText(out, []byte(name))
	out.WriteString("</name>")
	if err := appendValue(out, value, depth+1); err != nil {
		return err
	}
	out.WriteString("</member>")
	return nil
}
