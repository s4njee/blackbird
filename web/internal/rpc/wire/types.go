// Package wire contains value and error types shared by the two RPC codecs.
package wire

import "fmt"

type Fault struct {
	Code    int64
	Message string
}

func (f *Fault) Error() string { return fmt.Sprintf("rtorrent fault %d: %s", f.Code, f.Message) }

type DecodeError struct {
	Detail string
}

func (e *DecodeError) Error() string { return "malformed RPC payload: " + e.Detail }

// Member and Struct preserve XML member order when a command requires it.
type Member struct {
	Name  string
	Value any
}

type Struct []Member

type Call struct {
	Method string
	Params []any
}

type Result struct {
	Value any
	Fault *Fault
}

// Cell holds a scalar returned by an rtorrent row. Booleans use integers 0 and 1.
type Cell struct {
	number  int64
	text    string
	numeric bool
}

func Integer(n int64) Cell            { return Cell{number: n, numeric: true} }
func Text(text string) Cell           { return Cell{text: text} }
func (c Cell) Int() (int64, bool)     { return c.number, c.numeric }
func (c Cell) String() (string, bool) { return c.text, !c.numeric }

// RowFunc receives a row whose slice may be reused by the decoder after it
// returns. Treat rows as provisional until the surrounding decode succeeds.
type RowFunc func([]Cell) error
