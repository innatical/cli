# inn

innatical's command line. `inn` itself is small, and you add a component for each product you use.

## Install

```sh
curl -fsSL https://github.com/innatical/cli/releases/latest/download/install.sh | sh
```

Or use Homebrew:

```sh
brew install innatical/tap/cli
```

On Windows, download `inn-windows-x86_64.exe` from the [releases](https://github.com/innatical/cli/releases), rename it to `inn.exe` and put it on your `PATH`.

innaticalOS servers and desktops already come with an `inn` that has the OS commands.

## Components

| Component | What it's for |
| --- | --- |
| `os` | Installing and managing [innaticalOS](https://github.com/innatical/os) servers and what runs on them, and building apps for them. It isn't available on Windows. |
| `ship` | Signing, publishing and rolling back releases of self-updating apps with [innship](https://github.com/innatical/ship). |

```sh
inn add os               # install a component
inn add os --beta        # follow its pre-releases too
inn os help              # run it
inn list                 # see what's installed
inn update               # update inn and every component
inn remove os
```

Components are kept in `~/.local/share/inn`, or `%LOCALAPPDATA%\inn` on Windows.

`inn add` on its own lets you pick from a list.

## Your servers

Sign in with your innaticalID, and `inn` can manage the servers you have on innaticalCloud:

```sh
inn login                # approve this computer in your browser
inn cloud                # list your servers
inn cloud use acme       # pick the one commands are for
inn os status
```

Servers that aren't on innaticalCloud work too, with `inn os connect <address>`. A computer stays signed in until you run `inn logout`, or until it hasn't been used for 30 days.

The sign-in is kept in `~/.config/innatical-cli`, encrypted with a key in your device's keychain: Keychain on a Mac, Credential Manager on Windows, or the Secret Service on Linux. On a Mac, only `inn` can read that key without asking you. Without one, such as on most servers, `inn` warns you and saves it unencrypted in a file only you can read. Set `INNATICAL_KEYCHAIN=off` to skip the keychain. `inn` gives components a token that lasts ten minutes at most, never the sign-in itself.

## innterm

`crates/innterm` is the look and prompts our command-line tools share, so each one doesn't invent its own: messages, errors, tables, progress bars, questions, menus and help colors. Progress, menus and yes or no questions use [Ratatui](https://ratatui.rs), which it re-exports for tools that want a full-screen view.

It checks whether Ratatui will work first, with `innterm::supported()`, and falls back to plain prompts and progress where it won't: in CI, pipes and background jobs, on basic terminals, and on ones that don't answer when asked where their cursor is. Set `INNTERM_PLAIN=1` to always use the plain versions, such as with a screen reader.

```toml
innterm = { git = "https://github.com/innatical/cli", branch = "main" }
```

See everything it draws with `cargo run -p innterm --example tour`.

## Adding a component

A component is a program released on GitHub, so `inn` has no keys or release list of its own. Add it to `COMPONENTS` in `src/components.rs` with its repository and file names. Its releases need:

- a `v<version>` tag, using semantic versioning
- a bare executable for each platform
- a file of SHA-256 checksums, as `sha256sum` writes it

Without `--beta`, `inn` installs the release GitHub marks as latest.

## Releasing

1. Set the version in `Cargo.toml`, commit it and push.
2. On a Mac, run `scripts/release-macos.sh v0.2.0`. It builds the macOS version, signs it with the Developer ID certificate in your keychain and puts it on a draft release.
3. Push the tag with `git tag v0.2.0 && git push origin v0.2.0`. CI adds the other builds and publishes the release.
