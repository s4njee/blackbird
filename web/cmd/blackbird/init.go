package main

import (
	"bufio"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"golang.org/x/term"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/config"
)

const initUsage = "usage: blackbird init [--config PATH] [--downloads DIR] [--port N] [--listen ADDR] [--user NAME] [--password-stdin] [--force]"

// runInit writes a first config.toml and the first user (plan E35.2). In a
// terminal it asks for what the flags don't give; otherwise it takes the
// flags and defaults, and without --user leaves the server's one-time setup
// link to create the first account.
func runInit(args []string, stdin io.Reader, stdout, stderr io.Writer) error {
	flags := flag.NewFlagSet("init", flag.ContinueOnError)
	flags.SetOutput(stderr)
	path := flags.String("config", "", "where to write config.toml (default: the standard location)")
	downloads := flags.String("downloads", "", "folder torrents download to (default ~/Downloads)")
	port := flags.Int("port", 0, "listening port for peers (default 51413)")
	listen := flags.String("listen", "", "address the console listens on (default 127.0.0.1:8080)")
	user := flags.String("user", "", "name of the first user")
	fromStdin := flags.Bool("password-stdin", false, "read the first user's password from standard input")
	force := flags.Bool("force", false, "replace an existing config.toml")
	if err := flags.Parse(args); err != nil {
		return err
	}
	if flags.NArg() != 0 {
		return errors.New(initUsage)
	}
	if *path == "" {
		var err error
		if *path, err = config.DefaultPath(); err != nil {
			return err
		}
	}
	if _, err := os.Stat(*path); err == nil && !*force {
		return fmt.Errorf("%s already exists; edit it, or pass --force to start over", *path)
	}

	file, isFile := stdin.(*os.File)
	interactive := !*fromStdin && isFile && term.IsTerminal(int(file.Fd()))
	reader := bufio.NewReader(stdin)
	ask := func(question, current, fallback string) (string, error) {
		if current != "" || !interactive {
			return orDefault(current, fallback), nil
		}
		fmt.Fprintf(stderr, "%s [%s]: ", question, fallback)
		line, err := reader.ReadString('\n')
		if err != nil && !errors.Is(err, io.EOF) {
			return "", err
		}
		return orDefault(strings.TrimSpace(line), fallback), nil
	}

	home, _ := os.UserHomeDir()
	answer, err := ask("Download torrents to", *downloads, filepath.Join(home, "Downloads"))
	if err != nil {
		return err
	}
	*downloads = expandHome(answer, home)
	portText, err := ask("Listening port for peers (forward it on your router)", portString(*port), "51413")
	if err != nil {
		return err
	}
	if *port, err = strconv.Atoi(portText); err != nil {
		return fmt.Errorf("port %q is not a number", portText)
	}
	if *listen, err = ask("Console address (127.0.0.1 is this machine only)", *listen, "127.0.0.1:8080"); err != nil {
		return err
	}
	if *user, err = ask("Name of the first user", *user, map[bool]string{true: "admin", false: ""}[interactive]); err != nil {
		return err
	}

	var password string
	if *user != "" {
		if interactive {
			password, err = readPassword(file, stderr, false)
		} else {
			password, err = readPassword(reader, stderr, true)
		}
		if err != nil {
			return err
		}
	}

	text := configText(*downloads, *port, *listen)
	if err := os.MkdirAll(filepath.Dir(*path), 0o700); err != nil {
		return err
	}
	if err := os.WriteFile(*path, []byte(text), 0o600); err != nil {
		return err
	}
	cfg, err := config.Load(*path)
	if err != nil {
		os.Remove(*path)
		return fmt.Errorf("those settings don't work: %w", err)
	}
	if *user != "" {
		users, err := auth.OpenUsers(cfg.Auth.UsersFile)
		if err == nil {
			err = users.Add(*user, password)
		}
		if err != nil {
			os.Remove(*path) // so init can simply run again
			return err
		}
	}
	fmt.Fprintf(stdout, "Wrote %s.\n", *path)
	if *user != "" {
		fmt.Fprintf(stdout, "Added user %s.\n", *user)
	}

	fmt.Fprintf(stdout, "\nStart Blackbird with:\n\n  blackbird serve\n\nthen open %s", consoleURL(cfg.Listen))
	if *user == "" {
		fmt.Fprint(stdout, " and follow the setup link it prints to create the first user")
	}
	fmt.Fprintf(stdout, ".\nTorrents download to %s. Forward port %d to this machine for the best speeds.\n", cfg.Rtorrent.Downloads, cfg.Rtorrent.Port)
	return nil
}

func orDefault(value, fallback string) string {
	if value == "" {
		return fallback
	}
	return value
}

func portString(port int) string {
	if port == 0 {
		return ""
	}
	return strconv.Itoa(port)
}

func expandHome(path, home string) string {
	if path == "~" || strings.HasPrefix(path, "~/") {
		return filepath.Join(home, strings.TrimPrefix(path, "~"))
	}
	if abs, err := filepath.Abs(path); err == nil {
		return abs
	}
	return path
}

// configText is the config.toml init writes: only what was asked, with
// pointers to the rest.
func configText(downloads string, port int, listen string) string {
	return fmt.Sprintf(`# Written by blackbird init on %s. Every setting is described in the web
# server guide (web/README.md). Blackbird runs its own rtorrent; to use one you
# run yourself instead, add a [daemon] section with its url.

# The console's address. 127.0.0.1 keeps it on this machine; to reach it from
# elsewhere, put a TLS reverse proxy in front or set [tls].
listen = %s

[rtorrent]
# Where torrents download to, and the peer port to forward on your router.
downloads = %s
port = %d
`, time.Now().Format("2006-01-02"), strconv.Quote(listen), strconv.Quote(downloads), port)
}

// consoleURL is the address to open for a listen address.
func consoleURL(listen string) string {
	host, port, err := net.SplitHostPort(listen)
	if err != nil {
		return "http://" + listen
	}
	if host == "" || host == "0.0.0.0" || host == "::" {
		if name, err := os.Hostname(); err == nil {
			host = name
		} else {
			host = "localhost"
		}
	}
	return "http://" + net.JoinHostPort(host, port)
}
