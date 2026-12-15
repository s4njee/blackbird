package engine

import (
	"context"
	"fmt"
	"time"

	"blackbird/web/internal/rpc"
)

const (
	queueLeaseOwner = "rstorrent.queue.owner"
	queueLeaseUntil = "rstorrent.queue.until"
	queueLeaseClaim = "rstorrent.queue.claim"
	queueLeaseTTL   = 30 * time.Second
	queueLeasePoll  = 5 * time.Second
)

// These methods run on the daemon's command loop. In particular the
// comparison and the grant are one RPC, not a client-side read/modify/write.
// The desktop uses the same commands (blackbird-core's queue lease).
var queueLeaseInstall = []rpc.Call{
	{Method: "method.insert", Params: []any{"", queueLeaseOwner, "string", ""}},
	{Method: "method.insert", Params: []any{"", queueLeaseUntil, "value", int64(0)}},
	{Method: "method.insert", Params: []any{"", "rstorrent.queue.grant", "simple",
		"rstorrent.queue.owner.set=$argument.0= ;rstorrent.queue.until.set=$argument.1="}},
	{Method: "method.insert", Params: []any{"", "rstorrent.queue.expired", "simple",
		"branch=((less,((rstorrent.queue.until)),((system.time)))),((rstorrent.queue.grant,(argument.0),(argument.1))),((false))"}},
	{Method: "method.insert", Params: []any{"", queueLeaseClaim, "simple",
		"branch=((equal,((rstorrent.queue.owner)),((argument.0)))),((rstorrent.queue.grant,(argument.0),(argument.1))),((rstorrent.queue.expired,(argument.0),(argument.1)))"}},
}

// refreshQueueLease observes a competing owner even when the local queue is
// off. Only a client that wants to schedule installs or renews the lease.
func (s *scheduler) refreshQueueLease(ctx context.Context, now time.Time) error {
	local := s.engine.config.QueueOwner
	if !s.engine.config.ManageQueueLease || local == "" {
		return nil
	}
	want := s.engine.QueueState().Config.Enabled || s.queue.wasOn
	if want == s.queue.leaseWanted && now.Before(s.queue.nextLease) {
		return nil
	}
	s.queue.leaseWanted, s.queue.nextLease = want, now.Add(queueLeasePoll)
	lease, err := s.readQueueLease(ctx, now, want)
	if lease.Owner == local && s.engine.QueueState().Owner != local {
		// The previous scheduler may have started a torrent since our last
		// inventory poll. Recount before making the first admission.
		s.queue.needsFresh = true
	}
	// Expiring the local grant immediately on a failed check is conservative.
	s.engine.setQueueLease(lease)
	return err
}

func (s *scheduler) relinquishQueueLease(ctx context.Context) error {
	if !s.engine.config.ManageQueueLease || !s.queue.leaseInstalled ||
		s.engine.QueueState().Owner != s.engine.config.QueueOwner {
		return nil
	}
	results, err := s.systemBatch(ctx, []rpc.Call{
		{Method: queueLeaseClaim, Params: []any{"", s.engine.config.QueueOwner, int64(0)}},
	})
	s.engine.setQueueLease(QueueLease{})
	return queueResultError(results, err)
}

func (s *scheduler) readQueueLease(ctx context.Context, now time.Time, want bool) (QueueLease, error) {
	if want && !s.queue.leaseInstalled {
		// Duplicate method.insert faults are expected after restarting Blackbird.
		// The subsequent claim and read verify that the methods really work.
		if _, err := s.systemBatch(ctx, queueLeaseInstall); err != nil {
			return QueueLease{}, err
		}
	}
	calls := []rpc.Call{
		{Method: "system.time", Params: []any{""}},
		{Method: queueLeaseOwner, Params: []any{""}},
		{Method: queueLeaseUntil, Params: []any{""}},
	}
	if want {
		// Use the daemon's clock for a shared expiration, even if the web
		// server and desktop are on different hosts.
		clock, err := s.systemBatch(ctx, calls[:1])
		if err != nil {
			return QueueLease{}, err
		}
		t, ok := clock[0].Value.(int64)
		if clock[0].Fault != nil {
			return QueueLease{}, clock[0].Fault
		}
		if !ok {
			return QueueLease{}, fmt.Errorf("queue lease: invalid daemon clock")
		}
		claim := rpc.Call{Method: queueLeaseClaim, Params: []any{"", s.engine.config.QueueOwner, t + int64(queueLeaseTTL/time.Second)}}
		calls = append([]rpc.Call{claim}, calls...)
	}
	results, err := s.systemBatch(ctx, calls)
	if err != nil {
		return QueueLease{}, err
	}
	if want {
		if results[0].Fault != nil {
			s.queue.leaseInstalled = false
			return QueueLease{}, results[0].Fault
		}
		s.queue.leaseInstalled = true
		results = results[1:]
	} else if results[1].Fault != nil || results[2].Fault != nil {
		return QueueLease{}, nil // no Blackbird queue has registered on this daemon
	}
	for _, result := range results {
		if result.Fault != nil {
			return QueueLease{}, result.Fault
		}
	}
	t, timeOK := results[0].Value.(int64)
	owner, ownerOK := results[1].Value.(string)
	until, untilOK := results[2].Value.(int64)
	if !timeOK || !ownerOK || !untilOK {
		return QueueLease{}, fmt.Errorf("queue lease: invalid daemon response")
	}
	if until <= t || owner == "" {
		return QueueLease{}, nil
	}
	return QueueLease{Owner: owner, ExpiresAt: now.Add(time.Duration(min(until-t, int64(queueLeaseTTL/time.Second))) * time.Second)}, nil
}
