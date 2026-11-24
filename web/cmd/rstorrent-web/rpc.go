package main

import (
	"bufio"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"maps"
	"slices"
	"strings"
	"time"

	"rstorrent/web/internal/config"
	"rstorrent/web/internal/rpc"
)

const rpcUsage = `Usage:
  rstorrent-web rpc call [options] METHOD [ARG ...]
  rstorrent-web rpc list [options]
  rstorrent-web rpc stats [options]
  rstorrent-web rpc bench [options]

Arguments to call are parsed as JSON when possible, otherwise as strings.
`

type rpcOptions struct {
	url, configPath, protocol string
	json                      bool
}

func (o *rpcOptions) flags(name string, stderr io.Writer) *flag.FlagSet {
	flags := flag.NewFlagSet(name, flag.ContinueOnError)
	flags.SetOutput(stderr)
	flags.StringVar(&o.url, "url", o.url, "rtorrent endpoint")
	flags.StringVar(&o.configPath, "config", o.configPath, "path to config.toml")
	flags.StringVar(&o.protocol, "protocol", o.protocol, "RPC protocol (auto, xml, json)")
	flags.BoolVar(&o.json, "json", o.json, "write JSON instead of tables")
	return flags
}

type rpcListOptions struct {
	view, sort string
	reverse    bool
	limit      int
}

func (o *rpcListOptions) flags(flags *flag.FlagSet) {
	flags.StringVar(&o.view, "view", "main", "rtorrent view")
	flags.StringVar(&o.sort, "sort", "name", "sort by name, size, progress, down, up, ratio, added, or status")
	flags.BoolVar(&o.reverse, "reverse", false, "reverse the sort order")
	flags.IntVar(&o.limit, "limit", -1, "maximum rows to print")
}

func runRPC(ctx context.Context, args []string, stdout, stderr io.Writer) error {
	var options rpcOptions
	root := options.flags("rpc", stderr)
	root.Usage = func() {
		fmt.Fprint(stderr, rpcUsage)
		root.PrintDefaults()
	}
	if err := root.Parse(args); err != nil {
		return err
	}
	if root.NArg() == 0 {
		root.Usage()
		return errors.New("an RPC command is required")
	}
	command := root.Arg(0)
	flags := options.flags("rpc "+command, stderr)
	var list rpcListOptions
	var fields, repeat int
	switch command {
	case "call", "stats":
	case "list":
		list.flags(flags)
	case "bench":
		flags.IntVar(&fields, "fields", 10, "number of download columns")
		flags.IntVar(&repeat, "repeat", 5, "number of timed requests")
	default:
		return fmt.Errorf("unknown RPC command %q", command)
	}
	if err := flags.Parse(root.Args()[1:]); err != nil {
		return err
	}
	if command == "call" {
		if flags.NArg() == 0 || flags.Arg(0) == "" {
			return errors.New("rpc call requires a method")
		}
	} else if flags.NArg() != 0 {
		return fmt.Errorf("rpc %s takes no positional arguments", command)
	}
	if command == "list" {
		switch list.sort {
		case "name", "size", "progress", "down", "up", "ratio", "added", "status":
		default:
			return fmt.Errorf("unknown list sort key %q", list.sort)
		}
	}

	cfg, err := config.Load(options.configPath)
	if err != nil {
		return err
	}
	preference := options.protocol
	if preference == "" {
		preference = cfg.Daemon.Protocol
	}
	protocol, err := rpc.ParseProtocol(preference)
	if err != nil {
		return err
	}
	transport, err := cfg.Daemon.Transport(options.url)
	if err != nil {
		return err
	}
	defer transport.CloseIdleConnections()
	client, err := rpc.Connect(ctx, transport, protocol, newLogger(stderr, false))
	if err != nil {
		return err
	}

	out := bufio.NewWriter(stdout)
	switch command {
	case "call":
		params := make([]any, flags.NArg()-1)
		for i, arg := range flags.Args()[1:] {
			params[i] = rpcArgument(arg)
		}
		value, e := client.Call(ctx, flags.Arg(0), params...)
		if e != nil {
			return e
		}
		err = writeJSON(out, value, !options.json)
	case "list":
		err = rpcList(ctx, client, out, list, options.json)
	case "stats":
		err = rpcStats(ctx, client, out, options.json)
	case "bench":
		err = rpcBench(ctx, client, out, fields, repeat, options.json)
	}
	if err != nil {
		return err
	}
	return out.Flush()
}

