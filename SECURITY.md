# Security policy

## Supported versions

Only the latest commit on `main` receives security fixes until the first
release; afterwards, the latest released minor version.

## Reporting a vulnerability

Report vulnerabilities privately through the repository's
**Security → Report a vulnerability** form (private security advisories).
Do not open a public issue or pull request, and do not include real crontab
lines, command lines, hostnames or log excerpts from your systems.

You can expect an acknowledgement within 7 days. Once a fix is available, the
advisory is published with credit unless you prefer to remain anonymous.

## Security model in short

- Crontray only **reads**: it never runs, edits, enables, disables, or deletes
  scheduled tasks.
- It runs as your normal user. When something is hidden by permissions, it
  tells you what and why instead of asking for more rights. The one exception is
  on Windows: if you choose to turn on task history, Windows runs its own event
  log tool as administrator. Crontray itself is never elevated.
- Command lines are hidden by default and never written to its history log;
  environment variable values are never read into its state or stored.
- Its own data (history log, settings, diagnostic log) is kept in the owner-only
  directory `~/.crontray/`.

Details: `docs/spec/project/threat-model.md` and ADRs 0005 and 0008.
