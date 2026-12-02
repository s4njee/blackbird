package rpc

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"
)

const versionXML = `<?xml version="1.0"?><methodCall><methodName>system.client_version</methodName><params/></methodCall>`

func TestSCGIEndpoint(t *testing.T) {
	for input, want := range map[string]string{
		"/run/rt.sock":             "unix:///run/rt.sock",
		"unix:///run/rt.sock":      "unix:///run/rt.sock",
		"unix://relative.sock":     "unix://relative.sock",
		"scgi://127.0.0.1:5000///": "scgi://127.0.0.1:5000",
		"scgi://[::1]:5000":        "scgi://[::1]:5000",
	} {
		ep, err := ParseEndpoint(input)
		if err != nil || ep.String() != want {
			t.Errorf("ParseEndpoint(%q) = %v, %v; want %s", input, ep, err, want)
		}
	}
	for _, bad := range []string{"unix://", "localhost:5000", "scgi://host", "scgi://host:65536", "scgi://[::1]", "scgi://host:40/path"} {
		if _, err := ParseEndpoint(bad); err == nil {
			t.Errorf("expected %q to be invalid", bad)
		}
	}
}

func TestSCGIRequestFraming(t *testing.T) {
	want := []byte("66:CONTENT_LENGTH\x006\x00SCGI\x001\x00REQUEST_METHOD\x00POST\x00CONTENT_TYPE\x00text/xml\x00,")
	if actual := scgiRequestHeader(6, "text/xml"); !bytes.Equal(actual, want) {
		t.Fatalf("request header = %q; want %q", actual, want)
	}
}

func TestSCGIResponse(t *testing.T) {
	for _, tc := range []struct {
		name, raw, body string
		status          int
		kind            ErrorKind
	}{
		{"with status", "Status: 207 Multi-Status\r\nContent-Length: 4\r\n\r\nbodytail", "body", 207, ""},
		{"implicit status", "content-type: text/xml\n\nbody", "body", 200, ""},
		{"case-insensitive headers", "sTAtus: 200\tOK\ncOnTenT-lEnGth: 4\n\nbody", "body", 200, ""},
		{"empty body", "Content-Length: 0\r\n\r\n", "", 200, ""},
		{"empty response", "", "", 0, Interrupted},
		{"partial headers", "Content-Type: text/xml\r\nContent-Len", "", 0, Interrupted},
		{"partial response", "Content-Length: 4\r\n\r\nbo", "", 0, Interrupted},
		{"foreign banner", "SSH-2.0-OpenSSH_10.0\r\n", "", 0, NotRtorrent},
		{"bad status", "Status: bad\r\n\r\n", "", 0, NotRtorrent},
		{"non-UTF-8 header", "Header: \xff\r\n\r\n", "", 0, NotRtorrent},
		{"ambiguous length", "Content-Length: 4\nContent-Length: 3\n\nbody", "", 0, NotRtorrent},
		{"oversize declared", "Content-Length: 5\r\n\r\n", "", 0, NotRtorrent},
		{"oversize streamed", "Content-Type: text/xml\r\n\r\n12345", "", 0, NotRtorrent},
		{"oversize headers", "Padding: " + strings.Repeat("a", maxSCGIHeader) + "\r\n\r\n", "", 0, NotRtorrent},
	} {
		t.Run(tc.name, func(t *testing.T) {
			status, body, err := readSCGIResponse(strings.NewReader(tc.raw), 4)
			if tc.kind != "" {
				var typed *scgiResponseError
				if !errors.As(err, &typed) || typed.kind != tc.kind {
					t.Fatalf("expected %q; got %v", tc.kind, err)
				}
				return
			}
			if err != nil || status != tc.status || string(body) != tc.body {
				t.Fatalf("got %d %q %v; want %d %q", status, body, err, tc.status, tc.body)
			}
		})
	}
}

func TestSCGIMock(t *testing.T) {
	if len(mockEndpoints) == 0 {
		t.Fatal("TestMain did not start the mock")
	}
	for _, address := range mockEndpoints {
		t.Run(address, func(t *testing.T) {
			transport := testTransport(t, address, TransportOptions{})
			response, err := transport.RoundTrip(t.Context(), "system.client_version", []byte(versionXML), "text/xml")
			if err != nil || !bytes.Contains(response, []byte("<string>0.15.7</string>")) {
				t.Fatalf("unexpected response %q, %v", response, err)
			}
			request := []byte(`{"jsonrpc":"2.0","id":0,"method":"system.client_version","params":[]}`)
			response, err = transport.RoundTrip(t.Context(), "system.client_version", request, "application/json")
			if err != nil || !bytes.Contains(response, []byte(`"result":"0.15.7"`)) {
				t.Fatalf("unexpected response %q, %v", response, err)
			}
			if os.Getenv("BLACKBIRD_MOCK") == "" {
				checkMockPeerColumns(t, transport)
			}
		})
	}
}

