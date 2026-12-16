// Package api serves the web console: HTTP routes, security headers and the
// server lifecycle.
package api

import (
	"context"
	"crypto/rand"
	"crypto/tls"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"path/filepath"
	"strconv"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"blackbird/web/internal/accounting"
	"blackbird/web/internal/auth"
	"blackbird/web/internal/automation"
	"blackbird/web/internal/config"
	managed "blackbird/web/internal/daemon"
	"blackbird/web/internal/detail"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/hub"
	"blackbird/web/internal/meta"
	"blackbird/web/internal/rpc"
	"blackbird/web/internal/support"
	"blackbird/web/protocol"
	"blackbird/web/ui"
)

// ErrNoAuthExposed refuses --no-auth on an address other machines can reach.
var ErrNoAuthExposed = errors.New("--no-auth only works on loopback addresses such as 127.0.0.1:8080")

// contentSecurityPolicy allows only same-origin resources: no inline script
// or style, no framing, no plugins. Solid templates must use classes, not
// literal style="" attributes; dynamic styles go through the CSSOM.
const contentSecurityPolicy = "default-src 'none'; script-src 'self'; style-src 'self'; " +
	"img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; " +
	"base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'"

type Options struct {
	Version string
	// NoAuth turns sign-in off. Only allowed on loopback.
	NoAuth bool
}

// Server is one web console: its configuration, sign-in and routes.
type Server struct {
	rss                    *rssState
	disk                   diskMonitor
	scheduleMu             sync.Mutex
	cfg                    config.Config
	opts                   Options
	log                    *slog.Logger
	journal                *support.Journal
	accounting             *accounting.Ledger
	accountWake            chan struct{}
	accountConnection      atomic.Uint64
	accountTried           bool
	accountTriedGeneration uint64
	accountHadMarker       bool
	accountSession         string
	users                  *auth.Users
	sessions               *auth.Sessions
	auth                   *auth.Service
	daemon                 *daemon // nil without [daemon] url
	// rtorrent supervises the rtorrent Blackbird runs itself (E35.1); nil
	// when [daemon] url points at another one.
	rtorrent    *managed.Supervisor
	rtorrentCfg managed.Config
	source      hub.Source
	hub         *hub.Hub
	idem        *idempotency
	roots       fsops.Roots
	moveMu      sync.Mutex
	state       *stateStore
	// meta reads .torrent details from rtorrent's session folder (E30.1).
	meta *meta.Reader
	// automation runs the server's own rules (E28.2); nil without a daemon.
	automation *automation.Runner
	extract    *extraction
	// ratioCache holds rtorrent's ratio group settings for the share limits.
	ratioCache ratioGroupCache
	limitsRule *automation.ShareLimits
	// downloads bounds each user's data downloads (E32.1).
	downloads  downloadLimiter
	mediaSlots chan struct{}
	prefs      *prefsStore
	observer   observer
	handler    http.Handler
}

