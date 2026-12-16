# afpeek

**afpeek** (AFP + peek) is a terminal explorer for AFP (MO:DCA) print files: what a file holds, its structure, every structured field in hex and decoded, and a fast search, on files of several gigabytes.

```sh
afpeek statement.afp
```

## Features

- **Large files, instantly.** The file is memory-mapped, never loaded, and indexed in the background: the screen is usable at once and fills in as the index grows, with the share done, throughput and time left. Indexing runs at several GB/s.
- **Summary.** Envelope, size, documents, page groups, pages, inline resources by type, resource references (Map and Include fields) and anomalies by kind.
- **Structure.** The Begin/End tree (resource groups, documents, page groups, pages, objects), folded by default for pages and resources, synchronized with the list of records; jump to a page with `p`.
- **Decoding.** Every registered structured field and triplet is named; the common ones (documents, page groups, pages, resources, environment groups, maps and includes, object descriptors) are decoded field by field, the others shown as raw data. The content of objects is decoded too: PTOCA text and control sequences, IOCA image segments, GOCA drawing orders, BCOCA bar codes, FOCA fonts, read across the records they are split over. Each field shows in hex with **colored boxes per part** under its bytes, beside the decoded fields, both synchronized, and an **info sheet** for the selected part: offset, type, mandatory or optional, meaning, bits, and the page of its definition in the reference.
- **Search.** Text in EBCDIC and ASCII (vim-like smart case), hex bytes, structured field type, Begin name or page number; results listed with their page and context, counted by record type. The search runs while the file is still being indexed.
- **Tolerance.** A damaged file never stops afpeek: unrecognized bytes, bad lengths, missing Ends and badly formed triplets are reported as anomalies, listed and reachable with `a`/`A`.
- **Envelopes.** `0x5A` streams and RDW-prefixed records (mainframe transfers), including line data in mixed documents.

## Install