func rpcArgument(arg string) any {
	decoder := json.NewDecoder(strings.NewReader(arg))
	decoder.UseNumber()
	var result any
	if decoder.Decode(&result) != nil || decoder.Decode(new(any)) != io.EOF {
		return arg
	}
	converted, err := rpcJSONValue(result)
	if err != nil {
		return arg
	}
	return converted
}

func rpcJSONValue(value any) (any, error) {
	switch v := value.(type) {
	case nil:
		return int64(0), nil
	case json.Number:
		if n, err := v.Int64(); err == nil {
			return n, nil
		}
		return v.Float64()
	case []any:
		for i, item := range v {
			result, err := rpcJSONValue(item)
			if err != nil {
				return nil, err
			}
			v[i] = result
		}
	case map[string]any:
		for key, item := range v {
			result, err := rpcJSONValue(item)
			if err != nil {
				return nil, err
			}
			v[key] = result
		}
	}
	return value, nil
}

func writeJSON(out io.Writer, value any, pretty bool) error {
	enc := json.NewEncoder(out)
	enc.SetEscapeHTML(false)
	if pretty {
		enc.SetIndent("", "  ")
	}
	return enc.Encode(value)
}

type rpcTorrent struct {
	Hash      string  `json:"hash"`
	Name      string  `json:"name"`
	Size      int64   `json:"size"`
	Completed int64   `json:"completed"`
	Progress  float64 `json:"progress"`
	Status    string  `json:"status"`
	DownRate  int64   `json:"down_rate"`
	UpRate    int64   `json:"up_rate"`
	Ratio     float64 `json:"ratio"`
	Label     string  `json:"label"`
	Message   string  `json:"message"`
	Added     int64   `json:"added"`
	sortName  string
}

const (
	torrentHash = iota
	torrentName
	torrentSize
	torrentCompleted
	torrentState
	torrentOpen
	torrentActive
	torrentComplete
	torrentHashing
	torrentMessage
	torrentDownRate
	torrentUpRate
	torrentRatio
	torrentLabel
	torrentAdded
	torrentFinished
	torrentQueued
)

var torrentColumns = [...]rpc.DownloadField{
	torrentHash:      rpc.DownloadHash,
	torrentName:      rpc.DownloadName,
	torrentSize:      rpc.DownloadSizeBytes,
	torrentCompleted: rpc.DownloadCompletedBytes,
	torrentState:     rpc.DownloadState,
	torrentOpen:      rpc.DownloadIsOpen,
	torrentActive:    rpc.DownloadIsActive,
	torrentComplete:  rpc.DownloadComplete,
	torrentHashing:   rpc.DownloadHashing,
	torrentMessage:   rpc.DownloadMessage,
	torrentDownRate:  rpc.DownloadDownRate,
	torrentUpRate:    rpc.DownloadUpRate,
	torrentRatio:     rpc.DownloadRatio,
	torrentLabel:     rpc.DownloadCustom1,
	torrentAdded:     rpc.DownloadLoadDate,
	torrentFinished:  rpc.DownloadTimestampFinished,
	torrentQueued:    rpc.DownloadQueued,
}

func scanTorrents(ctx context.Context, client *rpc.Client, view string, visit func(rpcTorrent)) (int, error) {
	query, err := rpc.DownloadMulticall(view, torrentColumns[:]...)
	if err != nil {
		return 0, err
	}
	return client.ReadRows(ctx, query, func(row []rpc.Cell) error {
		integer := func(i int) int64 { v, _ := row[i].Int(); return v }
		text := func(i int) string { v, _ := row[i].String(); return v }
		t := rpcTorrent{
			Hash: text(torrentHash), Name: text(torrentName), Size: integer(torrentSize), Completed: integer(torrentCompleted),
			Message: text(torrentMessage), DownRate: integer(torrentDownRate), UpRate: integer(torrentUpRate),
			Ratio: float64(integer(torrentRatio)) / 1000, Label: text(torrentLabel), Added: integer(torrentAdded),
		}
		if t.Size > 0 {
			t.Progress = float64(t.Completed) / float64(t.Size)
		}
		complete := integer(torrentComplete) != 0 || (integer(torrentOpen) == 0 && integer(torrentFinished) > 0)
		t.Status = snapshotStatus(
			integer(torrentState) == 1, integer(torrentActive) != 0, complete,
			integer(torrentHashing) != 0, text(torrentQueued) == "1", t.Size > 0, t.Message,
		)
		visit(t)
		return nil
	})
}

