package main

import (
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

	"rstorrent/web/internal/api"
	"rstorrent/web/internal/config"
)

// Release builds can set version with -ldflags '-X main.version=...'.
var version = "dev"

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	err := run(ctx, os.Args[1:], os.Stdout, os.Stderr)
	stop()
	if err != nil && !errors.Is(err, flag.ErrHelp) {
		fmt.Fprintf(os.Stderr, "rstorrent-web: %v\n", err)
		os.Exit(1)
	}
}

const usage = `Usage:
  rstorrent-web serve [--config PATH] [--dev] [--no-auth]
  rstorrent-web config check [--config PATH]
  rstorrent-web user add|passwd|remove|list [NAME] [--config PATH] [--password-stdin]
  rstorrent-web rpc [--url ENDPOINT] call|list|stats|bench [options]
  rstorrent-web version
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
		_, err := fmt.Fprintf(stdout, "rstorrent-web %s\n", version)
		return err
	case "config":
		if len(args) < 2 || args[1] != "check" {
			return errors.New("usage: rstorrent-web config check [--config PATH]")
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
