package engine

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"blackbird/web/internal/rpc"
)

type Action string

const (
	Start         Action = "start"
	Pause         Action = "pause"
	Stop          Action = "stop"
	Recheck       Action = "recheck"
	Reannounce    Action = "reannounce"
	Remove        Action = "remove"
	SetLabel      Action = "set-label"
	SetPriority   Action = "set-priority"
	ForceStart    Action = "force-start"
	ReturnToQueue Action = "return-to-queue"
	AddTags       Action = "add-tags"
	RemoveTags    Action = "remove-tags"
	SetTags       Action = "set-tags"
	// SetLimits writes the torrent's share limits (docs/spec/share-limits.md).
	SetLimits Action = "set-limits"
	// HoldFromRatioGroup sets d.ignore_commands so rtorrent's seeding ratio
	// group skips the torrent; the server's share limits enforce it instead.
	HoldFromRatioGroup Action = "hold-from-ratio-group"
	waitForSchedule    Action = "wait-for-schedule"
	waitForSlot        Action = "wait-for-slot" // internal execution of ordinary Start
)

const (
	queuedKey = QueueWaitingKey
	limitsKey = "rstorrent.limits"
	pausedKey = "rstorrent.paused"
	forcedKey = "rstorrent.forced"
)

var ErrDisconnected = errors.New("rtorrent is disconnected. Changes are unavailable")
var ErrCommandQueueFull = errors.New("rtorrent command queue is full")

type Command struct {
	UserID   string
	Action   Action
	Hashes   []string
	Label    string
	Priority uint8
	Move     string   // QueueMove direction
	Position uint32   // QueueMove target place, 1-based
	Tags     []string // AddTags, RemoveTags and SetTags; normalised by QueueCommand
	Limits   string   // SetLimits: the stored JSON object, or "" to clear
}

type CommandResult struct {
	Hash  string
	Error string
}

type CommandReport struct {
	ID       uint64
	UserID   string
	Action   Action
	QueuedAt time.Time
	Results  []CommandResult
}

type queuedCommand struct {
	Command
	id    uint64
	at    time.Time
	reply chan CommandReport
}

const maxQueuedCommands = 128

// QueueCommand schedules an audited command on the daemon's polling loop.
// The returned channel receives one report even if the engine disconnects.
func (e *Engine) QueueCommand(command Command) (<-chan CommandReport, error) {
	if strings.TrimSpace(command.UserID) == "" {
		return nil, errors.New("a user id is required for torrent commands")
	}
	switch command.Action {
	case Start, Pause, Stop, Recheck, Reannounce, Remove, SetLabel, ForceStart, ReturnToQueue, SetLimits, HoldFromRatioGroup:
	case SetPriority:
		if command.Priority > 3 {
			return nil, errors.New("torrent priority must be between 0 and 3")
		}
	case AddTags, RemoveTags, SetTags:
		tags, err := NormalizeTags(command.Tags)
		if err != nil {
			return nil, err
		}
		if len(tags) == 0 && command.Action != SetTags {
			return nil, errors.New("name at least one tag")
		}
		command.Tags = tags
	case QueueMove:
		if err := validQueueMove(command); err != nil {
			return nil, err
		}
	default:
		return nil, fmt.Errorf("unknown torrent action %q", command.Action)
	}
	targets := make([]string, 0, len(command.Hashes))
	seen := make(map[string]struct{}, len(command.Hashes))
	for _, hash := range command.Hashes {
		hash = rowHash(strings.TrimSpace(hash))
		if hash == "" {
			return nil, errors.New("torrent hash is required")
		}
		if _, duplicate := seen[hash]; !duplicate {
			seen[hash] = struct{}{}
			targets = append(targets, hash)
		}
	}
	if len(targets) == 0 {
		return nil, errors.New("a torrent command requires at least one target")
	}
	command.Hashes = targets
	e.mu.Lock()
	if e.connection.Phase != Connected {
		e.mu.Unlock()
		return nil, ErrDisconnected
	}
	if len(e.commands) >= maxQueuedCommands {
		e.mu.Unlock()
		return nil, ErrCommandQueueFull
	}
	e.nextCommand++
	request := queuedCommand{Command: command, id: e.nextCommand, at: time.Now(), reply: make(chan CommandReport, 1)}
	e.commands = append(e.commands, request)
	e.mu.Unlock()
	e.signal()
	return request.reply, nil
}

func (e *Engine) takeCommands() []queuedCommand {
	e.mu.Lock()
	pending := e.commands
	e.commands = nil
	e.mu.Unlock()
	return pending
}

func (e *Engine) rejectCommands(commands []queuedCommand, err error) {
	for _, command := range commands {
		results := make([]CommandResult, len(command.Hashes))
		for i, hash := range command.Hashes {
			results[i] = CommandResult{Hash: hash, Error: err.Error()}
		}
		e.finishCommand(command, results)
	}
}