// A single poll has no stall timer or tracker health history. The ordering
// here follows the shared status spec for the fields this snapshot has.
func snapshotStatus(started, active, complete, checking, queued, hasMetadata bool, message string) string {
	if checking {
		return "Checking"
	}
	m := strings.TrimSpace(message)
	tracker := strings.HasPrefix(m, "Tracker:") || strings.HasPrefix(m, "Tracker ") ||
		(strings.Contains(m, "tracker") && !strings.Contains(m, "Storage"))
	if m != "" && !tracker {
		return "Errored"
	}
	if started && active {
		switch {
		case complete:
			return "Seeding"
		case !hasMetadata:
			return "Fetching metadata"
		default:
			return "Downloading"
		}
	}
	if !started {
		if queued {
			return "Queued"
		}
		if complete {
			return "Completed"
		}
	}
	return "Paused"
}

func rpcList(ctx context.Context, client *rpc.Client, out io.Writer, opts rpcListOptions, asJSON bool) error {
	start := time.Now()
	var rows []rpcTorrent
	total, err := scanTorrents(ctx, client, opts.view, func(t rpcTorrent) {
		if opts.sort == "name" {
			t.sortName = strings.ToLower(t.Name)
		}
		rows = append(rows, t)
	})
	if err != nil {
		return err
	}
	fetched := time.Since(start)
	slices.SortStableFunc(rows, func(a, b rpcTorrent) int {
		switch opts.sort {
		case "size":
			return cmp.Compare(a.Size, b.Size)
		case "progress":
			return cmp.Compare(a.Progress, b.Progress)
		case "down":
			return cmp.Compare(a.DownRate, b.DownRate)
		case "up":
			return cmp.Compare(a.UpRate, b.UpRate)
		case "ratio":
			return cmp.Compare(a.Ratio, b.Ratio)
		case "added":
			return cmp.Compare(a.Added, b.Added)
		case "status":
			return cmp.Compare(a.Status, b.Status)
		default:
			return cmp.Compare(a.sortName, b.sortName)
		}
	})
	if opts.reverse {
		slices.Reverse(rows)
	}
	if opts.limit >= 0 {
		rows = rows[:min(opts.limit, len(rows))]
	}
	if asJSON {
		enc := json.NewEncoder(out)
		enc.SetEscapeHTML(false)
		for _, row := range rows {
			if err := enc.Encode(row); err != nil {
				return err
			}
		}
		return nil
	}
	if _, err := fmt.Fprintf(out, "%-17s %6s %10s %11s %11s %6s  %-14s NAME\n",
		"STATUS", "DONE", "SIZE", "DOWN", "UP", "RATIO", "LABEL"); err != nil {
		return err
	}
	for _, row := range rows {
		if _, err := fmt.Fprintf(out, "%-17s %5.1f%% %10s %11s %11s %6.2f  %-14s %s\n",
			row.Status, row.Progress*100, rpcBytes(row.Size), rpcRate(row.DownRate), rpcRate(row.UpRate),
			row.Ratio, row.Label, row.Name); err != nil {
			return err
		}
	}
	_, err = fmt.Fprintf(out, "%d of %d torrents in view %q (fetched in %.0f ms)\n", len(rows), total, opts.view, milliseconds(fetched))
	return err
}

type transferStats struct {
	DownRate  int64          `json:"down_rate"`
	UpRate    int64          `json:"up_rate"`
	DownLimit int64          `json:"down_limit"`
	UpLimit   int64          `json:"up_limit"`
	DownTotal int64          `json:"down_total"`
	UpTotal   int64          `json:"up_total"`
	Port      int64          `json:"listen_port"`
	DHTNodes  *int64         `json:"dht_nodes"`
	Torrents  int            `json:"torrents"`
	ByStatus  map[string]int `json:"by_status"`
}

