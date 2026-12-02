package main

import (
	"cmp"
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"os"
	"os/signal"
	"syscall"

	"golang.org/x/term"

	"blackbird/web/internal/api"
	"blackbird/web/internal/config"
	managed "blackbird/web/internal/daemon"
)

// Release builds can set version with -ldflags '-X main.version=...'.
var version = "dev"

func main() {
	// Files from before the rename (E33.2), copied once to the new folders.
	for _, line := range config.MigrateFolders() {
		fmt.Fprintf(os.Stderr, "blackbird: %s\n", line)
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	err := run(ctx, os.Args[1:], os.Stdout, os.Stderr)
	stop()
	if err != nil && !errors.Is(err, flag.ErrHelp) {
		fmt.Fprintf(os.Stderr, "blackbird: %v\n", err)
		os.Exit(1)
	}
}

const usage = `Usage:
  blackbird init [--downloads DIR] [--port N] [--listen ADDR] [--user NAME] [--password-stdin] [--config PATH] [--force]
  blackbird serve [--config PATH] [--dev] [--no-auth]
  blackbird service install|uninstall [--config PATH] [--no-start] [--print]
  blackbird config check [--config PATH]
  blackbird user add|passwd|remove|list [NAME] [--config PATH] [--password-stdin]
  blackbird rpc [--url ENDPOINT] call|list|stats|bench [options]
  blackbird version
`

func run(ctx context.Context, args []string, stdout, stderr io.Writer) error {
	if len(args) == 0 {
		fmt.Fprint(stderr, usage)
		return errors.New("a command is required")
	}

	switch args[0] {
	case "-h", "--help", "help":
		fmt.Fprint(stdout, usage)
		return nil
	case "version":
		if len(args) != 1 {
			return errors.New("version takes no arguments")
		}
		if _, err := fmt.Fprintf(stdout, "blackbird %s\n", version); err != nil {
			return err
		}
		// The bundled rtorrent is GPL software: say which one and where its source is (E36.1).
		if binary, err := managed.FindBinary(""); err == nil {
			fmt.Fprintf(stdout, "rtorrent %s at %s\n", cmp.Or(managed.Version(binary), "(unknown version)"), binary)
			_, err = fmt.Fprintln(stdout, "rtorrent is GPL-2.0-or-later; the source of the bundled build is published with each Blackbird release (rtorrent-source-*.tar.gz)")
			return err
		}
		_, err := fmt.Fprintln(stdout, "rtorrent: none found (Blackbird uses [daemon] url, or install the bundled one)")
		return err
	case "config":
		if len(args) < 2 || args[1] != "check" {
			return errors.New("usage: blackbird config check [--config PATH]")
		}

		flags := flag.NewFlagSet("config check", flag.ContinueOnError)
		flags.SetOutput(stderr)
		path := flags.String("config", "", "path to config.toml")
		if err := flags.Parse(args[2:]); err != nil {
			return err
		}
		if flags.NArg() != 0 {
			return errors.New("config check takes no positional arguments")
		}
		cfg, err := config.Load(*path)
		if err != nil {
			return err
		}
		for _, warning := range cfg.Warnings() {
			fmt.Fprintf(stdout, "warning: %s\n", warning)
		}
		_, err = fmt.Fprintln(stdout, "Configuration is valid.")
		return err
	case "serve":
		flags := flag.NewFlagSet("serve", flag.ContinueOnError)
		flags.SetOutput(stderr)
		path := flags.String("config", "", "path to config.toml")
		dev := flags.Bool("dev", false, "enable debug logging")
		noAuth := flags.Bool("no-auth", false, "turn sign-in off (loopback addresses only)")
		if err := flags.Parse(args[1:]); err != nil {
			return err
		}
		if flags.NArg() != 0 {
			return errors.New("serve takes no positional arguments")
		}
		cfg, err := config.Load(*path)
		if err != nil {
			return err
		}

		return api.Serve(ctx, cfg, newLogger(stderr, *dev), api.Options{Version: version, NoAuth: *noAuth})
	case "init":
		return runInit(args[1:], os.Stdin, stdout, stderr)
	case "service":
		return runService(args[1:], stdout, stderr)
	case "user":
		return runUser(args[1:], os.Stdin, stdout, stderr)
	case "rpc":
		return runRPC(ctx, args[1:], stdout, stderr)
	default:
		return fmt.Errorf("unknown command %q (see --help)", args[0])
	}
}

func newLogger(output io.Writer, dev bool) *slog.Logger {
	options := &slog.HandlerOptions{}
	if dev {
		options.Level = slog.LevelDebug
	}
	if file, ok := output.(*os.File); ok && term.IsTerminal(int(file.Fd())) {
		return slog.New(slog.NewTextHandler(output, options))
	}
	return slog.New(slog.NewJSONHandler(output, options))
}
