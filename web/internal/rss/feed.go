// Package rss parses torrent feeds and matches their titles without modifying rTorrent.
package rss

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/xml"
	"errors"
	"fmt"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"unicode"

	"blackbird/web/protocol"
)

const MaxFeedBytes = 2 << 20
const MaxItems = 200
const MaxAutoAdds = 10

type Item struct {
	Key   string
	Title string
	Link  string
}
type link struct {
	Href string `xml:"href,attr"`
	URL  string `xml:"url,attr"`
	Rel  string `xml:"rel,attr"`
	Type string `xml:"type,attr"`
	Text string `xml:",chardata"`
}
type attribute struct {
	Name  string `xml:"name,attr"`
	Value string `xml:"value,attr"`
}
type item struct {
	Attrs      []attribute `xml:"attr"`
	Title      string      `xml:"title"`
	GUID       string      `xml:"guid"`
	ID         string      `xml:"id"`
	Links      []link      `xml:"link"`
	Enclosures []link      `xml:"enclosure"`
	Magnet     string      `xml:"magnetURI"`
	Base       string      `xml:"base,attr"`
}
type channel struct {
	Items []item `xml:"item"`
	Base  string `xml:"base,attr"`
}
type document struct {
	XMLName  xml.Name
	Base     string    `xml:"base,attr"`
	Channels []channel `xml:"channel"`
	Items    []item    `xml:"item"`
	Entries  []item    `xml:"entry"`
}

func ValidateURL(raw string) (*url.URL, error) {
	if len(raw) > 4096 || strings.IndexFunc(raw, unicode.IsControl) >= 0 {
		return nil, errors.New("use an HTTP or HTTPS feed URL without embedded credentials")
	}
	u, err := url.Parse(raw)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Hostname() == "" || u.User != nil {
		return nil, errors.New("use an HTTP or HTTPS feed URL without embedded credentials")
	}
	return u, nil
}

func capText(s string, n int) string {
	s = strings.Join(strings.FieldsFunc(s, func(r rune) bool { return unicode.IsSpace(r) || unicode.IsControl(r) }), " ")
	count := 0
	for i := range s {
		if count == n {
			return s[:i]
		}
		count++
	}
	return s
}

func resolve(base *url.URL, raw string) string {
	raw = strings.TrimSpace(raw)
	if raw == "" || len(raw) > 4096 || strings.IndexFunc(raw, unicode.IsControl) >= 0 {
		return ""
	}
	u, err := base.Parse(raw)
	if err != nil || u.User != nil {
		return ""
	}
	switch u.Scheme {
	case "magnet":
		if u.RawQuery != "" {
			return u.String()
		}
	case "http", "https":
		if u.Hostname() != "" {
			u.Fragment = ""
			return u.String()
		}
	}
	return ""
}
func withBase(base *url.URL, value string) *url.URL {
	if candidate := resolve(base, value); candidate != "" {
		if next, err := ValidateURL(candidate); err == nil {
			return next
		}
	}
	return base
}

func Parse(raw []byte, base *url.URL) ([]Item, error) {
	if base == nil {
		return nil, errors.New("feed URL is missing")
	}
	var feed document
	if len(raw) > MaxFeedBytes || xml.Unmarshal(raw, &feed) != nil {
		return nil, errors.New("the response is not readable RSS or Atom XML")
	}
	base = withBase(base, feed.Base)
	out := []Item{}
	seen := map[string]bool{}
	add := func(rows []item, parent *url.URL) {
		for _, row := range rows {
			if len(out) >= MaxItems {
				return
			}
			parentBase := withBase(parent, row.Base)
			title := capText(row.Title, 512)
			if title == "" {
				continue
			}
			target := chooseLink(row, parentBase)
			id := strings.TrimSpace(row.GUID)
			if id == "" {
				id = strings.TrimSpace(row.ID)
			}
			if id == "" {
				id = target
			}
			if id == "" {
				id = "title:" + title
			}
			hash := sha256.Sum256([]byte(id))
			key := hex.EncodeToString(hash[:16])
			if !seen[key] {
				seen[key] = true
				out = append(out, Item{key, title, target})
			}
		}
	}
	switch strings.ToLower(feed.XMLName.Local) {
	case "rss":
		if len(feed.Channels) == 0 {
			return nil, errors.New("the RSS feed has no channel")
		}
		for _, ch := range feed.Channels {
			add(ch.Items, withBase(base, ch.Base))
		}
	case "rdf":
		add(feed.Items, base)
	case "feed":
		add(feed.Entries, base)
	default:
		return nil, errors.New("the response is not an RSS or Atom feed")
	}
	return out, nil
}

