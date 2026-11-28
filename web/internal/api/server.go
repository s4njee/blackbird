// Package api serves the web console: HTTP routes, security headers and the
// server lifecycle.
package api

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"time"

	"rstorrent/web/internal/config"
	"rstorrent/web/ui"
)

// authImplemented is false until sign-in exists (E15.2). Until then the server
// behaves like --no-auth, which the security model only allows on loopback.
const authImplemented = false

// ErrExposed refuses a network-reachable listener while there is no sign-in.
var ErrExposed = errors.New("this build has no sign-in yet, so it only listens on loopback addresses such as 127.0.0.1:8080")

// contentSecurityPolicy allows only same-origin resources: no inline script
// or style, no framing, no plugins. Solid templates must use classes, not
// literal style="" attributes; dynamic styles go through the CSSOM.
const contentSecurityPolicy = "default-src 'none'; script-src 'self'; style-src 'self'; " +
	"img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; " +
	"base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'"

// Handler returns every route, mounted below cfg.BasePath, with security headers.
func Handler(cfg config.Config) http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("Cache-Control", "no-store")
		io.WriteString(w, "ok\n")
	})
	ui.Register(mux, cfg.BasePath)
	return securityHeaders(mount(cfg.BasePath, mux))
}

// mount serves inner below base. The bare base redirects to base + "/".
func mount(base string, inner http.Handler) http.Handler {
	if base == "" {
		return inner
	}
	outer := http.NewServeMux()
	outer.Handle(base+"/", http.StripPrefix(base, inner))
	outer.HandleFunc(base, func(w http.ResponseWriter, r *http.Request) {
		target := base + "/"
		if r.URL.RawQuery != "" {
			target += "?" + r.URL.RawQuery
		}
		http.Redirect(w, r, target, http.StatusTemporaryRedirect)
	})
	return outer
}

func securityHeaders(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h := w.Header()
		h.Set("Content-Security-Policy", contentSecurityPolicy)
		h.Set("X-Content-Type-Options", "nosniff")
		h.Set("Referrer-Policy", "no-referrer")
		h.Set("X-Frame-Options", "DENY")
		h.Set("Cross-Origin-Opener-Policy", "same-origin")
		h.Set("Cross-Origin-Resource-Policy", "same-origin")
		h.Set("Permissions-Policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=()")
		if r.TLS != nil {
			h.Set("Strict-Transport-Security", "max-age=31536000")
		}
		next.ServeHTTP(w, r)
	})
}

// CheckListen reports whether Serve would refuse cfg.Listen.
func CheckListen(cfg config.Config) error {
	if !cfg.Loopback() && !authImplemented {
		return fmt.Errorf("listen %s: %w", cfg.Listen, ErrExposed)
	}
	return nil
}

// Serve listens on cfg.Listen until ctx ends, then drains requests.
func Serve(ctx context.Context, cfg config.Config, logger *slog.Logger) error {
	if err := CheckListen(cfg); err != nil {
		return err
	}
	for _, warning := range cfg.Warnings() {
		logger.Warn(warning)
	}

	var sockets net.ListenConfig
	listener, err := sockets.Listen(ctx, "tcp", cfg.Listen)
	if err != nil {
		return fmt.Errorf("listen: %w", err)
	}
	server := &http.Server{
		Handler:           Handler(cfg),
		ReadHeaderTimeout: 5 * time.Second,
		IdleTimeout:       60 * time.Second,
		ErrorLog:          slog.NewLogLogger(logger.Handler(), slog.LevelError),
	}
	scheme := "http"
	if cfg.TLS.Enabled() {
		scheme = "https"
		server.TLSConfig = &tls.Config{MinVersion: tls.VersionTLS12}
	}

	logger.Info("HTTP server listening", "address", listener.Addr().String(),
		"scheme", scheme, "base_path", cfg.BasePath+"/")
	done := make(chan error, 1)
	go func() {
		if cfg.TLS.Enabled() {
			done <- server.ServeTLS(listener, cfg.TLS.Cert, cfg.TLS.Key)
		} else {
			done <- server.Serve(listener)
		}
	}()

	select {
	case err := <-done:
		if !errors.Is(err, http.ErrServerClosed) {
			return fmt.Errorf("serve HTTP: %w", err)
		}
	case <-ctx.Done():
		logger.Debug("draining HTTP requests")
		shutdown, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if err := server.Shutdown(shutdown); err != nil {
			return fmt.Errorf("shut down HTTP server: %w", err)
		}
		<-done
	}
	logger.Info("HTTP server stopped")
	return nil
}