func checkMockPeerColumns(t *testing.T, transport *Transport) {
	t.Helper()
	c, err := Connect(t.Context(), transport, Auto, nil)
	if err != nil {
		t.Fatal(err)
	}
	request, err := DownloadMulticall("main", DownloadHash)
	if err != nil {
		t.Fatal(err)
	}
	var hashes []string
	_, err = c.ReadRows(t.Context(), request, func(row []Cell) error {
		hash, _ := row[0].String()
		hashes = append(hashes, hash)
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, hash := range hashes {
		request, err := PeerMulticall(hash, PeerFields()...)
		if err != nil {
			t.Fatal(err)
		}
		count, err := c.ReadRows(t.Context(), request, func([]Cell) error { return nil })
		if err != nil {
			t.Fatal(err)
		}
		if count > 0 {
			return
		}
	}
	t.Fatal("the Rust mock returned no peers to validate the peer field kinds")
}

func TestSCGITransportErrors(t *testing.T) {
	t.Run("missing socket", func(t *testing.T) {
		ep := "unix://" + filepath.Join(t.TempDir(), "missing.sock")
		c := testTransport(t, ep, TransportOptions{})
		_, err := versionRequest(t.Context(), c)
		requireKind(t, err, SocketNotFound, "socket not found:")
	})
	t.Run("permission denied", func(t *testing.T) {
		c := testTransport(t, "unix:///run/rtorrent.sock", TransportOptions{})
		err := c.classify(t.Context(), &net.OpError{Op: "dial", Err: syscall.EACCES}, DefaultTimeout)
		requireKind(t, err, PermissionDenied, "permission denied:")
	})
	t.Run("connection refused", func(t *testing.T) {
		server, err := net.Listen("tcp", "127.0.0.1:0")
		if err != nil {
			t.Fatal(err)
		}
		address := server.Addr().String()
		server.Close()
		c := testTransport(t, "scgi://"+address, TransportOptions{})
		_, err = versionRequest(t.Context(), c)
		requireKind(t, err, ConnectionRefused, "connection refused by")
	})
	for _, tc := range []struct {
		name, response string
		kind           ErrorKind
		message        string
	}{
		{"foreign daemon", "SSH-2.0-not-scgi\n", NotRtorrent, "answered, but not like rtorrent"},
		{"truncated body", "Status: 200 OK\nContent-Length: 10\n\nxxx", Interrupted, "stopped mid-response"},
		{"declared too large", fmt.Sprintf("Content-Length: %d\n\n", MaxBody+1), NotRtorrent, "exceeds"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			address := scriptedSCGIServer(t, func(conn net.Conn) {
				io.WriteString(conn, tc.response)
			})
			c := testTransport(t, address, TransportOptions{})
			_, err := versionRequest(t.Context(), c)
			requireKind(t, err, tc.kind, tc.message)
		})
	}
}

func TestSCGIDeadlines(t *testing.T) {
	address := scriptedSCGIServer(t, func(conn net.Conn) {
		time.Sleep(150 * time.Millisecond)
		io.WriteString(conn, "Content-Length: 2\n\nok")
	})
	c := testTransport(t, address, TransportOptions{RequestTimeout: 50 * time.Millisecond, BatchTimeout: time.Second})
	_, err := versionRequest(t.Context(), c)
	requireKind(t, err, Timeout, "within 50ms")
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("timeout should wrap DeadlineExceeded: %v", err)
	}
	for _, method := range []string{"d.multicall2", "t.multicall", "view.filter_all"} {
		body, err := c.RoundTrip(t.Context(), method, []byte(versionXML), "text/xml")
		if err != nil || string(body) != "ok" {
			t.Fatalf("bulk %s got %q, %v", method, body, err)
		}
	}
	ctx, cancel := context.WithTimeout(t.Context(), 15*time.Millisecond)
	defer cancel()
	// A parent deadline applies even to a batch.
	_, err = c.RoundTrip(ctx, "system.multicall", []byte(versionXML), "text/xml")
	requireKind(t, err, Timeout, "within")
}