func New(cfg config.Config, logger *slog.Logger, opts Options) (*Server, error) {
	if opts.NoAuth && !cfg.Loopback() {
		return nil, fmt.Errorf("listen %s: %w", cfg.Listen, ErrNoAuthExposed)
	}
	if logger == nil {
		logger = slog.New(slog.DiscardHandler)
	}
	if opts.Version == "" {
		opts.Version = "dev"
	}
	users, err := auth.OpenUsers(cfg.Auth.UsersFile)
	if err != nil {
		return nil, err
	}
	sessions, err := auth.OpenSessions(cfg.Auth.SessionsFile, cfg.Auth.SessionIdle.Std(), cfg.Auth.SessionMax.Std())
	if err != nil {
		return nil, err
	}
	state, err := openState(cfg.StateFile)
	if err != nil {
		return nil, err
	}
	extraction, err := openExtraction(cfg.StateFile + ".extract.json")
	if err != nil {
		return nil, err
	}
	journal := support.Open(cfg.StateFile + ".system-log")
	logger = slog.New(support.Capture(logger.Handler(), journal))
	rss, err := openRSS(cfg.StateFile + ".rss.json")
	if err != nil {
		return nil, err
	}
	s := &Server{
		disk:       newDiskMonitor(),
		mediaSlots: make(chan struct{}, 2),
		cfg:        cfg, opts: opts, log: logger, rss: rss, journal: journal, accountWake: make(chan struct{}, 1), accountSession: rand.Text(), users: users, sessions: sessions, idem: newIdempotency(),
		roots: fsops.NewRoots(cfg.DownloadRoots), state: state, extract: extraction,
		prefs: &prefsStore{path: filepath.Join(filepath.Dir(cfg.Auth.UsersFile), "prefs.json")},
	}
	s.auth = auth.New(auth.Options{
		Users: users, Sessions: sessions, Proxies: cfg.Proxies, TrustedHeader: cfg.Auth.TrustedHeader,
		NoAuth: opts.NoAuth, BasePath: cfg.BasePath, SessionMax: cfg.Auth.SessionMax.Std(), Logger: logger,
	})

	if err := s.connectDaemon(); err != nil {
		return nil, err
	}
	s.connectAccounting()
	if s.daemon != nil {
		s.daemon.engine.SetQueue(state.queueConfig())
		if stored := state.transferSchedule(); stored != nil {
			schedule, err := engine.NewTransferSchedule(*stored)
			if err != nil {
				return nil, fmt.Errorf("transfer schedule: %w", err)
			}
			s.daemon.engine.SetTransferSchedule(schedule)
		}
		s.limitsRule = &automation.ShareLimits{Settings: state.shareLimits, Group: s.ratioGroup, RemoveData: s.removeDataFor}
		runner, err := automation.New(s.source, automationExecutor{s}, s.daemon.engine.Record, state, automation.Config{Logger: logger}, s.limitsRule, automation.IncompleteMoves{MoveError: s.moveError},
			automation.Watch{Folders: state.watchFolders, Inside: s.insideRoots, Add: s.addWatched, Resolve: s.watchRoute, Report: s.recordWatchImport})
		if err != nil {
			return nil, err
		}
		s.automation = runner
	}
	s.meta = meta.New(cfg.SessionDir, s.sessionPath, logger)
	s.hub = hub.New(s.source, hub.Config{
		ServerVersion: opts.Version, MaxBrowsers: cfg.Live.MaxBrowsers,
		MaxPerUser: cfg.Live.MaxBrowsersPerUser, Roots: cfg.DownloadRoots, Logger: logger,
		Metadata:    func(hash string) detail.Metadata { return metadataOf(s.meta.Peek(hash)) },
		ShareLimits: s.effectiveLimits,
	})

	mux := http.NewServeMux()
	mux.Handle("GET /api/live", s.auth.Require(http.HandlerFunc(s.live)))
	s.routes(mux)
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("Cache-Control", "no-store")
		io.WriteString(w, "ok\n")
	})
	mux.HandleFunc("GET /readyz", s.ready)
	mux.HandleFunc("GET /metrics", s.metrics)
	s.auth.Routes(mux)
	ui.Register(mux, cfg.BasePath)
	s.handler = securityHeaders(mount(cfg.BasePath, mux))
	return s, nil
}

// connectDaemon prepares the engine; Run starts it.
func (s *Server) connectDaemon() error {
	if s.cfg.ManagesRtorrent() {
		if err := s.manageRtorrent(); err != nil {
			return err
		}
	}
	if s.cfg.Daemon.URL == "" {
		s.source = nullSource{}
		return nil
	}
	transport, err := s.cfg.Daemon.Transport("")
	if err != nil {
		return fmt.Errorf("daemon: %w", err)
	}
	protocol, err := rpc.ParseProtocol(s.cfg.Daemon.Protocol)
	if err != nil {
		return fmt.Errorf("daemon: %w", err)
	}
	d := &daemon{transport: transport, protocol: protocol, log: s.log}
	d.engine = engine.New(transport, protocol, engine.Config{
		Intervals: s.cfg.Polling.Intervals(), Logger: s.log,
		QueueOwner: "web:" + rand.Text(), ManageQueueLease: true,
		// The hub exists before Run starts the engine.
		OnUpdate: func(update engine.Update) {
			s.observer.observe(update)
			if update.Connection != nil && update.Connection.Phase == engine.Connected {
				s.accountConnection.Add(1)
				s.nudgeAccounting()
				s.rss.signal()
			}
			if update.Event != nil {
				switch update.Event.Kind {
				case engine.EventAdded, engine.EventCompleted, engine.EventRemoved:
					s.nudgeAccounting()
				}
			}
			if update.Event != nil {
				s.journalEvent(*update.Event)
			}
			s.hub.Handle(update)
			// Engine events (a completion, a command's result) may make a
			// rule due; the runner coalesces nudges.
			if update.Event != nil && s.automation != nil {
				s.automation.Nudge()
			}
		},
	})
	s.daemon, s.source = d, d.engine
	return nil
}

func (s *Server) live(w http.ResponseWriter, r *http.Request) {
	if !s.auth.SameOrigin(r) {
		httpx.Error(w, http.StatusForbidden, "cross-origin request refused")
		return
	}
	principal, _ := auth.PrincipalFrom(r.Context())
	s.hub.Serve(w, r, protocol.User{Name: principal.Name, Role: principal.Role})
}

// Handler returns every route, mounted below the base path, with security headers.
func (s *Server) Handler() http.Handler { return s.handler }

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

// Serve builds a Server and runs it until ctx ends.
func Serve(ctx context.Context, cfg config.Config, logger *slog.Logger, opts Options) error {
	server, err := New(cfg, logger, opts)
	if err != nil {
		return err
	}
	return server.Run(ctx)
}

