# afpeek

**afpeek** (AFP + peek) is an explorer for AFP (MO:DCA) print files. It starts as a terminal UI that covers what AFP Lookup, AFP Explorer and AFP Dump do.

> Work in progress. The TUI has three views (`1` Overview: a summary of the file and its Begin/End tree; `2` Navigate: the tree and the structured fields; `3` Inspect: a field in hex and decoded; Enter and Esc go down and up, `z` zooms a panel, `?` lists the keys; the list has tabs for the records, the search matches (with their page, context and counts by type) and the anomalies, switched with `[` and `]`, `m` going to the matches and back). It finds anomalies (`a`/`A`), shows each field in hex with labeled boxes and decoded with its info sheet, jumps to a page (`p`) and searches (`/`, then `n`/`N`): text in EBCDIC and ASCII (`e:`, `a:`; any case when typed in lowercase; `t` switches the hex view's text between them), hex (`x:5A0010`), structured field type (`sf:BPG`, or `*` for the selected record's), Begin name (`name:`) or page (`page:3`).

## Goals

Explore an AFP file and identify what it is made of:

- each structured field shown with **colored boxes per part** (introducer, data, triplets);
- an **info sheet** for each field (name, role, decoded value);
- two synchronized side-by-side views: **raw hex** and **decoded fields**.

Requirements:

1. **Fast**, startup included.
2. **Multi-GB files**: the file is never fully loaded in memory.
3. **Search** by structured field type, resource name, hex or text pattern (EBCDIC and ASCII), page or document.

Planned, in order: editing AFP files, extracting parts (resources, pages), rendering pages and resources, a CLI, an MCP server for AI-driven AFP handling.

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
cargo run -p afpeek-tui -- --help    # options: --case, --code-page, --text, --max-matches, --view, --config
nix build                            # reproducible package → ./result/bin/afpeek
nix run . -- file.afp
```

- `nix build` uses `Cargo.lock`: keep it up to date after any dependency change.
- Flakes only see files tracked by git: `git add` new files before `nix build`.

## Layout

One repository, several crates:

- `crates/afpeek-core`: the AFP library, with no UI dependency, designed to be published and reused on its own. Modules: `file` (memory mapping), `envelope` (`0x5A` stream or RDW detection), `introducer` (SFI and field layout), `index` (incremental single pass producing records and anomalies), `anomaly`, `tree` (Begin/End hierarchy), `ebcdic`, `registry` (structured field and triplet names and syntax from the references), `decode` (a record into parts with their byte ranges), `search` (incremental search). `cargo run --release -p afpeek-core --example index -- file.afp` prints indexing statistics.
- `crates/afpeek-tui`: the `afpeek` binary (ratatui + crossterm).

Future frontends (`afpeek-cli`, `afpeek-mcp`) and rendering (`afpeek-render`) will join the workspace the same way. The library will only move to its own repository if an external project needs an independent release cycle, using `git subtree split` or `git filter-repo --subdirectory-filter crates/afpeek-core` to keep its history.

Sample files to try it on are in [`tests/data/samples`](tests/data/samples):

```sh
cargo run --release -p afpeek-tui -- tests/data/samples/sample.afp
```

## Configuration

Settings are read from `~/.config/afpeek/config.toml` (or `$XDG_CONFIG_HOME/afpeek/config.toml`); command-line options override them. `afpeek --print-config` writes a commented example: search case (`smart` by default, as vim's `smartcase`), maximum matches, EBCDIC code page (`cp500`, `cp037`), the hex view's text column and the view at startup. A bad file never prevents afpeek from starting: the problem is shown in the status bar and defaults apply. See `docs/architecture.md`, "Configuration".

## Documentation

- [`docs/architecture.md`](docs/architecture.md): `afpeek-core` modules and types, build order.
- [`docs/references.md`](docs/references.md): the AFP specifications used, where to find each topic, format notes.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
