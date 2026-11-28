// Command loadgen opens many live connections to rstorrent-web and reports
// per-browser traffic plus the server's CPU and memory (E15.3, WNFR-7/9).
//
//	go run ./cmd/loadgen --url http://127.0.0.1:8080 --user admin --clients 20 --duration 2m --pid $(pgrep -f 'rstorrent-web serve')
package main

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/signal"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/coder/websocket"

	"rstorrent/web/protocol"
)

type counters struct {
	wire, decoded atomic.Uint64
	frames        sync.Map // type → *atomic.Uint64
	resyncs       atomic.Uint64
	gaps          atomic.Uint64
}

func (c *counters) frame(kind string) {
	counter, _ := c.frames.LoadOrStore(kind, new(atomic.Uint64))
	counter.(*atomic.Uint64).Add(1)
}

type countingConn struct {
	net.Conn
	read *atomic.Uint64
}

func (c countingConn) Read(p []byte) (int, error) {
	n, err := c.Conn.Read(p)
	c.read.Add(uint64(n))
	return n, err
}

func main() {
	base := flag.String("url", "http://127.0.0.1:8080", "console URL, including any base path")
	user := flag.String("user", "admin", "user name")
	password := flag.String("password", os.Getenv("RSTORRENT_LOADGEN_PASSWORD"), "password (or RSTORRENT_LOADGEN_PASSWORD)")
	clients := flag.Int("clients", 20, "live connections to open")
	duration := flag.Duration("duration", time.Minute, "measurement time after warm-up")
	warmup := flag.Duration("warmup", 10*time.Second, "time to ignore after connecting")
	pid := flag.Int("pid", 0, "server process to sample CPU and memory from (Linux)")
	flag.Parse()
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := run(ctx, strings.TrimSuffix(*base, "/"), *user, *password, *clients, *duration, *warmup, *pid); err != nil {
		fmt.Fprintln(os.Stderr, "loadgen:", err)
		os.Exit(1)
	}
}

func run(ctx context.Context, base, user, password string, n int, duration, warmup time.Duration, pid int) error {
	body, _ := json.Marshal(protocol.Login{Username: user, Password: password})
	response, err := http.Post(base+"/api/v1/session", "application/json", strings.NewReader(string(body)))
	if err != nil {
		return err
	}
	response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return fmt.Errorf("sign-in failed: %s", response.Status)
	}
	var cookie string
	for _, c := range response.Cookies() {
		cookie = c.String()
	}

	all := make([]*counters, n)
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	var wg sync.WaitGroup
	errs := make(chan error, n)
	for i := range n {
		all[i] = &counters{}
		wg.Add(1)
		go func(c *counters) {
			defer wg.Done()
			if err := browse(ctx, base, cookie, c); err != nil && ctx.Err() == nil {
				errs <- err
				cancel()
			}
		}(all[i])
	}

	fmt.Printf("connected %d browsers; warming up for %s\n", n, warmup)
	select {
	case <-time.After(warmup):
	case <-ctx.Done():
	}
	for _, c := range all {
		c.wire.Store(0)
		c.decoded.Store(0)
		c.frames = sync.Map{}
	}
	start := time.Now()
	cpuStart, _ := cpuSeconds(pid)
	var peakRSS uint64
	ticker := time.NewTicker(time.Second)
	deadline := time.After(duration)
measure:
	for {
		select {
		case <-ctx.Done():
			break measure
		case <-deadline:
			break measure
		case <-ticker.C:
			if rss, err := residentBytes(pid); err == nil {
				peakRSS = max(peakRSS, rss)
			}
		}
	}
	ticker.Stop()
	elapsed := time.Since(start).Seconds()
	cpuEnd, cpuErr := cpuSeconds(pid)
	cancel()
	wg.Wait()
	select {
	case err := <-errs:
		return err
	default:
	}

	var wires []float64
	frames := map[string]uint64{}
	var decoded, resyncs, gaps uint64
	for _, c := range all {
		wires = append(wires, float64(c.wire.Load())/elapsed/1024)
		decoded += c.decoded.Load()
		resyncs += c.resyncs.Load()
		gaps += c.gaps.Load()
		c.frames.Range(func(k, v any) bool {
			frames[k.(string)] += v.(*atomic.Uint64).Load()
			return true
		})
	}
	slices.Sort(wires)
	var sum float64
	for _, w := range wires {
		sum += w
	}
	fmt.Printf("measured %.0f s with %d browsers\n", elapsed, n)
	fmt.Printf("per-browser wire traffic: mean %.1f KiB/s, max %.1f KiB/s (decompressed %.1f KiB/s)\n",
		sum/float64(n), wires[len(wires)-1], float64(decoded)/elapsed/1024/float64(n))
	fmt.Printf("frames per browser per second:")
	for _, kind := range slices.Sorted(func(yield func(string) bool) {
		for k := range frames {
			if !yield(k) {
				return
			}
		}
	}) {
		fmt.Printf(" %s %.2f", kind, float64(frames[kind])/elapsed/float64(n))
	}
	fmt.Printf("\nresyncs %d, sequence gaps %d\n", resyncs, gaps)
	if pid != 0 && cpuErr == nil {
		fmt.Printf("server CPU %.2f%% of one core, peak RSS %.1f MiB\n", (cpuEnd-cpuStart)/elapsed*100, float64(peakRSS)/(1<<20))
	}
	return nil
}