func chooseLink(row item, base *url.URL) string {
	var best string
	rank := 0
	add := func(raw string, kind int) {
		resolved := resolve(base, raw)
		if resolved == "" {
			return
		}
		if strings.HasPrefix(resolved, "magnet:") {
			kind = 5
		}
		if kind == 1 {
			if u, err := url.Parse(resolved); err == nil && strings.HasSuffix(strings.ToLower(u.Path), ".torrent") {
				kind = 3
			}
		}
		if kind > rank {
			best, rank = resolved, kind
		}
	}
	add(row.Magnet, 0)
	for _, attr := range row.Attrs {
		if (strings.EqualFold(attr.Name, "magneturl") || strings.EqualFold(attr.Name, "magneturi")) && strings.HasPrefix(strings.TrimSpace(attr.Value), "magnet:") {
			add(attr.Value, 0)
		}
	}
	for _, attachment := range row.Enclosures {
		kind := 2
		if strings.Contains(strings.ToLower(attachment.Type), "bittorrent") {
			kind = 4
		}
		add(attachment.URL, kind)
	}
	for _, link := range row.Links {
		kind := 1
		if strings.EqualFold(link.Rel, "enclosure") {
			kind = 2
		}
		if strings.Contains(strings.ToLower(link.Type), "bittorrent") {
			kind = 4
		}
		if link.Href != "" {
			add(link.Href, kind)
		} else {
			add(link.Text, kind)
		}
	}
	return best
}

type matcher struct {
	rule              protocol.RSSRule
	include, except   *regexp.Regexp
	inWords, outWords []string
}

func Compile(rules []protocol.RSSRule) ([]matcher, error) {
	compiled := make([]matcher, 0, len(rules))
	for _, rule := range rules {
		if len(rule.Include) > 512 || len(rule.Exclude) > 512 || strings.TrimSpace(rule.Include) == "" {
			return nil, fmt.Errorf("rule %q needs an include pattern and permits up to 512 characters per pattern", rule.Name)
		}
		m := matcher{rule: rule}
		var err error
		switch rule.Match {
		case "", "words":
			m.inWords = strings.Fields(strings.ToLower(rule.Include))
			m.outWords = strings.Fields(strings.ToLower(rule.Exclude))
		case "regex":
			m.include, err = regexp.Compile("(?i:" + rule.Include + ")")
			if err == nil && rule.Exclude != "" {
				m.except, err = regexp.Compile("(?i:" + rule.Exclude + ")")
			}
			if err != nil {
				return nil, fmt.Errorf("invalid regular expression in rule %q: %w", rule.Name, err)
			}
		default:
			return nil, fmt.Errorf("rule %q has an unknown match mode", rule.Name)
		}
		if rule.Enabled {
			compiled = append(compiled, m)
		}
	}
	return compiled, nil
}

func Match(title string, rules []matcher) (protocol.RSSRule, bool) {
	lower := strings.ToLower(title)
	for _, m := range rules {
		if m.include != nil {
			if m.include.MatchString(title) && (m.except == nil || !m.except.MatchString(title)) {
				return m.rule, true
			}
		} else if !slices.ContainsFunc(m.inWords, func(word string) bool { return !strings.Contains(lower, word) }) &&
			!slices.ContainsFunc(m.outWords, func(word string) bool { return strings.Contains(lower, word) }) {
			return m.rule, true
		}
	}
	return protocol.RSSRule{}, false
}

func Preview(items []Item, rules []matcher) []protocol.RSSPreviewItem {
	out := []protocol.RSSPreviewItem{}
	for _, item := range items {
		result := protocol.RSSPreviewItem{Title: item.Title, Download: item.Link != ""}
		if rule, ok := Match(item.Title, rules); ok {
			result.Rule = rule.Name
		}
		out = append(out, result)
		if len(out) == 50 {
			break
		}
	}
	return out
}