// Run listens on the configured address until ctx ends, then drains requests.
func (s *Server) Run(ctx context.Context) error {
	for _, warning := range s.cfg.Warnings() {
		s.log.Warn(warning)
	}
	if s.opts.NoAuth {
		s.log.Warn("sign-in is off (--no-auth); anyone who can reach this machine's loopback interface controls rtorrent")
	}

	var sockets net.ListenConfig
	listener, err := sockets.Listen(ctx, "tcp", s.cfg.Listen)
	// The default address taken (another console, another app): try the next few
	// ports rather than not starting (backlog-prod U2.4). The address logged
	// below, and the setup link, say which.
	if err != nil && errors.Is(err, syscall.EADDRINUSE) && s.cfg.Listen == config.DefaultListen {
		host, _, _ := net.SplitHostPort(config.DefaultListen)
		for port := 8081; port <= 8089 && err != nil; port++ {
			listener, err = sockets.Listen(ctx, "tcp", net.JoinHostPort(host, strconv.Itoa(port)))
		}
		if err == nil {
			s.log.Warn("the default address is in use; listening on another port", "taken", config.DefaultListen)
		}
	}
	if err != nil {
		return fmt.Errorf("listen: %w", err)
	}
	server := &http.Server{
		Handler:           s.handler,
		ReadHeaderTimeout: 5 * time.Second,
		IdleTimeout:       60 * time.Second,
		ErrorLog:          slog.NewLogLogger(s.log.Handler(), slog.LevelError),
	}
	scheme := "http"
	if s.cfg.TLS.Enabled() {
		scheme = "https"
		server.TLSConfig = &tls.Config{MinVersion: tls.VersionTLS12}
	}

	s.log.Info("HTTP server listening", "address", listener.Addr().String(),
		"scheme", scheme, "base_path", s.cfg.BasePath+"/")
	if token, ok, err := s.auth.SetupToken(); err != nil {
		listener.Close()
		return err
	} else if ok {
		s.log.Warn("no users yet: open the setup link to create the first account, or run `blackbird user add NAME`",
			"url", s.setupURL(scheme, listener.Addr(), token))
	}

	background, stopBackground := context.WithCancel(context.WithoutCancel(ctx))
	defer stopBackground()
	// The managed rtorrent outlives the other background work, so its
	// settings can be saved after the HTTP server has drained.
	rtorrentCtx, stopRtorrent := context.WithCancel(context.WithoutCancel(ctx))
	defer stopRtorrent()
	rtorrentDone := make(chan struct{})
	if s.rtorrent != nil {
		go func() {
			defer close(rtorrentDone)
			if err := s.rtorrent.Run(rtorrentCtx); err != nil {
				s.log.Error("the managed rtorrent couldn't start", "error", err)
			}
		}()
		go s.runRtorrentSettings(background)
	} else {
		close(rtorrentDone)
	}
	go s.hub.Run(background)
	go s.runDiskSpace(background)
	if s.daemon != nil {
		go func() {
			if err := s.daemon.engine.Run(background); err != nil && !errors.Is(err, context.Canceled) {
				s.log.Error("rtorrent engine stopped", "error", err)
			}
		}()
		go s.runAltSchedule(background)
		go s.runPortCheck(background)
		go s.automation.Run(background)
		go s.runExtraction(background)
		go s.runAccounting(background)
		go s.runRSS(background)
	} else {
		s.log.Warn("no [daemon] url configured and [rtorrent] managed = false; the console shows rtorrent as disconnected")
	}

	done := make(chan error, 1)
	go func() {
		if s.cfg.TLS.Enabled() {
			done <- server.ServeTLS(listener, s.cfg.TLS.Cert, s.cfg.TLS.Key)
		} else {
			done <- server.Serve(listener)
		}
	}()

	var runErr error
	select {
	case err := <-done:
		if !errors.Is(err, http.ErrServerClosed) {
			runErr = fmt.Errorf("serve HTTP: %w", err)
		}
	case <-ctx.Done():
		s.log.Debug("draining HTTP requests")
		shutdown, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if err := server.Shutdown(shutdown); err != nil {
			runErr = fmt.Errorf("shut down HTTP server: %w", err)
		}
		<-done
	}
	if s.rtorrent != nil {
		saveCtx, cancelSave := context.WithTimeout(context.Background(), 5*time.Second)
		s.saveRtorrentSettings(saveCtx)
		cancelSave()
	}
	stopBackground()
	stopRtorrent()
	<-rtorrentDone
	if err := s.sessions.Flush(); err != nil {
		s.log.Error("save sessions", "error", err)
	}
	s.log.Info("HTTP server stopped")
	return runErr
}

func (s *Server) setupURL(scheme string, address net.Addr, token string) string {
	host := address.String()
	if addr, err := netip.ParseAddrPort(host); err == nil && addr.Addr().IsUnspecified() {
		host = netip.AddrPortFrom(netip.MustParseAddr("127.0.0.1"), addr.Port()).String()
	}
	link := url.URL{Scheme: scheme, Host: host, Path: s.cfg.BasePath + "/login", RawQuery: url.Values{"setup": {token}}.Encode()}
	return link.String()
}
