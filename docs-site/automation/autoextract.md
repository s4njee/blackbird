# AutoExtract

Blackbird can extract ZIP and RAR archives, including split RAR sets, without modifying the files rTorrent seeds. Extraction is available in the web console and desktop app. There are no AutoExtract CLI commands.

## Set it up

- **Web:** Open **Settings › AutoExtract**. Choose an existing output folder inside a server download root, then save.
- **Desktop:** Open **Settings › Transfers › AutoExtract** and choose an existing local output folder. The server profile must provide access to the original download, either on the same machine or through a path mapping. For local profiles without explicit download roots, Blackbird uses rTorrent's default download folder as the input root.

Install `bsdtar` for ZIP extraction on the computer running the job. macOS can use its system `tar`. RAR and split RAR require RARLAB's `unrar`. The web settings page reports which tools it can find. Password-protected archives aren't supported.

## Extract an archive

Choose **Extract now** from a completed torrent's row menu to extract its archives, or from the **Files** menu to extract selected archives. Selecting a later RAR volume uses the first volume from the same torrent. Keep all volumes in their original folder.

To extract new completions automatically, enable **Extract on completion**. Leave labels blank to match all labels, or enter a comma-separated list. The rule doesn't backfill torrents that were already complete when you enabled it. Web automation runs as long as the server runs, even with every browser closed. Desktop automation runs while the app is running and its profile is connected.

Blackbird waits for a pending move-on-complete operation. It extracts each archive into a separate output folder named after the archive, optionally grouped by label and torrent. It publishes that folder only after extraction succeeds. It won't replace existing output, and retrying the same archive into its original destination doesn't create another copy.

The AutoExtract settings show queued, waiting, running, completed and failed jobs. Use **Retry extraction** after fixing a missing volume, unavailable tool or other error. If a final move failed, move the payload to its intended place before retrying.
