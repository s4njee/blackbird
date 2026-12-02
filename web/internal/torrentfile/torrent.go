package torrentfile

import (
	"crypto/sha1"
	"encoding/base32"
	"encoding/hex"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"
)

// File is one file of a torrent, with its path inside the torrent.
type File struct {
	Path   []string
	Length int64
}

// Torrent is the part of a .torrent file the console needs.
type Torrent struct {
	Hash        string // upper-case hex SHA-1 of the info dictionary
	Name        string
	PieceLength int64
	Pieces      int64
	Files       []File
	MultiFile   bool
	Private     bool
	Trackers    []string // announce, then announce-list, without duplicates
	// Comment, CreatedBy and CreationDate are informational and optional;
	// text is valid UTF-8 and capped so a hostile file can't bloat the UI.
	Comment      string
	CreatedBy    string
	CreationDate int64 // Unix seconds, 0 when absent
	doc          Dict
}

// Parse validates a .torrent file and computes its info hash.
func Parse(data []byte) (Torrent, error) {
	value, err := Decode(data)
	if err != nil {
		return Torrent{}, err
	}
	doc, ok := value.(Dict)
	if !ok {
		return Torrent{}, errors.New("not a torrent file: the top level is not a dictionary")
	}
	infoValue, infoRaw, ok := doc.Get("info")
	info, isDict := infoValue.(Dict)
	if !ok || !isDict {
		return Torrent{}, errors.New("not a torrent file: no info dictionary")
	}
	sum := sha1.Sum(infoRaw)
	t := Torrent{Hash: strings.ToUpper(hex.EncodeToString(sum[:])), doc: doc}

	name, _ := text(info, "name")
	if name == "" || strings.ContainsAny(name, "/\\") || name == "." || name == ".." {
		return Torrent{}, errors.New("the torrent's name is missing or unsafe")
	}
	t.Name = name
	t.Comment = info0(doc, "comment", 4096)
	t.CreatedBy = info0(doc, "created by", 256)
	if created, ok := integer(doc, "creation date"); ok && created > 0 {
		t.CreationDate = created
	}
	t.PieceLength, _ = integer(info, "piece length")
	pieces, _ := text(info, "pieces")
	if t.PieceLength <= 0 || len(pieces) == 0 || len(pieces)%20 != 0 {
		return Torrent{}, errors.New("the torrent has no valid piece table")
	}
	t.Pieces = int64(len(pieces) / 20)
	if private, _ := integer(info, "private"); private == 1 {
		t.Private = true
	}

	if length, ok := integer(info, "length"); ok {
		if length < 0 {
			return Torrent{}, errors.New("negative file length")
		}
		t.Files = []File{{Path: []string{name}, Length: length}}
	} else {
		list, _, _ := info.Get("files")
		files, ok := list.([]Value)
		if !ok || len(files) == 0 {
			return Torrent{}, errors.New("the torrent lists no files")
		}
		t.MultiFile = true
		for _, entry := range files {
			file, ok := entry.(Dict)
			length, okLength := integer(file, "length")
			pathValue, _, _ := file.Get("path")
			parts, okPath := pathValue.([]Value)
			if !ok || !okLength || !okPath || length < 0 || len(parts) == 0 {
				return Torrent{}, errors.New("a file entry is malformed")
			}
			path := []string{name}
			for _, part := range parts {
				segment, ok := part.([]byte)
				if !ok || len(segment) == 0 || string(segment) == "." || string(segment) == ".." || strings.ContainsAny(string(segment), "/\\") {
					return Torrent{}, errors.New("a file path is unsafe")
				}
				path = append(path, string(segment))
			}
			t.Files = append(t.Files, File{Path: path, Length: length})
		}
	}
	var total int64
	for _, f := range t.Files {
		total += f.Length
	}
	if (total+t.PieceLength-1)/t.PieceLength != t.Pieces {
		return Torrent{}, fmt.Errorf("the piece table covers %d pieces but the files need %d", t.Pieces, (total+t.PieceLength-1)/t.PieceLength)
	}

	seen := map[string]bool{}
	add := func(tracker string) {
		if tracker = strings.TrimSpace(tracker); tracker != "" && !seen[tracker] {
			seen[tracker] = true
			t.Trackers = append(t.Trackers, tracker)
		}
	}
	if announce, ok := text(doc, "announce"); ok {
		add(announce)
	}
	if tiers, _, ok := doc.Get("announce-list"); ok {
		for _, tier := range asList(tiers) {
			for _, tracker := range asList(tier) {
				if s, ok := tracker.([]byte); ok {
					add(string(s))
				}
			}
		}
	}
	return t, nil
}

