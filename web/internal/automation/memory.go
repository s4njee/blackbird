package automation

import (
	"encoding/json"
	"maps"
)

// RuleState is what the runner keeps for one rule between restarts.
type RuleState struct {
	// Fired maps action keys that succeeded to when (Unix seconds).
	Fired map[string]int64 `json:"fired,omitempty"`
	// Data is the rule's own memory, by key.
	Data map[string]json.RawMessage `json:"data,omitempty"`
}

// Store persists every rule's state; the server keeps it in its state file.
type Store interface {
	LoadAutomation() (map[string]*RuleState, error)
	SaveAutomation(map[string]*RuleState) error
}

// Memory is a rule's persisted scratch space, such as the last time each
// torrent was active or the files a watched folder already added.
type Memory struct {
	state *RuleState
	dirty bool
}

// Get decodes the value stored under key into v; false when there is none.
func (m *Memory) Get(key string, v any) bool {
	raw, ok := m.state.Data[key]
	if !ok {
		return false
	}
	return json.Unmarshal(raw, v) == nil
}

// Has reports whether key holds a value, without decoding it.
func (m *Memory) Has(key string) bool {
	_, ok := m.state.Data[key]
	return ok
}

// Set stores v under key; it is saved after the evaluation.
func (m *Memory) Set(key string, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}
	if old, ok := m.state.Data[key]; ok && string(old) == string(raw) {
		return nil
	}
	if m.state.Data == nil {
		m.state.Data = map[string]json.RawMessage{}
	}
	m.state.Data[key] = raw
	m.dirty = true
	return nil
}

// Delete removes key.
func (m *Memory) Delete(key string) {
	if _, ok := m.state.Data[key]; ok {
		delete(m.state.Data, key)
		m.dirty = true
	}
}

// Keys lists the stored keys, in no particular order.
func (m *Memory) Keys() []string {
	keys := make([]string, 0, len(m.state.Data))
	for key := range m.state.Data {
		keys = append(keys, key)
	}
	return keys
}

// clone copies the memory for a dry run, so its writes are thrown away.
func (m *Memory) clone() *Memory {
	copied := &RuleState{Fired: maps.Clone(m.state.Fired), Data: map[string]json.RawMessage{}}
	for key, raw := range m.state.Data {
		copied.Data[key] = append(json.RawMessage(nil), raw...)
	}
	return &Memory{state: copied}
}

// CloneState deep-copies every rule's state, so a store can keep or write
// it while the runner goes on changing its own.
func CloneState(state map[string]*RuleState) map[string]*RuleState {
	out := make(map[string]*RuleState, len(state))
	for name, s := range state {
		if s != nil {
			out[name] = (&Memory{state: s}).clone().state
		}
	}
	return out
}
