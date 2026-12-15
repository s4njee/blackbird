package rss

import (
	"net/url"
	"strings"
	"testing"

	"blackbird/web/protocol"
)

func TestRSSPrefersTorrentAttachmentsAndNormalizesRelativeURLs(t *testing.T) {
	base, _ := url.Parse("https://tracker.example/api/feed.xml")
	items, err := Parse([]byte(`<rss version="2.0"><channel xml:base="../downloads/">
		<item><title><![CDATA[  Example Release 1080p ]]></title><guid>one</guid><link>https://elsewhere.example/post</link>
		<enclosure url="get?id=1&amp;key=hidden" type="application/x-bittorrent"/></item>
		<item><title>Duplicate GUID</title><guid>one</guid><link>duplicate.torrent</link></item>
		<item xmlns:t="https://example.test"><title>Another show</title><guid>two</guid>
		<t:attr name="magneturl" value="magnet:?xt=urn:btih:1111111111111111111111111111111111111111"/></item>
	</channel></rss>`), base)
	if err != nil || len(items) != 2 || items[0].Title != "Example Release 1080p" || items[0].Link != "https://tracker.example/downloads/get?id=1&key=hidden" ||
		!strings.HasPrefix(items[1].Link, "magnet:?") {
		t.Fatalf("RSS = %+v, %v", items, err)
	}
}

func TestAtomResolvesEnclosuresAndDropsNonHTTPLinks(t *testing.T) {
	base, _ := url.Parse("https://feed.example/rss/atom")
	items, err := Parse([]byte(`<feed xmlns="http://www.w3.org/2005/Atom">
		<entry><id>tag:example,2026:1</id><title>New item</title><link rel="alternate" href="/story"/><summary>visible</summary>
		<link rel="enclosure" href="file.torrent" type="application/x-bittorrent"/></entry>
		<entry><id>tag:example,2026:2</id><title>No link</title><link href="file:///etc/passwd"/></entry>
		<entry><id>tag:example,2026:3</id><title>No userinfo</title><link href="https://user:secret@feed.example/item"/></entry>
	</feed>`), base)
	if err != nil || len(items) != 3 || items[0].Link != "https://feed.example/rss/file.torrent" || items[1].Link != "" || items[2].Link != "" {
		t.Fatalf("Atom = %+v, %v", items, err)
	}
	if _, err := Parse([]byte("<html><body>server login</body></html>"), base); err == nil {
		t.Fatal("login page mistaken for feed")
	}
}

func TestRulesAreOrderedAndCaseInsensitive(t *testing.T) {
	rules, err := Compile([]protocol.RSSRule{
		{Name: "disabled", Enabled: false, Match: "regex", Include: ".*"},
		{Name: "preferred", Enabled: true, Match: "words", Include: "Show 1080p", Exclude: "sample trailer"},
		{Name: "fallback", Enabled: true, Match: "regex", Include: `show.*\b1080p\b`, Exclude: `sample`},
	})
	if err != nil {
		t.Fatal(err)
	}
	if rule, ok := Match("SHOW Episode 1080P", rules); !ok || rule.Name != "preferred" {
		t.Fatalf("match %+v, %v", rule, ok)
	}
	if _, ok := Match("Show 1080p SAMPLE", rules); ok {
		t.Fatal("exclude should block the sample")
	}
	if _, err := Compile([]protocol.RSSRule{{Name: "invalid", Enabled: true, Match: "regex", Include: "("}}); err == nil {
		t.Fatal("accepted unbalanced regex")
	}
}