// info0 reads an optional top-level text field as valid UTF-8, at most max bytes.
func info0(doc Dict, key string, max int) string {
	s, _ := text(doc, key)
	s = strings.ToValidUTF8(strings.TrimSpace(s), "\uFFFD")
	if len(s) > max {
		s = strings.ToValidUTF8(s[:max], "")
	}
	return s
}

func asList(v Value) []Value {
	list, _ := v.([]Value)
	return list
}

func text(d Dict, key string) (string, bool) {
	v, _, ok := d.Get(key)
	s, isBytes := v.([]byte)
	return string(s), ok && isBytes
}

func integer(d Dict, key string) (int64, bool) {
	v, _, ok := d.Get(key)
	n, isInt := v.(int64)
	return n, ok && isInt
}

// WithFastResume returns the torrent with libtorrent resume data marking
// every piece present, so rtorrent skips the hash check. It fails unless
// every file already exists below dir with the right size.
func (t Torrent) WithFastResume(dir string) ([]byte, error) {
	entries := make([]Value, 0, len(t.Files))
	for _, file := range t.Files {
		path := filepath.Join(append([]string{dir}, file.Path...)...)
		if !t.MultiFile {
			path = filepath.Join(dir, file.Path[0])
		}
		info, err := os.Stat(path)
		if err != nil {
			return nil, fmt.Errorf("%s is missing", path)
		}
		if info.Size() != file.Length {
			return nil, fmt.Errorf("%s has %d bytes, not %d", path, info.Size(), file.Length)
		}
		chunks := (file.Length + t.PieceLength - 1) / t.PieceLength
		entries = append(entries, Dict{
			Keys:   []string{"completed", "mtime", "priority"},
			Values: []Value{chunks, info.ModTime().Unix(), int64(1)},
		})
	}
	doc := Dict{Keys: append([]string{}, t.doc.Keys...), Values: append([]Value{}, t.doc.Values...), Raw: append([][]byte{}, t.doc.Raw...)}
	resume := Dict{Keys: []string{"bitfield", "files"}, Values: []Value{t.Pieces, entries}}
	if i := indexOf(doc.Keys, "libtorrent_resume"); i >= 0 {
		doc.Values[i], doc.Raw[i] = resume, nil
	} else {
		doc.Keys, doc.Values, doc.Raw = append(doc.Keys, "libtorrent_resume"), append(doc.Values, resume), append(doc.Raw, nil)
	}
	return Encode(doc)
}

func indexOf(keys []string, key string) int {
	for i, k := range keys {
		if k == key {
			return i
		}
	}
	return -1
}

// Magnet is a parsed magnet link.
type Magnet struct {
	// Hash is the upper-case hex v1 info hash, or empty for a v2-only link.
	Hash     string
	Name     string
	Trackers []string
}

// ParseMagnet accepts urn:btih: with 40 hex or 32 base32 characters, and
// urn:btmh: (BitTorrent v2) multihashes.
func ParseMagnet(link string) (Magnet, error) {
	rest, ok := strings.CutPrefix(strings.TrimSpace(link), "magnet:?")
	if !ok {
		return Magnet{}, errors.New("not a magnet link")
	}
	query, err := url.ParseQuery(rest)
	if err != nil {
		return Magnet{}, errors.New("the magnet link's parameters are malformed")
	}
	var m Magnet
	var v2 bool
	for _, xt := range query["xt"] {
		switch {
		case strings.HasPrefix(strings.ToLower(xt), "urn:btih:"):
			hash := xt[len("urn:btih:"):]
			switch len(hash) {
			case 40:
				if _, err := hex.DecodeString(hash); err != nil {
					return Magnet{}, errors.New("the btih hash is not hex")
				}
				m.Hash = strings.ToUpper(hash)
			case 32:
				raw, err := base32.StdEncoding.DecodeString(strings.ToUpper(hash))
				if err != nil {
					return Magnet{}, errors.New("the btih hash is not base32")
				}
				m.Hash = strings.ToUpper(hex.EncodeToString(raw))
			default:
				return Magnet{}, errors.New("a btih hash has 40 hex or 32 base32 characters")
			}
		case strings.HasPrefix(strings.ToLower(xt), "urn:btmh:"):
			digest := xt[len("urn:btmh:"):]
			if raw, err := hex.DecodeString(digest); err != nil || len(raw) != 34 || raw[0] != 0x12 || raw[1] != 0x20 {
				return Magnet{}, errors.New("a btmh hash is a 68-digit SHA-256 multihash (1220…)")
			}
			v2 = true
		}
	}
	if m.Hash == "" && !v2 {
		return Magnet{}, errors.New("the magnet link has no urn:btih: or urn:btmh: hash")
	}
	m.Name = query.Get("dn")
	m.Trackers = query["tr"]
	return m, nil
}
