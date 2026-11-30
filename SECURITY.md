# Security policy

## Supported versions

Only the latest release is supported. The install script installs the latest release, so a fix reaches users when they run it again.

## What counts as a vulnerability

- Viewing a file or a repo making `qd` run anything, write or delete anything, or send escape sequences to your terminal. This covers file contents, file names, branch names and anything else read from the repo.
- `qd` writing or deleting files other than a buffer you saved, the file operations you confirmed (new, rename, delete), and its own state and log files under `$XDG_STATE_HOME/quickdiff/`.
- `qd` starting programs other than the language servers in your config (or the built-in defaults) and the shell you open with `Ctrl+J`.
- `install.sh` installing a binary that doesn't match the release's `SHA256SUMS`, or writing outside the install directory.

What a language server or a shell you started does is up to that program. A wrong diff, a crash or a rendering glitch is a bug, not a vulnerability. Open a [bug issue](https://github.com/NavinduNavoda/quick-diff/issues/new?template=bug.yml) for those.

## Reporting

Report privately through [GitHub's private vulnerability reporting](https://github.com/NavinduNavoda/quick-diff/security/advisories/new). Don't open a public issue.

Include the `qd --version` output, your terminal and OS, and the smallest repo or file that shows the problem.

I reply within 7 days. Once a fix is released, I publish the advisory and credit you, unless you ask not to be named.
