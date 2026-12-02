package automation

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"
	"time"

	"blackbird/web/internal/engine"
)

// Incomplete folder (plan E31.3): the add path loads a torrent into the
// incomplete folder with rstorrent.move_to set to its final folder, and
// rtorrent's move rule (E26.1) moves it when it finishes. This rule only
// reports what happened in the torrent's log: the move, or that it didn't
// happen.

// IncompleteRule is the rule's name; the add path remembers torrents under it.
const IncompleteRule = "incomplete"

// PendingMove is what the add path remembers for a torrent it loaded into
// the incomplete folder, under the key PendingKey(hash).
type PendingMove struct {
	Incomplete string `json:"incomplete"`
	Final      string `json:"final"`
	Added      int64  `json:"added"`
}

// PendingKey is a torrent's memory key.
func PendingKey(hash string) string { return "pending/" + strings.ToUpper(hash) }

const (
	// moveGrace is how long a finished torrent may sit in the incomplete
	// folder before the rule says the move didn't happen (rtorrent moves
	// as part of finishing; a hash check of the data may come first).
	moveGrace = 5 * time.Minute
	// lostAfter forgets a torrent the engine never showed (refused, removed at once).
	lostAfter = 10 * time.Minute
)

// IncompleteMoves is the rule.
type IncompleteMoves struct {
	// MoveError reads rstorrent.move_error, the folder rtorrent failed to move to.
	MoveError func(ctx context.Context, hash string) (string, error)
}

func (IncompleteMoves) Name() string { return IncompleteRule }

// inside reports whether path is dir or below it.
func inside(path, dir string) bool {
	path, dir = filepath.Clean(path), filepath.Clean(dir)
	return path == dir || strings.HasPrefix(path, dir+string(filepath.Separator))
}

func (r IncompleteMoves) Evaluate(ctx context.Context, in Input) ([]Action, error) {
	rows := make(map[string]engine.Torrent, len(in.Snapshot.Rows))
	for _, row := range in.Snapshot.Rows {
		rows[row.Hash] = row
	}
	now := in.Now.Unix()
	var actions []Action
	for _, key := range in.Memory.Keys() {
		hash, ok := strings.CutPrefix(key, "pending/")
		if !ok {
			continue
		}
		var pending PendingMove
		in.Memory.Get(key, &pending)
		row, known := rows[hash]
		switch {
		case !known:
			if now-pending.Added > int64(lostAfter/time.Second) {
				in.Memory.Delete(key)
				in.Memory.Delete("finished/" + hash)
			}
		case !row.Flags.Has(engine.HasStatic) || row.Size == 0 || row.Completed < row.Size:
			// Still downloading.
		case !inside(row.Directory, pending.Incomplete):
			in.Memory.Delete(key)
			in.Memory.Delete("finished/" + hash)
			actions = append(actions, Action{
				Key: "moved:" + hash + ":" + pending.Final, Hashes: []string{hash}, Effect: noEffect,
				Reason: fmt.Sprintf("Finished in the incomplete folder; rtorrent moved it to %s.", pending.Final),
			})
		default:
			var since int64
			if !in.Memory.Get("finished/"+hash, &since) {
				in.Memory.Set("finished/"+hash, now)
				continue
			}
			if now-since < int64(moveGrace/time.Second) {
				continue
			}
			why := "the move didn't happen; check that the move-on-complete rule is installed"
			if r.MoveError != nil {
				if failed, err := r.MoveError(ctx, hash); err == nil && failed != "" {
					why = "rtorrent couldn't move it (something of that name may already be there; rtorrent's log has the details)"
				}
			}
			in.Memory.Delete(key)
			in.Memory.Delete("finished/" + hash)
			actions = append(actions, Action{
				Key: "stuck:" + hash + ":" + pending.Final, Hashes: []string{hash}, Effect: noEffect, Level: engine.Warn,
				Reason: fmt.Sprintf("Finished, but it is still in the incomplete folder %s: %s. Move it to %s with Move data.", pending.Incomplete, why, pending.Final),
			})
		}
	}
	return actions, nil
}

// noEffect is an action that only reports.
func noEffect(context.Context) error { return nil }