func rpcStats(ctx context.Context, client *rpc.Client, out io.Writer, asJSON bool) error {
	results, err := client.Batch(ctx, []rpc.Call{
		rpc.ThrottleDownRate(), rpc.ThrottleUpRate(), rpc.ThrottleDownLimit(), rpc.ThrottleUpLimit(),
		rpc.ThrottleDownTotal(), rpc.ThrottleUpTotal(), {Method: "network.listen.port"}, {Method: "dht.statistics"},
	}, nil)
	if err != nil {
		return err
	}
	integer := func(i int) int64 { n, _ := results[i].Value.(int64); return max(n, 0) }
	stats := transferStats{
		DownRate: integer(0), UpRate: integer(1), DownLimit: integer(2), UpLimit: integer(3),
		DownTotal: integer(4), UpTotal: integer(5), Port: integer(6), ByStatus: make(map[string]int),
	}
	if dht, ok := results[7].Value.(map[string]any); ok {
		if nodes, ok := dht["nodes"].(int64); ok {
			stats.DHTNodes = &nodes
		}
	}
	stats.Torrents, err = scanTorrents(ctx, client, "main", func(t rpcTorrent) { stats.ByStatus[t.Status]++ })
	if err != nil {
		return err
	}
	if asJSON {
		return writeJSON(out, stats, true)
	}
	dht := "off"
	if stats.DHTNodes != nil {
		dht = fmt.Sprintf("%d nodes", *stats.DHTNodes)
	}
	limit := func(n int64) string {
		if n == 0 {
			return "no cap"
		}
		return "cap " + rpcRate(n)
	}
	if _, err := fmt.Fprintf(out, "down  %11s (%s)   session %s\nup    %11s (%s)   session %s\nport  %d   DHT %s\n%d torrents\n",
		rpcRate(stats.DownRate), limit(stats.DownLimit), rpcBytes(stats.DownTotal),
		rpcRate(stats.UpRate), limit(stats.UpLimit), rpcBytes(stats.UpTotal), stats.Port, dht, stats.Torrents); err != nil {
		return err
	}
	for _, status := range slices.Sorted(maps.Keys(stats.ByStatus)) {
		if _, err := fmt.Fprintf(out, "  %-17s %d\n", status, stats.ByStatus[status]); err != nil {
			return err
		}
	}
	return nil
}

func rpcBench(ctx context.Context, client *rpc.Client, out io.Writer, fields, repeat int, asJSON bool) error {
	all := rpc.DownloadFields()
	fields = max(1, min(fields, len(all)))
	query, err := rpc.DownloadMulticall("main", all[:fields]...)
	if err != nil {
		return err
	}
	times := make([]time.Duration, 0, min(max(1, repeat), 1000))
	rows := 0
	for range max(1, repeat) {
		start := time.Now()
		rows, err = client.ReadRows(ctx, query, func([]rpc.Cell) error { return nil })
		if err != nil {
			return err
		}
		times = append(times, time.Since(start))
	}
	slices.Sort(times)
	low, middle, high := milliseconds(times[0]), milliseconds(times[len(times)/2]), milliseconds(times[len(times)-1])
	if asJSON {
		return writeJSON(out, map[string]any{
			"rows": rows, "fields": fields, "protocol": client.Info().Protocol, "min_ms": low, "median_ms": middle, "max_ms": high,
		}, true)
	}
	_, err = fmt.Fprintf(out, "d.multicall2 main × %d fields over %s: %d rows, min %.1f ms, median %.1f ms, max %.1f ms\n",
		fields, client.Info().Protocol, rows, low, middle, high)
	return err
}

func milliseconds(d time.Duration) float64 { return float64(d) / float64(time.Millisecond) }

func rpcBytes(size int64) string {
	value := float64(max(size, 0))
	for _, unit := range []string{"B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"} {
		if value < 1024 || unit == "EiB" {
			if unit == "B" {
				return fmt.Sprintf("%.0f %s", value, unit)
			}
			return fmt.Sprintf("%.1f %s", value, unit)
		}
		value /= 1024
	}
	return ""
}

func rpcRate(value int64) string { return rpcBytes(value) + "/s" }