Download the archive for your platform from the [releases](https://github.com/tutilus/afpeek/releases), extract it and put `afpeek` (`afpeek.exe` on Windows) on your `PATH`:

- Linux x86_64: `afpeek-vX.Y.Z-x86_64-unknown-linux-musl.tar.gz`, a static binary for any distribution;
- Windows x86_64: `afpeek-vX.Y.Z-x86_64-pc-windows-msvc.zip`, to run in Windows Terminal or PowerShell.

Each archive comes with its `.sha256`. With Nix: `nix run github:tutilus/afpeek -- file.afp`. From source: `cargo install --git https://github.com/tutilus/afpeek afpeek-tui`.

## Usage

```
afpeek [options] <file.afp>

  --config <path>        configuration file
  --no-config            ignore the configuration file
  --print-config         print an example configuration and exit
  --case <mode>          smart, sensitive or insensitive
  --code-page <name>     cp500 or cp037
  --text <encoding>      hex view text column: ebcdic or ascii
  --view <name>          view at startup: overview, navigate or inspect
  --max-matches <n>      matches kept per search
  -V, --version          print the version and exit
  -h, --help             this help
```

afpeek shows one view at a time, so that it fits an 80×24 terminal:

| View | Panels |
|---|---|
| `1` Overview | Summary, Tree |
| `2` Navigate | Tree, List |
| `3` Inspect | List, Fields, Info, Hex |

The List has three tabs: **Records** (the structured fields and line records, with index anomalies in place), **Matches** (the results of the current search) and **Anomalies**.

### Keys

`?` shows the keys of the current view.

| Key | Action |
|---|---|
| `1` `2` `3` | Overview, Navigate, Inspect |
| Enter, Esc | down a level (tree → records → fields), back up |
| Tab, Shift-Tab | next, previous panel |
| `z` | zoom the focused panel (Esc to leave) |
| `/` | search |
| `*` | search the selected record's type |
| `n` `N` | next, previous match |
| `m` | list the matches; again, back to the records |
| `a` `A` | next, previous anomaly |
| `p` | go to page |
| `t` | hex text column: EBCDIC or ASCII |
| `q` | quit |
| ↑↓ `j` `k`, PgUp PgDn, `g` `G` | move, scroll |
| ← → `h` `l`, Space | tree: fold, unfold, go to parent |
| `[` `]` | List: previous, next tab |

### Search

| Query | Finds |
|---|---|
| `invoice` | text in EBCDIC and ASCII |
| `e:invoice`, `a:invoice` | text in EBCDIC only, ASCII only |
| `x:5A 00 10` | hex bytes |
| `sf:BPG`, `sf:D3A8AF` | structured fields of a type |
| `name:INV` | Begin fields whose name contains the text |
| `page:3` | the third page |

Text ignores case when typed in lowercase, as vim's `smartcase`; `\c` anywhere forces any case, `\C` the exact case. The hex view's text column switches to the encoding a match was found in.

## Configuration

Settings are read from `~/.config/afpeek/config.toml` (or `$XDG_CONFIG_HOME/afpeek/config.toml`; on Windows `%APPDATA%\afpeek\config.toml`); command-line options override them. `afpeek --print-config` writes a commented example: search case (`smart` by default), maximum matches, EBCDIC code page (`cp500`, `cp037`), the hex view's text column and the view at startup. A bad file never prevents afpeek from starting: the problem is shown in the status bar and defaults apply. See `docs/architecture.md`, "Configuration".

## Roadmap

After 1.0, in order: a compact hex view without the boxes, the syntax of the remaining structured fields and triplets, a CLI, then editing AFP files and extracting parts (pages, resources). Also planned: a Resources tab linking each reference to its resource, rendering pages and resources, and an MCP server for AI-driven AFP handling.

## Development
## Install

Download the archive for your platform from the [releases](https://github.com/tutilus/afpeek/releases), extract it and put `afpeek` (`afpeek.exe` on Windows) on your `PATH`:

- Linux x86_64: `afpeek-vX.Y.Z-x86_64-unknown-linux-musl.tar.gz`, a static binary for any distribution;
- Windows x86_64: `afpeek-vX.Y.Z-x86_64-pc-windows-msvc.zip`, to run in Windows Terminal or PowerShell.

Each archive comes with its `.sha256`. With Nix: `nix run github:tutilus/afpeek -- file.afp`. From source: `cargo install --git https://github.com/tutilus/afpeek afpeek-tui`.

Versions and `CHANGELOG.md` are produced by release-please from [Conventional Commits](https://www.conventionalcommits.org) (`feat:`, `fix:`, `feat!:`…): see `docs/architecture.md`, "Releases".

## Getting started

Rust (edition 2024), Cargo workspace, reproducible environment through `flake.nix`. The Rust version is pinned by `rust-toolchain.toml` and resolved by `rust-overlay`, itself locked in `flake.lock`. To change it: `nix flake update rust-overlay`.

```sh
nix develop                          # dev shell (or direnv: .envrc has `use flake`)
cargo build
cargo test --workspace
cargo test -p afpeek-core index::    # one module; append a test name to run a single test
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run -p afpeek-tui -- file.afp
cargo run -p afpeek-tui -- --help    # options: --case, --code-page, --text, --max-matches, --config, --version
nix build                            # reproducible package → ./result/bin/afpeek
nix run . -- file.afp
```

- `nix build` uses `Cargo.lock`: keep it up to date after any dependency change.
- Flakes only see files tracked by git: `git add` new files before `nix build`.

Sample files to try it on are in [`tests/data/samples`](tests/data/samples):

```sh
cargo run --release -p afpeek-tui -- tests/data/samples/sample.afp
```

Versions and `CHANGELOG.md` are produced by release-please from [Conventional Commits](https://www.conventionalcommits.org) (`feat:`, `fix:`, `feat!:`…): see `docs/architecture.md`, "Releases".

### Layout

One repository, several crates:

- `crates/afpeek-core`: the AFP library, with no UI dependency, designed to be published and reused on its own. Modules: `file` (memory mapping), `envelope` (`0x5A` stream or RDW detection), `introducer` (SFI and field layout), `index` (incremental single pass producing records and anomalies), `summary` (what the file holds, counted while indexing), `anomaly`, `tree` (Begin/End hierarchy), `ebcdic`, `registry` (structured field and triplet names and syntax from the references), `decode` (a record into parts with their byte ranges, and the object content architectures), `search` (incremental search, match context and counts). `cargo run --release -p afpeek-core --example index -- file.afp` prints indexing statistics.
- `crates/afpeek-tui`: the `afpeek` binary (ratatui + crossterm).

Future frontends (`afpeek-cli`, `afpeek-mcp`) and rendering (`afpeek-render`) will join the workspace the same way. The library will only move to its own repository if an external project needs an independent release cycle, using `git subtree split` or `git filter-repo --subdirectory-filter crates/afpeek-core` to keep its history.
Settings are read from `~/.config/afpeek/config.toml` (or `$XDG_CONFIG_HOME/afpeek/config.toml`; on Windows `%APPDATA%\afpeek\config.toml`); command-line options override them. `afpeek --print-config` writes a commented example: search case (`smart` by default, as vim's `smartcase`), maximum matches, EBCDIC code page (`cp500`, `cp037`), and the hex view's text column at startup. A bad file never prevents afpeek from starting: the problem is shown in the status bar and defaults apply. See `docs/architecture.md`, "Configuration".

## Documentation

- [`docs/architecture.md`](docs/architecture.md): `afpeek-core` modules and types, build order.
- [`docs/references.md`](docs/references.md): the AFP specifications used, where to find each topic, format notes.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
