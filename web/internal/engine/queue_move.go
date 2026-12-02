package engine

import (
	"context"
	"errors"
	"slices"
	"strconv"

	"blackbird/web/internal/rpc"
)

// QueueMove reorders the download queue. Command.Move is "top", "up",
// "down" or "bottom"; or Command.Position (1-based) moves the targets to
// that place. Targets move as a block and keep their relative order.
const QueueMove Action = "queue-move"

var queueMoves = []string{"top", "up", "down", "bottom"}

func validQueueMove(command Command) error {
	if (command.Move == "") == (command.Position == 0) {
		return errors.New("a queue move needs either a direction or a position")
	}
	if command.Move != "" && !slices.Contains(queueMoves, command.Move) {
		return errors.New("queue moves are top, up, down or bottom")
	}
	return nil
}

// reorder returns hashes, in queue order, after moving the selected ones.
func reorder(order []string, selected map[string]bool, command Command) []string {
	out := slices.Clone(order)
	pick := func(want bool) []string {
		var part []string
		for _, h := range order {
			if selected[h] == want {
				part = append(part, h)
			}
		}
		return part
	}
	switch command.Move {
	case "top":
		return append(pick(true), pick(false)...)
	case "bottom":
		return append(pick(false), pick(true)...)
	case "up":
		for i := 1; i < len(out); i++ {
			if selected[out[i]] && !selected[out[i-1]] {
				out[i], out[i-1] = out[i-1], out[i]
			}
		}
		return out
	case "down":
		for i := len(out) - 2; i >= 0; i-- {
			if selected[out[i]] && !selected[out[i+1]] {
				out[i], out[i+1] = out[i+1], out[i]
			}
		}
		return out
	}
	rest := pick(false)
	at := min(int(command.Position)-1, len(rest))
	return slices.Concat(rest[:at], pick(true), rest[at:])
}

// executeQueueMove runs on the polling loop. Explicit reorders are user
// actions, so they don't need the queue lease that enforcement does.
func (s *scheduler) executeQueueMove(ctx context.Context, request queuedCommand) error {
	defer s.tier("Command")()
	e := s.engine
	results := make([]CommandResult, len(request.Hashes))
	entries, _, _ := e.queueEntries()
	repairQueuePositions(entries) // sorts by queue rank and fills dense positions
	order := make([]string, len(entries))
	known := make(map[string]bool, len(entries))
	for i, entry := range entries {
		order[i] = entry.hash
		known[entry.hash] = true
	}
	selected := map[string]bool{}
	for i, hash := range request.Hashes {
		results[i].Hash = hash
		if !known[hash] {
			results[i].Error = "torrent is not in rtorrent's session"
			continue
		}
		selected[hash] = true
	}

	current := make(map[string]OptionalUint32, len(entries))
	e.mu.RLock()
	for _, hash := range order {
		if id, ok := e.store.ID(hash); ok {
			current[hash] = e.store.static[id].QueuePosition
		}
	}
	e.mu.RUnlock()
	var changes []queuePosition
	for i, hash := range reorder(order, selected, request.Command) {
		if want := uint32(i + 1); current[hash] != (OptionalUint32{Value: want, Valid: true}) {
			changes = append(changes, queuePosition{hash, want})
		}
	}

	calls := make([]rpc.Call, len(changes))
	for i, change := range changes {
		calls[i] = rpc.DownloadCustomSet(change.hash, queuePositionKey, strconv.FormatUint(uint64(change.position), 10))
	}
	var delta Delta
	var rpcErr error
	failed := map[string]string{}
	for offset := 0; offset < len(calls); offset += rpc.MaxBulkBatch {
		end := min(offset+rpc.MaxBulkBatch, len(calls))
		replies, err := s.systemBatch(ctx, calls[offset:end])
		if err != nil {
			rpcErr = err
			for _, change := range changes[offset:] {
				failed[change.hash] = err.Error()
			}
			break
		}
		e.mu.Lock()
		for i, reply := range replies {
			change := changes[offset+i]
			if reply.Fault != nil {
				failed[change.hash] = reply.Fault.Message
				continue
			}
			if id, ok := e.store.ID(change.hash); ok {
				value := OptionalUint32{Value: change.position, Valid: true}
				if mask := setQueue(&e.store.static[id].QueuePosition, value); mask != 0 {
					delta.Changed = append(delta.Changed, IDMask{id, change.hash, mask})
				}
			}
		}
		e.mu.Unlock()
	}
	e.publishDelta(delta)
	// A target fails if its own position, or any position it depends on,
	// could not be written.
	for i := range results {
		if results[i].Error != "" {
			continue
		}
		if fault, ok := failed[results[i].Hash]; ok {
			results[i].Error = fault
		} else if len(failed) > 0 {
			results[i].Error = "the queue was only partly reordered"
		}
	}
	e.finishCommand(request, results)
	return rpcErr
}

func setQueue(field *OptionalUint32, value OptionalUint32) Mask {
	return change(field, value, Queue)
}