func TestSCGISharedConcurrency(t *testing.T) {
	entered := make(chan struct{}, 3)
	release := make(chan struct{})
	unblock := sync.OnceFunc(func() { close(release) })
	defer unblock()
	address := scriptedSCGIServer(t, func(conn net.Conn) {
		entered <- struct{}{}
		<-release
		io.WriteString(conn, "Content-Length: 2\r\n\r\nok")
	})
	done := make(chan error, 2)
	for range 2 {
		c := testTransport(t, address, TransportOptions{})
		go func() { _, err := versionRequest(t.Context(), c); done <- err }()
	}
	for range 2 {
		select {
		case <-entered:
		case <-time.After(2 * time.Second):
			t.Fatal("first two calls did not reach the daemon")
		}
	}

	ctx, cancel := context.WithTimeout(t.Context(), 40*time.Millisecond)
	defer cancel()
	waiting := testTransport(t, address+"/", TransportOptions{})
	_, err := versionRequest(ctx, waiting)
	requireKind(t, err, Timeout, "within")
	select {
	case <-entered:
		t.Fatal("a third request reached the daemon")
	default:
	}
	unblock()
	for range 2 {
		if err := <-done; err != nil {
			t.Fatal(err)
		}
	}
}

func testTransport(t *testing.T, address string, opts TransportOptions) *Transport {
	t.Helper()
	ep, err := ParseEndpoint(address)
	if err != nil {
		t.Fatal(err)
	}
	c, err := NewTransport(ep, opts)
	if err != nil {
		t.Fatal(err)
	}
	return c
}

func versionRequest(ctx context.Context, c *Transport) ([]byte, error) {
	return c.RoundTrip(ctx, "system.client_version", []byte(versionXML), "text/xml")
}

func requireKind(t *testing.T, err error, kind ErrorKind, message string) {
	t.Helper()
	var typed *TransportError
	if !errors.As(err, &typed) || typed.Kind != kind || !strings.Contains(typed.Error(), message) {
		t.Fatalf("expected %q (%s); got %v", kind, message, err)
	}
}

func scriptedSCGIServer(t *testing.T, handle func(net.Conn)) string {
	t.Helper()
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	var workers sync.WaitGroup
	workers.Go(func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			workers.Go(func() {
				defer conn.Close()
				conn.SetReadDeadline(time.Now().Add(2 * time.Second))
				if err := consumeSCGIRequest(conn); err != nil {
					t.Errorf("invalid test request: %v", err)
					return
				}
				handle(conn)
			})
		}
	})
	t.Cleanup(func() { listener.Close(); workers.Wait() })
	return "scgi://" + listener.Addr().String()
}

func consumeSCGIRequest(conn net.Conn) error {
	reader := bufio.NewReader(conn)
	raw, err := reader.ReadString(':')
	if err != nil {
		return err
	}
	n, err := strconv.Atoi(strings.TrimSuffix(raw, ":"))
	if err != nil || n < 1 || n > 4096 {
		return fmt.Errorf("invalid netstring length")
	}
	header := make([]byte, n+1)
	if _, err := io.ReadFull(reader, header); err != nil {
		return err
	}
	fields := bytes.Split(header[:n], []byte{0})
	if header[n] != ',' || len(fields) < 3 || string(fields[0]) != "CONTENT_LENGTH" {
		return fmt.Errorf("invalid SCGI request header")
	}
	bodyLen, err := strconv.Atoi(string(fields[1]))
	if err != nil || bodyLen < 0 {
		return fmt.Errorf("invalid CONTENT_LENGTH")
	}
	_, err = io.CopyN(io.Discard, reader, int64(bodyLen))
	return err
}

func FuzzSCGIResponse(f *testing.F) {
	for _, data := range []string{
		"Status: 200 OK\r\nContent-Type: text/xml\r\nContent-Length: 2\r\n\r\nok",
		"Content-Type: application/json\n\n{}", "", "Content-Length: 7\n\nshort",
	} {
		f.Add([]byte(data))
	}
	f.Fuzz(func(t *testing.T, data []byte) {
		status, body, err := readSCGIResponse(bytes.NewReader(data), 4<<10)
		if err == nil && (status < 0 || status > 65535 || len(body) > 4<<10) {
			t.Fatal("response exceeded accepted bounds")
		}
	})
}
