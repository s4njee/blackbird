package rpc

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"strconv"
	"strings"
	"unicode/utf8"
)

const maxSCGIHeader = 64 << 10

func (t *Transport) scgi(ctx context.Context, body []byte, contentType string) ([]byte, error) {
	network := "tcp"
	if t.endpoint.scheme == "unix" {
		network = "unix"
	}
	var dialer net.Dialer
	conn, err := dialer.DialContext(ctx, network, t.endpoint.address)
	if err != nil {
		return nil, err
	}
	defer conn.Close()
	stop := context.AfterFunc(ctx, func() { conn.Close() })
	defer stop()
	if deadline, ok := ctx.Deadline(); ok {
		if err := conn.SetDeadline(deadline); err != nil {
			return nil, err
		}
	}

	buffers := net.Buffers{scgiRequestHeader(len(body), contentType), body}
	if _, err := buffers.WriteTo(conn); err != nil {
		return nil, err
	}
	status, response, err := readSCGIResponse(conn, MaxBody)
	if err != nil {
		var bad *scgiResponseError
		if errors.As(err, &bad) {
			return nil, &TransportError{Kind: bad.kind, Endpoint: t.endpoint, Detail: bad.detail, Err: err}
		}
		return nil, err
	}
	if status != 200 {
		kind := NotRtorrent
		if status == 401 {
			kind = Unauthorized
		}
		return nil, &TransportError{
			Kind: kind, Endpoint: t.endpoint, StatusCode: status, Detail: fmt.Sprintf("HTTP status %d", status),
		}
	}
	return response, nil
}

func scgiRequestHeader(length int, contentType string) []byte {
	header := "CONTENT_LENGTH\x00" + strconv.Itoa(length) +
		"\x00SCGI\x001\x00REQUEST_METHOD\x00POST\x00CONTENT_TYPE\x00" + contentType + "\x00"
	return []byte(strconv.Itoa(len(header)) + ":" + header + ",")
}

type scgiResponseError struct {
	kind   ErrorKind
	detail string
}

func (e *scgiResponseError) Error() string { return e.detail }

func responseError(kind ErrorKind, detail string) error {
	return &scgiResponseError{kind: kind, detail: detail}
}

// readSCGIResponse reads one CGI header block and its body. With no length,
// connection close delimits the response.
func readSCGIResponse(input io.Reader, maxBody int64) (int, []byte, error) {
	reader := bufio.NewReaderSize(input, 16<<10)
	header, err := readSCGIHeader(reader)
	if err != nil {
		return 0, nil, err
	}
	if !utf8.Valid(header) {
		return 0, nil, responseError(NotRtorrent, "non-UTF-8 headers")
	}

	status, length := 200, int64(-1)
	for line := range strings.SplitSeq(string(header), "\n") {
		name, value, ok := strings.Cut(line, ":")
		if !ok {
			continue
		}
		value = strings.TrimSpace(value)
		switch strings.ToLower(name) {
		case "status":
			code, _, _ := strings.Cut(strings.ReplaceAll(value, "\t", " "), " ")
			parsed, err := strconv.ParseUint(code, 10, 16)
			if err != nil {
				return 0, nil, responseError(NotRtorrent, "bad status line")
			}
			status = int(parsed)
		case "content-length":
			parsed, err := strconv.ParseInt(value, 10, 64)
			if err != nil || parsed < 0 || (length >= 0 && length != parsed) {
				return 0, nil, responseError(NotRtorrent, "bad Content-Length")
			}
			length = parsed
		}
	}
	if length > maxBody {
		return 0, nil, responseError(NotRtorrent, fmt.Sprintf("response exceeds the %d-byte limit", maxBody))
	}
	limit := maxBody + 1
	if length >= 0 {
		limit = length
	}
	body, err := io.ReadAll(io.LimitReader(reader, limit))
	if err != nil {
		var ne net.Error
		if errors.As(err, &ne) && ne.Timeout() {
			return 0, nil, err
		}
		return 0, nil, responseError(Interrupted, "the connection closed inside its body")
	}
	if int64(len(body)) > maxBody {
		return 0, nil, responseError(NotRtorrent, fmt.Sprintf("response exceeds the %d-byte limit", maxBody))
	}
	if length >= 0 && int64(len(body)) != length {
		return 0, nil, responseError(Interrupted, fmt.Sprintf("the response was cut off (%d of %d bytes)", len(body), length))
	}
	return status, body, nil
}

func readSCGIHeader(reader *bufio.Reader) ([]byte, error) {
	var header []byte
	lineStart := 0
	for {
		part, err := reader.ReadSlice('\n')
		if len(header)+len(part) > maxSCGIHeader {
			return nil, responseError(NotRtorrent, "SCGI headers exceed the 64 KiB limit")
		}
		header = append(header, part...)
		switch {
		case err == nil:
			line := header[lineStart:]
			if bytes.Equal(line, []byte("\n")) || bytes.Equal(line, []byte("\r\n")) {
				return header[:lineStart], nil
			}
			lineStart = len(header)
		case errors.Is(err, bufio.ErrBufferFull):
			continue
		case errors.Is(err, io.EOF):
			return nil, incompleteSCGIHeader(header)
		default:
			return nil, err
		}
	}
}

func incompleteSCGIHeader(raw []byte) error {
	if len(raw) == 0 {
		return responseError(Interrupted, "the connection closed without a response")
	}
	lines := bytes.Split(bytes.TrimRight(raw, "\r\n"), []byte("\n"))
	// A final partial line is expected on a dropped connection. A foreign
	// banner such as SSH has no valid CGI header name even in its first line.
	for _, line := range lines[:max(1, len(lines)-1)] {
		name, _, ok := bytes.Cut(line, []byte(":"))
		if !ok || len(name) == 0 || bytes.IndexFunc(name, func(c rune) bool {
			return !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-')
		}) >= 0 {
			return responseError(NotRtorrent, "no header terminator")
		}
	}
	return responseError(Interrupted, "the response was cut off in its headers")
}
