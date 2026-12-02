package main

import (
	"bytes"
	"encoding/xml"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"

	"blackbird/web/internal/config"
)

const serviceUsage = "usage: blackbird service install|uninstall [--config PATH] [--no-start] [--print]"

// launchdLabel names the macOS agent.
const launchdLabel = "local.blackbird"

// runService installs Blackbird as a service that starts at login (plan
// E35.3): a systemd user unit on Linux, a launchd agent on macOS.
func runService(args []string, stdout, stderr io.Writer) error {
	if len(args) == 0 || (args[0] != "install" && args[0] != "uninstall") {
		return errors.New(serviceUsage)
	}
	command := args[0]
	flags := flag.NewFlagSet("service "+command, flag.ContinueOnError)
	flags.SetOutput(stderr)
	path := flags.String("config", "", "config.toml for the service (default: the standard location)")
	noStart := flags.Bool("no-start", false, "write the service file without enabling or starting it")
	printOnly := flags.Bool("print", false, "print the service file instead of installing it")
	if err := flags.Parse(args[1:]); err != nil {
		return err
	}
	if flags.NArg() != 0 {
		return errors.New(serviceUsage)
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return err
	}
	kind, file := serviceFile(runtime.GOOS, home)
	if kind == "" {
		return fmt.Errorf("blackbird service supports Linux (systemd) and macOS (launchd), not %s", runtime.GOOS)
	}

	if command == "uninstall" {
		if !*noStart {
			for _, step := range stopCommands(kind, file) {
				_ = exec.Command(step[0], step[1:]...).Run() // already stopped is fine
			}
		}
		if err := os.Remove(file); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
		_, err := fmt.Fprintf(stdout, "Removed %s. Config, state and downloads are left alone.\n", file)
		return err
	}

	binary, err := os.Executable()
	if err != nil {
		return err
	}
	if resolved, err := filepath.EvalSymlinks(binary); err == nil {
		binary = resolved
	}
	if *path == "" {
		if *path, err = config.DefaultPath(); err != nil {
			return err
		}
	}
	if *path, err = filepath.Abs(*path); err != nil {
		return err
	}
	if _, err := config.Load(*path); err != nil {
		return fmt.Errorf("the service would fail to start: %w (run blackbird init first?)", err)
	}
	var text string
	if kind == "systemd" {
		text = systemdUnit(binary, *path)
	} else {
		text = launchdPlist(binary, *path, filepath.Join(home, "Library", "Logs", "blackbird.log"))
	}
	if *printOnly {
		_, err := io.WriteString(stdout, text)
		return err
	}
	if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(file, []byte(text), 0o644); err != nil {
		return err
	}
	fmt.Fprintf(stdout, "Wrote %s.\n", file)
	if *noStart {
		return nil
	}
	for _, step := range startCommands(kind, file) {
		cmd := exec.Command(step[0], step[1:]...)
		cmd.Stdout, cmd.Stderr = stdout, stderr
		if err := cmd.Run(); err != nil {
			return fmt.Errorf("%s: %w", strings.Join(step, " "), err)
		}
	}
	if kind == "systemd" {
		fmt.Fprintf(stdout, "Blackbird is running and starts when you log in. Logs: journalctl --user -u blackbird\n"+
			"On a machine nobody logs in to, also run: sudo loginctl enable-linger %s\n", os.Getenv("USER"))
	} else {
		fmt.Fprintln(stdout, "Blackbird is running and starts when you log in. Logs: ~/Library/Logs/blackbird.log")
	}
	return nil
}

// serviceFile is where the service definition goes on this platform.
func serviceFile(goos, home string) (kind, path string) {
	switch goos {
	case "linux":
		base := os.Getenv("XDG_CONFIG_HOME")
		if !filepath.IsAbs(base) {
			base = filepath.Join(home, ".config")
		}
		return "systemd", filepath.Join(base, "systemd", "user", "blackbird.service")
	case "darwin":
		return "launchd", filepath.Join(home, "Library", "LaunchAgents", launchdLabel+".plist")
	}
	return "", ""
}

func startCommands(kind, file string) [][]string {
	if kind == "systemd" {
		return [][]string{{"systemctl", "--user", "daemon-reload"}, {"systemctl", "--user", "enable", "--now", "blackbird.service"}}
	}
	return [][]string{{"launchctl", "bootstrap", "gui/" + fmt.Sprint(os.Getuid()), file}}
}

func stopCommands(kind, file string) [][]string {
	if kind == "systemd" {
		return [][]string{{"systemctl", "--user", "disable", "--now", "blackbird.service"}}
	}
	return [][]string{{"launchctl", "bootout", "gui/" + fmt.Sprint(os.Getuid()) + "/" + launchdLabel}}
}

// systemdUnit runs `blackbird serve` as a user service. Stopping sends
// SIGTERM, which stops the managed rtorrent cleanly (ADR-0014), within the
// timeout.
func systemdUnit(binary, configPath string) string {
	return fmt.Sprintf(`# Written by blackbird service install.
[Unit]
Description=Blackbird: web console and rtorrent
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=%s serve --config %s
Restart=on-failure
RestartSec=5
TimeoutStopSec=45

[Install]
WantedBy=default.target
`, systemdQuote(binary), systemdQuote(configPath))
}

func systemdQuote(s string) string {
	if strings.ContainsAny(s, " \t\"'\\") {
		return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(s) + `"`
	}
	return s
}

// launchdPlist runs `blackbird serve` at login and restarts it if it fails.
func launchdPlist(binary, configPath, logPath string) string {
	escape := func(s string) string {
		var b bytes.Buffer
		_ = xml.EscapeText(&b, []byte(s))
		return b.String()
	}
	return fmt.Sprintf(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- Written by blackbird service install. -->
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>%s</string>
	<key>ProgramArguments</key>
	<array>
		<string>%s</string>
		<string>serve</string>
		<string>--config</string>
		<string>%s</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>ExitTimeOut</key>
	<integer>45</integer>
	<key>StandardOutPath</key>
	<string>%s</string>
	<key>StandardErrorPath</key>
	<string>%s</string>
</dict>
</plist>
`, launchdLabel, escape(binary), escape(configPath), escape(logPath), escape(logPath))
}
