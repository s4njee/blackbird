// Command wire measures JSON and MessagePack encoding on captured live frames.
package main

import (
	"bytes"
	"compress/flate"
	"encoding/json"
	"fmt"
	"log"
	"os"
	"slices"
	"time"

	"github.com/vmihailenco/msgpack/v5"
)

func main() {
	for _, path := range os.Args[1:] {
		raw, err := os.ReadFile(path)
		if err != nil {
			log.Fatal(err)
		}
		dec := json.NewDecoder(bytes.NewReader(raw))
		dec.UseNumber()
		var value any
		if err := dec.Decode(&value); err != nil {
			log.Fatal(err)
		}
		value = normalize(value)
		j, jt := measure(func() ([]byte, error) { return json.Marshal(value) })
		m, mt := measure(func() ([]byte, error) {
			var buf bytes.Buffer
			e := msgpack.NewEncoder(&buf)
			e.UseCompactInts(true)
			e.SetSortMapKeys(true)
			err := e.Encode(value)
			return buf.Bytes(), err
		})
		for _, entry := range []struct {
			name    string
			encoded []byte
			elapsed time.Duration
		}{{"json", j, jt}, {"msgpack", m, mt}} {
			if err := os.WriteFile(path+"."+entry.name, entry.encoded, 0o600); err != nil {
				log.Fatal(err)
			}
			fmt.Printf("%s %s raw=%d deflate=%d median=%s\n", path, entry.name, len(entry.encoded), deflated(entry.encoded), entry.elapsed)
		}
	}
}

func normalize(value any) any {
	switch v := value.(type) {
	case map[string]any:
		for k := range v {
			v[k] = normalize(v[k])
		}
	case []any:
		for i := range v {
			v[i] = normalize(v[i])
		}
	case json.Number:
		if n, err := v.Int64(); err == nil {
			return n
		}
		f, err := v.Float64()
		if err != nil {
			log.Fatal(err)
		}
		return f
	}
	return value
}

func measure(encode func() ([]byte, error)) ([]byte, time.Duration) {
	var result []byte
	times := make([]time.Duration, 30)
	for i := range times {
		t := time.Now()
		var err error
		result, err = encode()
		if err != nil {
			log.Fatal(err)
		}
		times[i] = time.Since(t)
	}
	slices.Sort(times)
	return result, (times[14] + times[15]) / 2
}

func deflated(body []byte) int {
	var buf bytes.Buffer
	e, err := flate.NewWriter(&buf, flate.DefaultCompression)
	if err != nil {
		log.Fatal(err)
	}
	if _, err := e.Write(body); err != nil {
		log.Fatal(err)
	}
	if err := e.Close(); err != nil {
		log.Fatal(err)
	}
	return buf.Len()
}
