// Package extract materializes ZIP and RAR data in a private staging directory
// before publishing it as a single, non-overwriting rename.
package extract

import (
	"blackbird/web/internal/fsops"
	"bytes"
	"context"
	_ "embed"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"
	"unicode"
	"unicode/utf8"
)

//go:embed worker.sh
var worker string

const marker = ".blackbird-extraction"

var part = regexp.MustCompile(`(?i)^(.*)\.part([0-9]+)\.rar$`)
var old = regexp.MustCompile(`(?i)^(.*)\.r[0-9][0-9]$`)

// First identifies the entry point of a ZIP, RAR, or split RAR archive.
// Later volumes are not separate jobs.
func First(name string) (title, format string, ok bool) {
	name = filepath.Base(name)
	if match := part.FindStringSubmatch(name); match != nil {
		n, err := strconv.Atoi(match[2])
		return match[1], "rar", err == nil && n == 1
	}
	switch ext := filepath.Ext(name); strings.ToLower(ext) {
	case ".zip", ".rar":
		return strings.TrimSuffix(name, ext), strings.ToLower(ext[1:]), true
	}
	return "", "", false
}

// SameSet matches known filenames that may accompany a first RAR volume.
func SameSet(first, other string) bool {
	if filepath.Dir(first) != filepath.Dir(other) {
		return false
	}
	first, other = filepath.Base(first), filepath.Base(other)
	if first == other {
		return true
	}
	if a := part.FindStringSubmatch(first); a != nil {
		b := part.FindStringSubmatch(other)
		return b != nil && strings.EqualFold(a[1], b[1])
	}
	b := old.FindStringSubmatch(other)
	return strings.EqualFold(filepath.Ext(first), ".rar") && b != nil &&
		strings.EqualFold(strings.TrimSuffix(first, filepath.Ext(first)), b[1])
}

// Component keeps routing labels and archive names from becoming paths.
func Component(value string) string {
	value = strings.TrimSpace(strings.Map(func(r rune) rune {
		if unicode.IsControl(r) || strings.ContainsRune(`/\:`, r) {
			return '_'
		}
		return r
	}, value))
	if value == "" || value == "." || value == ".." {
		return "extracted"
	}
	// Leave room for filesystem limits even for names in multi-byte scripts.
	for len(value) > 140 {
		_, n := utf8.DecodeLastRuneInString(value)
		value = value[:len(value)-n]
	}
	return value
}

func Available() (zip, rar bool) {
	_, tarErr := exec.LookPath("bsdtar")
	_, rarErr := exec.LookPath("unrar")
	return tarErr == nil || runtime.GOOS == "darwin", rarErr == nil
}

// Run receives only managed, validated paths. It gives the extractor an
// isolated set of volume names so it cannot discover unrelated siblings.
func Run(ctx context.Context, root string, groups []string, first string, volumes []string, key string) (string, error) {
	title, format, ok := First(first)
	if !ok {
		return "", errors.New("not the first file of a ZIP or RAR archive")
	}
	output := root
	for _, group := range groups {
		output = filepath.Join(output, Component(group))
		if err := os.Mkdir(output, 0o700); err != nil && !errors.Is(err, os.ErrExist) {
			return "", err
		}
		info, err := os.Lstat(output)
		if err != nil || !info.IsDir() {
			return "", errors.New("an output folder is not a real directory")
		}
	}
	destination := filepath.Join(output, Component(title))
	published := func() bool {
		info, err := os.Lstat(destination)
		if err != nil || !info.IsDir() {
			return false
		}
		p := filepath.Join(destination, marker)
		if info, err := os.Lstat(p); err != nil || !info.Mode().IsRegular() || info.Size() != int64(len(key)) {
			return false
		}
		raw, err := os.ReadFile(p)
		return err == nil && string(raw) == key
	}
	if published() {
		return destination, nil
	}
	if _, err := os.Lstat(destination); err == nil {
		return "", errors.New("the extraction destination already exists")
	} else if !errors.Is(err, os.ErrNotExist) {
		return "", err
	}
	work, err := os.MkdirTemp(output, ".blackbird-extract-")
	if err != nil {
		return "", err
	}
	defer os.RemoveAll(work)
	input, stage := filepath.Join(work, "input"), filepath.Join(work, "output")
	for _, folder := range []string{input, stage} {
		if err := os.Mkdir(folder, 0o700); err != nil {
			return "", err
		}
	}
	for _, volume := range volumes {
		if err := os.Symlink(volume, filepath.Join(input, filepath.Base(volume))); err != nil {
			return "", err
		}
	}
	cmd := exec.CommandContext(ctx, "/bin/sh", "-c", worker, "blackbird-extract", filepath.Join(input, filepath.Base(first)), stage, format)
	cmd.Dir = stage
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error { return syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL) }
	cmd.WaitDelay = 5 * time.Second
	var log limitedLog
	cmd.Stdout, cmd.Stderr = &log, &log
	if err := cmd.Run(); err != nil {
		return "", fmt.Errorf("extract %s: %w %s", filepath.Base(first), err, strings.TrimSpace(log.String()))
	}
	f, err := os.OpenFile(filepath.Join(stage, marker), os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return "", err
	}
	_, writeErr := f.WriteString(key)
	if err := errors.Join(writeErr, f.Close()); err != nil {
		return "", err
	}
	if err := ctx.Err(); err != nil {
		return "", err
	}
	if err := fsops.RenameNoReplace(stage, destination); err != nil {
		if published() { // another Blackbird client published this same job
			return destination, nil
		}
		return "", fmt.Errorf("publish extracted files: %w", err)
	}
	return destination, nil
}

type limitedLog struct{ bytes.Buffer }

func (l *limitedLog) Write(p []byte) (int, error) {
	if n := min(len(p), 4096-l.Len()); n > 0 {
		_, _ = l.Buffer.Write(p[:n])
	}
	return len(p), nil
}
