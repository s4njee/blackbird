package engine

import (
	"errors"
	"fmt"
	"slices"
	"strings"
	"unicode"
	"unicode/utf8"
)

// Tags live in d.custom=rstorrent.tags as a sorted, comma-separated list
// (docs/spec/tags.md, plan E29.2).
const (
	TagsKey   = "rstorrent.tags"
	MaxTags   = 32
	MaxTagLen = 64
)

// ValidTag says why a tag can't be used, or returns nil.
func ValidTag(tag string) error {
	n := utf8.RuneCountInString(tag)
	switch {
	case n == 0:
		return errors.New("a tag can't be empty")
	case n > MaxTagLen:
		return fmt.Errorf("tag %q is longer than %d characters", tag, MaxTagLen)
	case strings.TrimSpace(tag) != tag:
		return fmt.Errorf("tag %q starts or ends with a space", tag)
	case strings.Contains(tag, ","):
		return fmt.Errorf("tag %q contains a comma", tag)
	case strings.IndexFunc(tag, unicode.IsControl) >= 0:
		return fmt.Errorf("tag %q contains a control character", tag)
	}
	return nil
}

// sortTags orders tags case-insensitively, ties by exact value, and drops
// duplicates.
func sortTags(tags []string) []string {
	slices.SortFunc(tags, func(a, b string) int {
		if c := strings.Compare(strings.ToLower(a), strings.ToLower(b)); c != 0 {
			return c
		}
		return strings.Compare(a, b)
	})
	return slices.Compact(tags)
}

// NormalizeTags validates a requested tag list and returns it sorted and
// without duplicates.
func NormalizeTags(tags []string) ([]string, error) {
	out := make([]string, 0, len(tags))
	for _, tag := range tags {
		if err := ValidTag(tag); err != nil {
			return nil, err
		}
		out = append(out, tag)
	}
	out = sortTags(out)
	if len(out) > MaxTags {
		return nil, fmt.Errorf("a torrent can have at most %d tags", MaxTags)
	}
	return out, nil
}

// ParseTags reads the stored value leniently: other clients may have
// written it, so invalid entries are skipped rather than rejected.
func ParseTags(stored string) []string {
	var out []string
	for part := range strings.SplitSeq(stored, ",") {
		if tag := strings.TrimSpace(part); ValidTag(tag) == nil {
			out = append(out, tag)
		}
	}
	out = sortTags(out)
	return out[:min(len(out), MaxTags)]
}

// JoinTags is the stored form of a normalised list.
func JoinTags(tags []string) string { return strings.Join(tags, ",") }

// canonicalTags is the stored value in canonical form, as the store keeps it.
func canonicalTags(stored string) string { return JoinTags(ParseTags(stored)) }

// tagsAfter applies a tag command to a torrent's current tags. The result
// is capped at MaxTags; adds beyond the cap fail the command instead.
func tagsAfter(action Action, current string, change []string) (string, error) {
	have := ParseTags(current)
	switch action {
	case SetTags:
		return JoinTags(change), nil
	case AddTags:
		merged := sortTags(append(have, change...))
		if len(merged) > MaxTags {
			return "", fmt.Errorf("a torrent can have at most %d tags", MaxTags)
		}
		return JoinTags(merged), nil
	case RemoveTags:
		return JoinTags(slices.DeleteFunc(have, func(tag string) bool { return slices.Contains(change, tag) })), nil
	}
	return current, nil
}
