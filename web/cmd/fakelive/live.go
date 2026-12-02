package main

import (
	"context"
	"encoding/json"
	"net/http"
	"time"

	"github.com/coder/websocket"
	"github.com/coder/websocket/wsjson"

	"blackbird/web/protocol"
)

type incoming struct {
	T        string  `json:"t"`
	Torrents bool    `json:"torrents"`
	Global   bool    `json:"global"`
	History  bool    `json:"history"`
	Hash     *string `json:"hash"`
	Tab      string  `json:"tab"`
	Hidden   bool    `json:"hidden"`
}

func (m *model) live(w http.ResponseWriter, r *http.Request) {
	conn, err := websocket.Accept(w, r, &websocket.AcceptOptions{CompressionMode: websocket.CompressionNoContextTakeover})
	if err != nil {
		return
	}
	defer conn.CloseNow()
	conn.SetReadLimit(8192)

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	write := func(frame any) bool {
		deadline, stop := context.WithTimeout(ctx, 10*time.Second)
		defer stop()
		return wsjson.Write(deadline, conn, frame) == nil
	}

	received := make(chan incoming)
	go func() {
		defer cancel()
		for {
			kind, payload, err := conn.Read(ctx)
			if err != nil || kind != websocket.MessageText {
				return
			}
			var frame incoming
			if json.Unmarshal(payload, &frame) != nil {
				return
			}
			select {
			case received <- frame:
			case <-ctx.Done():
				return
			}
		}
	}()

	now := time.Now()
	last := m.sequence(now)
	if !write(protocol.Hello{
		T: "hello", Version: protocol.Version, ServerVersion: "fake", Epoch: m.epoch,
		Daemon:  &protocol.Daemon{Version: "0.15.7", LibTorrent: "0.15.7", RPC: "json"},
		Columns: protocol.Columns, User: mockUser, Roots: []string{"/downloads"},
	}) || !write(m.snapshot(last)) {
		return
	}

	torrents, global, hidden := true, true, false
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case frame := <-received:
			switch frame.T {
			case "sub":
				torrents, global = frame.Torrents, frame.Global
				if frame.History && !write(m.history(time.Now(), m.sequence(time.Now()))) {
					return
				}
			case "focus":
				if frame.Hash == nil {
					continue
				}
				id, ok := m.lookup(*frame.Hash)
				if ok {
					data := m.detail(id, frame.Tab, m.sequence(time.Now()))
					if data != nil && !write(protocol.Detail[any]{T: "detail", Hash: *frame.Hash, Tab: frame.Tab, Data: data}) {
						return
					}
				}
			case "visibility":
				hidden = frame.Hidden
			}
		case now := <-ticker.C:
			seq := m.sequence(now)
			if torrents && !hidden && seq > last {
				if seq == last+1 {
					if !write(m.delta(seq)) {
						return
					}
				} else if !write(protocol.Resync{T: "resync", Epoch: m.epoch}) || !write(m.snapshot(seq)) {
					return
				}
				last = seq
			}
			if global && !write(m.global(seq, uint64(now.Unix()))) {
				return
			}
		}
	}
}
