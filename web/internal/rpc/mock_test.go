package rpc

import (
	"bufio"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"
)

var mockEndpoints []string

func TestMain(m *testing.M) {
	flag.Parse()
	pattern, _, _ := strings.Cut(flag.Lookup("test.run").Value.String(), "/")
	selectsMock, _ := regexp.MatchString(pattern, "TestSCGIMock")
	if !selectsMock || flag.Lookup("test.fuzz").Value.String() != "" || flag.Lookup("test.fuzzworker").Value.String() == "true" {
		os.Exit(m.Run())
	}
	stop, err := startMock()
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	code := m.Run()
	stop()
	os.Exit(code)
}

func startMock() (func(), error) {
	if address := os.Getenv("BLACKBIRD_MOCK"); address != "" {
		mockEndpoints = []string{address}
		return func() {}, nil
	}
	binary, err := testkitBinary()
	if err != nil {
		return nil, err
	}
	dir, err := os.MkdirTemp("", "rpc-mock-")
	if err != nil {
		return nil, err
	}
	socket := filepath.Join(dir, "rpc.sock")
	cmd := exec.Command(binary, "mock", "--tcp", "127.0.0.1:0", "--unix", socket, "--torrents", "20")
	stderr, err := cmd.StderrPipe()
	if err == nil {
		err = cmd.Start()
	}
	if err != nil {
		os.RemoveAll(dir)
		return nil, fmt.Errorf("start mock rtorrent: %w", err)
	}
	stop := func() {
		cmd.Process.Kill()
		cmd.Wait()
		os.RemoveAll(dir)
	}
	ready := make(chan string, 1)
	go func() {
		defer close(ready)
		scanner := bufio.NewScanner(stderr)
		for scanner.Scan() {
			line := scanner.Text()
			if strings.HasPrefix(line, "mock rtorrent with ") {
				_, endpoint, ok := strings.Cut(line, " on ")
				if ok {
					ready <- endpoint
					continue
				}
			}
			fmt.Fprintln(os.Stderr, line)
		}
	}()
	select {
	case endpoint := <-ready:
		if endpoint != "" {
			mockEndpoints = []string{endpoint, "unix://" + socket}
			return stop, nil
		}
	case <-time.After(10 * time.Second):
	}
	stop()
	return nil, fmt.Errorf("mock rtorrent did not start")
}

func testkitBinary() (string, error) {
	if binary := os.Getenv("BLACKBIRD_TESTKIT"); binary != "" {
		return exec.LookPath(binary)
	}
	root, err := filepath.Abs("../../..")
	if err != nil {
		return "", err
	}
	target := os.Getenv("CARGO_TARGET_DIR")
	if target == "" {
		target = "target"
	}
	if !filepath.IsAbs(target) {
		target = filepath.Join(root, target)
	}
	binary := filepath.Join(target, "debug", "blackbird-testkit")
	if path, err := exec.LookPath(binary); err == nil {
		return path, nil
	}
	build := exec.Command("cargo", "build", "--locked", "--bin", "blackbird-testkit", "--target-dir", target)
	build.Dir = root
	build.Stderr = os.Stderr
	if err := build.Run(); err != nil {
		return "", fmt.Errorf("build the Rust mock daemon or set BLACKBIRD_MOCK: %w", err)
	}
	return exec.LookPath(binary)
}
