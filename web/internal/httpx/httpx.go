// Package httpx holds the JSON request and response helpers shared by the
// web server's handlers.
package httpx

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"

	"blackbird/web/protocol"
)

// MaxJSONBody caps JSON request bodies. Uploads use multipart instead.
const MaxJSONBody = 1 << 20

// WriteJSON sends value with status. Responses are never cached.
func WriteJSON(w http.ResponseWriter, status int, value any) {
	body, err := json.Marshal(value)
	if err != nil {
		http.Error(w, `{"error":"could not encode the response"}`, http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	w.Write(append(body, '\n'))
}

// Error sends an ErrorResponse.
func Error(w http.ResponseWriter, status int, format string, args ...any) {
	WriteJSON(w, status, protocol.ErrorResponse{Error: fmt.Sprintf(format, args...)})
}

// DecodeJSON reads one JSON object into dst, rejecting unknown fields,
// trailing data and bodies over MaxJSONBody. On failure it has already
// written a 400 or 413 and returns false.
func DecodeJSON(w http.ResponseWriter, r *http.Request, dst any) bool {
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, MaxJSONBody))
	var tooLarge *http.MaxBytesError
	if errors.As(err, &tooLarge) {
		Error(w, http.StatusRequestEntityTooLarge, "the request body is larger than %d bytes", MaxJSONBody)
		return false
	}
	if err != nil {
		Error(w, http.StatusBadRequest, "could not read the request body")
		return false
	}
	if err := Unmarshal(body, dst); err != nil {
		Error(w, http.StatusBadRequest, "invalid request: %v", err)
		return false
	}
	return true
}

// Unmarshal decodes strictly: unknown fields and trailing data are errors.
func Unmarshal(body []byte, dst any) error {
	decoder := json.NewDecoder(bytes.NewReader(body))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(dst); err != nil {
		return err
	}
	if decoder.More() {
		return errors.New("unexpected data after the JSON object")
	}
	return nil
}
