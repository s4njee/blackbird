# Diagnostics

Open **Settings → Diagnostics** on web or desktop. The checks are read-only. They do not install hooks, write test files, or initiate an external port check. Web diagnostics are available to administrators.

- **Daemon** shows connection and negotiated RPC mode. A missing socket, denied connection, refused address, and certificate error have separate next steps.
- **Storage** checks whether the machine running Blackbird can see and access the configured directories. A remote daemon can pass RPC while shared storage is unavailable. Successful permission checks are not a guarantee that a particular write will succeed.
- **Automation** checks watch folders, ZIP/RAR tools, the download queue owner, weekly scheduler status, and whether the two move-on-completion handlers are registered. A missing handler can be normal before you first use that feature.
- **Network** reports the evidence Blackbird has about incoming peers. An unknown or unobserved port is not necessarily closed. The web console only offers a manual external check when the server administrator has configured a checker. Desktop uses passive peer evidence.

Use **Preview redacted report** before copying a report to share. It omits daemon endpoints, account details, local paths, and raw errors. For a particular torrent, use **Why?** on the web or its **Log** on desktop.
