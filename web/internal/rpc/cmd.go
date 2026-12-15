package rpc

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strconv"
	"strings"

	"blackbird/web/internal/rpc/wire"
)

// RowRequest keeps the validated result columns next to the request arguments.
type RowRequest struct {
	call    Call
	columns []Field
}

func (r RowRequest) Call() Call {
	call := r.call
	call.Params = slices.Clone(call.Params)
	return call
}

// ReadRows checks the row width and scalar kinds against the requested columns.
func (c *Client) ReadRows(ctx context.Context, request RowRequest, yield RowFunc) (int, error) {
	return c.CallRows(ctx, request.call, request.RowSink(yield))
}

// RowSink checks a batch result against the requested columns before yielding it.
func (r RowRequest) RowSink(yield RowFunc) RowFunc {
	return func(row []Cell) error {
		if err := r.validate(row); err != nil {
			return err
		}
		return yield(row)
	}
}

func (r RowRequest) validate(row []Cell) error {
	if len(row) != len(r.columns) {
		return &wire.DecodeError{Detail: fmt.Sprintf("%s returned %d columns, expected %d", r.call.Method, len(row), len(r.columns))}
	}
	for i, column := range r.columns {
		if _, integer := row[i].Int(); integer != (column.Kind == FieldInt) {
			return &wire.DecodeError{Detail: fmt.Sprintf("%s at column %d should return a %s", column.Method, i, column.Kind)}
		}
	}
	return nil
}

func DownloadMulticall(view string, fields ...DownloadField) (RowRequest, error) {
	return multicallRows("d.multicall2", "", view, fields)
}

// DownloadFilteredMulticall returns the requested columns for rows that match
// an rtorrent command expression within the selected view.
func DownloadFilteredMulticall(view, filter string, fields ...DownloadField) (RowRequest, error) {
	request, err := multicallRows("d.multicall.filtered", "", view, fields)
	if err != nil {
		return RowRequest{}, err
	}
	request.call.Params = slices.Insert(request.call.Params, 2, any(filter))
	return request, nil
}

// DownloadScheduleRows adds an internal scheduler marker to the live flags.
func DownloadScheduleRows() RowRequest {
	request, _ := DownloadMulticall("main", DownloadHash, DownloadComplete, DownloadState,
		DownloadIsActive, DownloadHashing, DownloadPausedByRstorrent)
	column := Field{Method: "d.custom=rstorrent.schedule_held", Kind: FieldString, Unit: UnitFlag}
	request.call.Params = append(request.call.Params, column.Method)
	request.columns = append(request.columns, column)
	return request
}

func TrackerMulticall(hash string, fields ...TrackerField) (RowRequest, error) {
	return multicallRows("t.multicall", hash, "", fields)
}

func FileMulticall(hash string, fields ...FileField) (RowRequest, error) {
	return multicallRows("f.multicall", hash, "", fields)
}

func PeerMulticall(hash string, fields ...PeerField) (RowRequest, error) {
	return multicallRows("p.multicall", hash, "", fields)
}

func multicallRows[F interface{ Field() Field }](method, target, selection string, fields []F) (RowRequest, error) {
	params := make([]any, 2, 2+len(fields))
	params[0], params[1] = target, selection
	columns := make([]Field, len(fields))
	for i, field := range fields {
		info := field.Field()
		if info.Method == "" {
			return RowRequest{}, fmt.Errorf("%s field %d is unsupported", method, i)
		}
		columns[i] = info
		command := info.Method
		if !strings.Contains(command, "=") {
			command += "="
		}
		params = append(params, command)
	}
	return RowRequest{call: Call{Method: method, Params: params}, columns: columns}, nil
}

// DownloadGet reads a single field using the download's hash target.
func DownloadGet(hash string, field DownloadField) (Call, error) {
	method, arg, hasArg := strings.Cut(field.Field().Method, "=")
	if !strings.HasPrefix(method, "d.") {
		return Call{}, errors.New("field requires a download multicall")
	}
	call := Call{Method: method, Params: []any{hash}}
	if hasArg {
		call.Params = append(call.Params, arg)
	}
	return call, nil
}

// SystemMulticall creates the XML batch request. Member order matters to rtorrent.
func SystemMulticall(calls []Call) Call {
	args := make([]any, len(calls))
	for i, call := range calls {
		args[i] = wire.Struct{
			{Name: "methodName", Value: call.Method},
			{Name: "params", Value: call.Params},
		}
	}
	return Call{Method: "system.multicall", Params: []any{args}}
}

const MaxBulkBatch = 500