func browse(ctx context.Context, base, cookie string, c *counters) error {
	dialer := &net.Dialer{}
	client := &http.Client{Transport: &http.Transport{DialContext: func(ctx context.Context, network, address string) (net.Conn, error) {
		conn, err := dialer.DialContext(ctx, network, address)
		if err != nil {
			return nil, err
		}
		return countingConn{conn, &c.wire}, nil
	}}}
	url := "ws" + strings.TrimPrefix(base, "http") + "/api/live"
	conn, _, err := websocket.Dial(ctx, url, &websocket.DialOptions{
		HTTPClient: client, HTTPHeader: http.Header{"Cookie": {cookie}, "Origin": {base}},
		CompressionMode: websocket.CompressionNoContextTakeover,
	})
	if err != nil {
		return err
	}
	defer conn.CloseNow()
	conn.SetReadLimit(256 << 20)
	var seq uint64
	for {
		_, data, err := conn.Read(ctx)
		if err != nil {
			if ctx.Err() != nil {
				return nil
			}
			return err
		}
		c.decoded.Add(uint64(len(data)))
		var head struct {
			T   string `json:"t"`
			Seq uint64 `json:"seq"`
		}
		if len(data) > 4096 {
			// Only the frame header matters; avoid decoding whole snapshots.
			json.Unmarshal(headOf(data), &head)
		} else {
			json.Unmarshal(data, &head)
		}
		c.frame(head.T)
		switch head.T {
		case "snapshot":
			seq = head.Seq
		case "resync":
			c.resyncs.Add(1)
		case "delta":
			if head.Seq != seq+1 {
				c.gaps.Add(1)
			}
			seq = head.Seq
		}
	}
}

// headOf returns the frame's leading "t" and "seq" fields as a JSON object.
func headOf(data []byte) []byte {
	s := string(data[:min(len(data), 200)])
	for _, field := range []string{`"added"`, `"ids"`} {
		if i := strings.Index(s, field); i > 0 {
			return []byte(strings.TrimSuffix(s[:i], ",") + "}")
		}
	}
	return []byte(`{}`)
}

func cpuSeconds(pid int) (float64, error) {
	if pid == 0 {
		return 0, errors.New("no pid")
	}
	data, err := os.ReadFile(fmt.Sprintf("/proc/%d/stat", pid))
	if err != nil {
		return 0, err
	}
	// Fields after the parenthesised command name; utime and stime are 14 and 15.
	fields := strings.Fields(string(data[strings.LastIndexByte(string(data), ')')+2:]))
	utime, _ := strconv.ParseFloat(fields[11], 64)
	stime, _ := strconv.ParseFloat(fields[12], 64)
	return (utime + stime) / 100, nil // USER_HZ is 100 on Linux
}

func residentBytes(pid int) (uint64, error) {
	if pid == 0 {
		return 0, errors.New("no pid")
	}
	file, err := os.Open(fmt.Sprintf("/proc/%d/status", pid))
	if err != nil {
		return 0, err
	}
	defer file.Close()
	scanner := bufio.NewScanner(file)
	for scanner.Scan() {
		if kib, ok := strings.CutPrefix(scanner.Text(), "VmRSS:"); ok {
			n, err := strconv.ParseUint(strings.Fields(kib)[0], 10, 64)
			return n * 1024, err
		}
	}
	return 0, errors.New("VmRSS not found")
}