func (e *Engine) finishCommand(command queuedCommand, results []CommandResult) {
	report := CommandReport{ID: command.id, UserID: command.UserID, Action: command.Action, QueuedAt: command.at, Results: results}
	// The audit report and individual fault events precede the reply.
	e.logCommand(report)
	audit := report
	audit.Results = slices.Clone(report.Results)
	e.emit(Update{Command: &audit})
	command.reply <- report
	close(command.reply)
}

func (s *scheduler) drainCommands(ctx context.Context) error {
	for {
		pending := s.engine.takeCommands()
		if len(pending) == 0 {
			return nil
		}
		for i, command := range pending {
			if err := ctx.Err(); err != nil {
				s.engine.rejectCommands(pending[i:], ErrDisconnected)
				return err
			}
			run := s.execute
			if command.Action == QueueMove {
				run = s.executeQueueMove
			}
			if err := s.soft("Command", run(ctx, command)); err != nil {
				s.engine.rejectCommands(pending[i+1:], ErrDisconnected)
				return err
			}
		}
	}
}

type optimisticRow struct {
	id            ID
	flags         Flags
	down, up      uint64
	derived       derivedRow
	stallDeadline time.Time
}

func (s *Store) showCommand(hash string, action Action, now time.Time) (optimisticRow, IDMask, bool) {
	id, known := s.ID(hash)
	if !known {
		return optimisticRow{}, IDMask{}, false
	}
	flags := s.flags[id]
	knownFlags := flags
	switch action {
	case Start:
		flags = flags&^PausedByUs | Started | Open | Transferring
	case waitForSchedule:
		flags &^= Started | Transferring | PausedByUs | Hashing | Queued | Forced
	case waitForSlot:
		flags = flags&^(Started|Transferring|PausedByUs|Hashing) | Queued
	case ForceStart:
		flags = flags&^(PausedByUs|Queued) | Started | Open | Transferring | Forced
	case ReturnToQueue:
		flags &^= Forced
	case Pause:
		flags = flags&^(Transferring|Queued) | PausedByUs
	case Stop:
		flags &^= Started | Transferring | Open | Queued | PausedByUs
	case Recheck:
		flags |= Hashing
	default:
		return optimisticRow{}, IDMask{}, false
	}
	before := s.aggregateRow(id)
	previous := optimisticRow{
		id: id, flags: knownFlags, down: s.downRates[id], up: s.upRates[id],
		derived: s.derived[id], stallDeadline: s.stallPending[id],
	}
	if !knownFlags.Has(Optimistic) {
		s.unconfirmed[id] = s.eventBefore(id)
	}
	mask := change(&s.flags[id], flags|Optimistic, FlagsChanged)
	if action == Pause || action == Stop || action == waitForSlot || action == waitForSchedule {
		mask |= change(&s.downRates[id], 0, Rates) | change(&s.upRates[id], 0, Rates)
		if !downloading(flags) {
			mask |= s.sampleDerived(id, 0, now)
		}
	}
	mask |= s.deriveStatus(id, now)
	s.aggregate.update(before, s.aggregateRow(id))
	return previous, IDMask{id, hash, mask}, true
}

func (s *Store) undoCommand(hash string, previous optimisticRow) IDMask {
	id := previous.id
	before := s.aggregateRow(id)
	mask := change(&s.flags[id], previous.flags, FlagsChanged) |
		change(&s.downRates[id], previous.down, Rates) |
		change(&s.upRates[id], previous.up, Rates) |
		change(&s.derived[id].Status, previous.derived.Status, StatusChanged) |
		change(&s.derived[id].ETA, previous.derived.ETA, ETAChanged) |
		change(&s.derived[id].ExternalPause, previous.derived.ExternalPause, FlagsChanged)
	s.derived[id] = previous.derived
	if !previous.flags.Has(Optimistic) {
		delete(s.unconfirmed, id)
	}
	if previous.stallDeadline.IsZero() {
		delete(s.stallPending, id)
	} else {
		s.stallPending[id] = previous.stallDeadline
	}
	s.aggregate.update(before, s.aggregateRow(id))
	return IDMask{id, hash, mask}
}

