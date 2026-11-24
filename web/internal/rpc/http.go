package rpc

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"crypto/tls"
	"crypto/x509"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
)

// HTTPOptions configures transport trust and the source of basic-auth credentials.
// A fingerprint pins the leaf certificate and is an alternative to CA validation.
type HTTPOptions struct {
	Username     string
	PasswordFile string
	PasswordEnv  string
	CAFile       string
	PinSHA256    string
}

type httpTransport struct {
	endpoint Endpoint
	client   *http.Client
	auth     func(*http.Request)
}

func newHTTPTransport(endpoint Endpoint, options HTTPOptions) (*httpTransport, error) {
	if endpoint.scheme != "https" && (options.CAFile != "" || options.PinSHA256 != "") {
		return nil, errors.New("CA files and certificate pins require an HTTPS daemon URL")
	}
	tlsConfig, err := httpTLSConfig(options)
	if err != nil {
		return nil, err
	}
	password, err := httpPassword(options)
	if err != nil {
		return nil, err
	}
	tr := &http.Transport{
		TLSClientConfig:        tlsConfig,
		MaxIdleConns:           4,
		MaxIdleConnsPerHost:    4,
		IdleConnTimeout:        90 * time.Second,
		MaxResponseHeaderBytes: maxSCGIHeader,
		DisableCompression:     true,
	}
	client := &http.Client{
		Transport:     tr,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	t := &httpTransport{endpoint: endpoint, client: client}
	if options.Username != "" {
		t.auth = func(r *http.Request) { r.SetBasicAuth(options.Username, password) }
	}
	return t, nil
}

func httpPassword(options HTTPOptions) (string, error) {
	if options.PasswordFile != "" && options.PasswordEnv != "" {
		return "", errors.New("choose either a password file or a password environment variable")
	}
	if strings.Contains(options.Username, ":") {
		return "", errors.New("HTTP basic-auth usernames cannot contain a colon")
	}
	if options.Username == "" && (options.PasswordEnv != "" || options.PasswordFile != "") {
		return "", errors.New("a daemon username is required with a password source")
	}
	if options.PasswordEnv != "" {
		if value, ok := os.LookupEnv(options.PasswordEnv); ok {
			return value, nil
		}
		return "", fmt.Errorf("daemon password environment variable %q is unset", options.PasswordEnv)
	}
	if options.PasswordFile == "" {
		return "", nil
	}
	file, err := os.Open(options.PasswordFile)
	if err != nil {
		return "", fmt.Errorf("read daemon password file: %w", err)
	}
	defer file.Close()
	const maxPassword = 64 << 10
	raw, err := io.ReadAll(io.LimitReader(file, maxPassword+1))
	if err != nil {
		return "", fmt.Errorf("read daemon password file: %w", err)
	}
	if len(raw) > maxPassword {
		return "", errors.New("daemon password file exceeds 64 KiB")
	}
	return strings.TrimRight(string(raw), "\r\n"), nil
}

var errPinMismatch = errors.New("certificate fingerprint does not match the pin")

func httpTLSConfig(options HTTPOptions) (*tls.Config, error) {
	conf := &tls.Config{MinVersion: tls.VersionTLS12}
	if options.PinSHA256 != "" {
		if options.CAFile != "" {
			return nil, errors.New("choose either a custom CA file or a certificate pin")
		}
		pin, err := hex.DecodeString(strings.ReplaceAll(options.PinSHA256, ":", ""))
		if err != nil || len(pin) != sha256.Size {
			return nil, errors.New("certificate fingerprint must be 64 hex digits")
		}
		// The pin is the trust anchor for this route. TLS still verifies the
		// handshake signature against the peer certificate's public key.
		conf.InsecureSkipVerify = true
		conf.VerifyConnection = func(state tls.ConnectionState) error {
			if len(state.PeerCertificates) == 0 {
				return errPinMismatch
			}
			got := sha256.Sum256(state.PeerCertificates[0].Raw)
			if subtle.ConstantTimeCompare(got[:], pin) != 1 {
				return errPinMismatch
			}
			return nil
		}
	} else if options.CAFile != "" {
		pem, err := os.ReadFile(options.CAFile)
		if err != nil {
			return nil, fmt.Errorf("read daemon CA file: %w", err)
		}
		roots, err := x509.SystemCertPool()
		if err != nil {
			return nil, fmt.Errorf("load system CA certificates: %w", err)
		}
		if !roots.AppendCertsFromPEM(pem) {
			return nil, errors.New("daemon CA file contains no usable certificates")
		}
		conf.RootCAs = roots
	}
	return conf, nil
}

func (t *httpTransport) post(ctx context.Context, body []byte, contentType string) ([]byte, error) {
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, t.endpoint.httpURL.String(), bytes.NewReader(body))
	if err != nil {
		return nil, errors.New("invalid HTTP RPC request")
	}
	request.Header.Set("Content-Type", contentType)
	request.Header.Set("Accept", "*/*")
	if t.auth != nil {
		t.auth(request)
	}
	response, err := t.client.Do(request)
	if err != nil {
		var urlErr *url.Error
		if errors.As(err, &urlErr) {
			err = urlErr.Err
		}
		return nil, classifyHTTPError(t.endpoint, err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return nil, unexpectedStatus(t.endpoint, response.StatusCode)
	}
	if response.ContentLength > MaxBody {
		return nil, &TransportError{Kind: NotRtorrent, Endpoint: t.endpoint, Detail: "HTTP response exceeds the 1 GiB limit"}
	}
	payload, err := io.ReadAll(io.LimitReader(response.Body, MaxBody+1))
	if err != nil {
		return nil, &TransportError{Kind: Interrupted, Endpoint: t.endpoint, Detail: "the connection closed inside its HTTP body", Err: err}
	}
	if len(payload) > MaxBody {
		return nil, &TransportError{Kind: NotRtorrent, Endpoint: t.endpoint, Detail: "HTTP response exceeds the 1 GiB limit"}
	}
	return payload, nil
}

func classifyHTTPError(endpoint Endpoint, err error) error {
	var certificate *tls.CertificateVerificationError
	var record tls.RecordHeaderError
	var alert tls.AlertError
	switch {
	case errors.As(err, &certificate), errors.As(err, &record), errors.As(err, &alert), errors.Is(err, errPinMismatch):
		return &TransportError{Kind: TLSFailure, Endpoint: endpoint, Detail: err.Error(), Err: err}
	case errors.Is(err, io.EOF), errors.Is(err, io.ErrUnexpectedEOF):
		return &TransportError{Kind: Interrupted, Endpoint: endpoint, Detail: "the HTTP connection closed before its response", Err: err}
	case strings.Contains(err.Error(), "malformed HTTP"), strings.Contains(err.Error(), "net/http: HTTP/1.x"):
		return &TransportError{Kind: NotRtorrent, Endpoint: endpoint, Detail: "malformed HTTP response"}
	default:
		return err
	}
}
