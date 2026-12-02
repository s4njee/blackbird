# Tags

A torrent has one **label** (`d.custom1`, qBittorrent's "category") and any number of **tags** (plan E29). Both clients read and write tags the same way.

## Storage

- Tags live in `d.custom=rstorrent.tags` as one string: the tags sorted, joined with commas and no spaces, for example `Fresh,iso,linux`. An empty or missing value means no tags. rtorrent can't delete a custom key, so clearing tags writes `""` ([W-S6](../field-mapping.md#wave-1-capability-audit-w-s6)).
- Sorting is case-insensitive, with ties broken by the exact string, so `ISO` sorts before `iso`. Tags are case-sensitive: `ISO` and `iso` are different tags.
- The value survives daemon restarts in rtorrent's session files.

## Rules

A tag:
- has 1 to 64 characters (Unicode code points);
- doesn't start or end with a space;
- contains no comma and no control characters.

A torrent has at most 32 tags.

## Reading

Readers are lenient, because other tools may write the field. Split the stored value on commas, trim spaces from each part, drop parts that break the rules, remove duplicates, sort, and keep the first 32. The result is the torrent's tags, and the canonical stored form is that list joined with commas.

## Writing

Writers send only valid tags and always store the canonical form.

| Operation | Result |
|---|---|
| Add tags | The current tags plus the new ones. Fails, leaving the torrent unchanged, if the result would exceed 32. |
| Remove tags | The current tags without the named ones. Naming a tag the torrent doesn't have is not an error. |
| Set tags | Exactly the given tags. An empty list clears them. |

Add and remove are computed against the tags the client last read for that torrent. Two clients changing one torrent's tags at the same moment can lose one change; this is accepted, as for labels.

A torrent added with tags gets them at load time through `d.custom.set=rstorrent.tags,"<canonical form>"`, quoted as `load.*` commands require (F7).

## Web console

- Live protocol: a `tags` column whose value indexes the `tags` dictionary. Each dictionary entry is a whole canonical tag list, so a torrent's tags are one lookup and a split on commas.
- REST: actions `add_tags`, `remove_tags` and `set_tags` take `tags`; `Filter.tag` keeps torrents with that exact tag; the search prefix `tag:` matches any tag containing the text, case-insensitively; `AddOptions.tags` tags new torrents; `Preferences.tagColors` maps tags to the label colour names.