// Bulk runs requests in order in batches of at most 500. If a batch fails at
// the transport or decoder, the caller still gets results for completed batches.
func (c *Client) Bulk(ctx context.Context, calls []Call) ([]Result, error) {
	results := make([]Result, 0, len(calls))
	for chunk := range slices.Chunk(calls, MaxBulkBatch) {
		out, err := c.Batch(ctx, chunk, nil)
		if err != nil {
			return results, err
		}
		results = append(results, out...)
	}
	return results, nil
}

func DownloadCustomSet(hash, key, value string) Call {
	return Call{Method: "d.custom.set", Params: []any{hash, key, value}}
}

func DownloadLabelSet(hash, label string) Call {
	return Call{Method: "d.custom1.set", Params: []any{hash, label}}
}

func DownloadDirectorySet(hash, path string) Call {
	return Call{Method: "d.directory.set", Params: []any{hash, path}}
}

func DownloadDirectoryBaseSet(hash, path string) Call {
	return Call{Method: "d.directory_base.set", Params: []any{hash, path}}
}

func DownloadPrioritySet(hash string, priority int64) Call {
	return Call{Method: "d.priority.set", Params: []any{hash, priority}}
}

func DownloadThrottleSet(hash, group string) Call {
	return Call{Method: "d.throttle_name.set", Params: []any{hash, group}}
}

// LoadOption holds a daemon command applied when loading a torrent.
type LoadOption struct{ command string }

var commandEscapes = strings.NewReplacer("\\", "\\\\", "\"", "\\\"")

func quoteCommand(value string) string { return "\"" + commandEscapes.Replace(value) + "\"" }

func LoadDirectory(path string) LoadOption {
	return LoadOption{command: "d.directory.set=" + quoteCommand(path)}
}

func LoadDirectoryBase(path string) LoadOption {
	return LoadOption{command: "d.directory_base.set=" + quoteCommand(path)}
}

func LoadLabel(label string) LoadOption {
	return LoadOption{command: "d.custom1.set=" + quoteCommand(label)}
}

func LoadCustom(key, value string) LoadOption {
	return LoadOption{command: "d.custom.set=" + quoteCommand(key) + "," + quoteCommand(value)}
}

func LoadPriority(priority int64) LoadOption {
	return LoadOption{command: "d.priority.set=" + strconv.FormatInt(priority, 10)}
}

func LoadURI(uri string, start bool, options ...LoadOption) Call {
	method := "load.normal"
	if start {
		method = "load.start"
	}
	return loadCall(method, uri, options)
}

func LoadRaw(body []byte, start bool, options ...LoadOption) Call {
	method := "load.raw"
	if start {
		method = "load.raw_start"
	}
	return loadCall(method, body, options)
}

func loadCall(method string, source any, options []LoadOption) Call {
	params := make([]any, 2, 2+len(options))
	params[0], params[1] = "", source
	for _, option := range options {
		if option.command != "" {
			params = append(params, option.command)
		}
	}
	return Call{Method: method, Params: params}
}

func ThrottleDownGroup(name string, kibPerSecond uint64) Call {
	return Call{Method: "throttle.down", Params: []any{"", name, strconv.FormatUint(kibPerSecond, 10)}}
}

func ThrottleUpGroup(name string, kibPerSecond uint64) Call {
	return Call{Method: "throttle.up", Params: []any{"", name, strconv.FormatUint(kibPerSecond, 10)}}
}

func ThrottleDownLimitSet(bytesPerSecond int64) Call {
	return Call{Method: "throttle.global_down.max_rate.set", Params: []any{"", bytesPerSecond}}
}

func ThrottleUpLimitSet(bytesPerSecond int64) Call {
	return Call{Method: "throttle.global_up.max_rate.set", Params: []any{"", bytesPerSecond}}
}

func ThrottleDownLimit() Call { return Call{Method: "throttle.global_down.max_rate"} }
func ThrottleUpLimit() Call   { return Call{Method: "throttle.global_up.max_rate"} }
func ThrottleDownRate() Call  { return Call{Method: "throttle.global_down.rate"} }
func ThrottleUpRate() Call    { return Call{Method: "throttle.global_up.rate"} }
func ThrottleDownTotal() Call { return Call{Method: "throttle.global_down.total"} }
func ThrottleUpTotal() Call   { return Call{Method: "throttle.global_up.total"} }

func ViewAdd(name string) Call {
	return Call{Method: "view.add", Params: []any{"", name}}
}

func ViewFilter(name, expression string) Call {
	return Call{Method: "view.filter", Params: []any{"", name, expression}}
}

func ViewFilterAll(name string) Call {
	return Call{Method: "view.filter_all", Params: []any{"", name}}
}

func ViewSize(name string) Call {
	return Call{Method: "view.size", Params: []any{"", name}}
}