func (s *scheduler) execute(ctx context.Context, request queuedCommand) error {
	defer s.tier("Command")()
	e := s.engine
	results := make([]CommandResult, len(request.Hashes))
	saved := make(map[int]optimisticRow)
	var optimistic Delta
	calls := make([]rpc.Call, 0, len(request.Hashes))
	caller := make([]int, 0, len(request.Hashes))
	now := time.Now()
	e.mu.Lock()
	queueStarts := e.queueStartsLocked(now)
	mode := e.transferSchedule.Mode(now)
	for index, hash := range request.Hashes {
		results[index].Hash = hash
		id, known := e.store.ID(hash)
		paused := known && e.store.flags[id].Has(Started) && !e.store.flags[id].Has(Transferring)
		action := request.Action
		if (action == Start || action == ForceStart) && mode.Blocks(known && e.store.flags[id].Has(Complete)) {
			action = waitForSchedule
		}
		if action == Start && queueStarts {
			if known && s.queue.running(hash, e.store.flags[id]) {
				continue // a started torrent already holds its slot
			}
			if !known || !e.store.flags[id].Has(Forced) {
				action = waitForSlot
			}
		}
		if previous, changed, ok := e.store.showCommand(hash, action, now); ok {
			saved[index] = previous
			if changed.Mask != 0 {
				optimistic.Changed = append(optimistic.Changed, changed)
			}
		}
		command := request.Command
		command.Action = action
		commandHashCalls := commandCalls(command, hash, paused)
		if e.transferSchedule != nil && (action == Pause || action == Stop) {
			commandHashCalls = append(commandHashCalls, rpc.DownloadCustomSet(hash, ScheduleHoldKey, ""))
		}
		if tagAction(request.Action) {
			// Tags change relative to what the torrent has now.
			current := ""
			if known {
				current = e.store.static[id].Tags
			}
			value, err := tagsAfter(request.Action, current, request.Tags)
			if err != nil {
				results[index].Error = err.Error()
				continue
			}
			commandHashCalls = []rpc.Call{rpc.DownloadCustomSet(hash, TagsKey, value)}
		}
		for _, call := range commandHashCalls {
			calls = append(calls, call)
			caller = append(caller, index)
		}
	}
	e.mu.Unlock()
	e.publishDelta(optimistic)

	rpcErr := s.sendCommandCalls(ctx, calls, caller, results)
	var reverted Delta
	e.mu.Lock()
	for i, result := range results {
		if previous, ok := saved[i]; ok && result.Error != "" {
			if changed := e.store.undoCommand(result.Hash, previous); changed.Mask != 0 {
				reverted.Changed = append(reverted.Changed, changed)
			}
		}
	}
	e.mu.Unlock()
	e.publishDelta(reverted)

	switch request.Action {
	case Remove:
		s.refreshFull = true
	case SetLabel, SetPriority, AddTags, RemoveTags, SetTags, SetLimits:
		s.refreshStatic = true
	default:
		s.markReconcile(request.Hashes)
	}
	e.finishCommand(request, results)
	return rpcErr
}

func tagAction(action Action) bool {
	return action == AddTags || action == RemoveTags || action == SetTags
}

func (s *scheduler) markReconcile(hashes []string) {
	if s.reconcile == nil {
		s.reconcile = make(map[string]struct{}, len(hashes))
	}
	for _, hash := range hashes {
		s.reconcile[hash] = struct{}{}
	}
}

func (s *scheduler) sendCommandCalls(ctx context.Context, calls []rpc.Call, caller []int, results []CommandResult) error {
	for offset := 0; offset < len(calls); {
		end := min(offset+rpc.MaxBulkBatch, len(calls))
		replies, err := s.systemBatch(ctx, calls[offset:end])
		if err != nil {
			for _, owner := range caller[offset:] {
				if results[owner].Error == "" {
					results[owner].Error = err.Error()
				}
			}
			return err
		}
		for i, reply := range replies {
			owner := caller[offset+i]
			if reply.Fault != nil && results[owner].Error == "" {
				results[owner].Error = reply.Fault.Message
				if results[owner].Error == "" {
					results[owner].Error = reply.Fault.Error()
				}
			}
		}
		offset = end
	}
	return nil
}

func commandCalls(command Command, hash string, paused bool) []rpc.Call {
	call := func(method string) rpc.Call { return rpc.Call{Method: method, Params: []any{hash}} }
	custom := func(key, value string) rpc.Call { return rpc.DownloadCustomSet(hash, key, value) }
	start := "d.start"
	if paused {
		start = "d.resume"
	}
	switch command.Action {
	case Start:
		return []rpc.Call{call(start), custom(pausedKey, "")}
	case waitForSchedule:
		return []rpc.Call{custom(ScheduleHoldKey, "1"), call("d.stop"), custom(pausedKey, ""), custom(queuedKey, ""), custom(forcedKey, "")}
	case waitForSlot:
		return []rpc.Call{call("d.stop"), custom(pausedKey, ""), custom(queuedKey, "1")}
	case Pause:
		return []rpc.Call{call("d.pause"), custom(pausedKey, "1"), custom(queuedKey, "")}
	case Stop:
		return []rpc.Call{call("d.stop"), call("d.close"), custom(queuedKey, "")}
	case Recheck:
		return []rpc.Call{call("d.check_hash")}
	case Reannounce:
		return []rpc.Call{call("d.tracker_announce")}
	case Remove:
		return []rpc.Call{call("d.erase")}
	case SetLabel:
		return []rpc.Call{rpc.DownloadLabelSet(hash, command.Label)}
	case SetPriority:
		return []rpc.Call{rpc.DownloadPrioritySet(hash, int64(command.Priority))}
	case ForceStart:
		return []rpc.Call{custom(forcedKey, "1"), custom(queuedKey, ""), call(start), custom(pausedKey, "")}
	case ReturnToQueue:
		return []rpc.Call{custom(forcedKey, "")}
	case SetLimits:
		return []rpc.Call{custom(limitsKey, command.Limits)}
	case HoldFromRatioGroup:
		return []rpc.Call{{Method: "d.ignore_commands.set", Params: []any{hash, int64(1)}}}
	default:
		return nil
	}
}
