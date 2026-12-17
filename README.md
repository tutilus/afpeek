# afpeek

**afpeek** (AFP + peek) is a terminal explorer for AFP (MO:DCA) print files: what a file holds, its structure, every structured field in hex and decoded, and a fast search, on files of several gigabytes.

```sh
afpeek statement.afp
```

## Features

- **Large files, instantly.** The file is memory-mapped, never loaded, and indexed in the background: the screen is usable at once and fills in as the index grows, with the share done, throughput and time left. Indexing runs at several GB/s.
- **Summary.** Envelope, size, documents, page groups, pages, inline resources by type, resource references (Map and Include fields) and anomalies by kind.
- **Structure.** The Begin/End tree (resource groups, documents, page groups, pages, objects), folded by default for pages and resources, synchronized with the list of records; jump to a page with `p`.
- **Decoding.** Every registered structured field and triplet is named and decoded field by field: documents, indexes and links, page groups, pages, resources, form maps and medium maps, overlays, page definitions, environment groups, maps and includes, object descriptors. The content of objects is decoded too: PTOCA text and control sequences, IOCA image segments, GOCA drawing orders, BCOCA bar codes, FOCA fonts, read across the records they are split over. Each field shows in hex with **colored boxes per part** under its bytes, beside the decoded fields, both synchronized, and an **info sheet** for the selected part: offset, type, mandatory or optional, meaning, bits, and the page of its definition in the reference.
- **List of records.** Each record with its type and what it holds: the text of a PTX, the name and value of a TLE, resource and page names, page and medium size, medium map settings (copies, duplex, media), comments.
- **Search.** Text in EBCDIC and ASCII (vim-like smart case), text as PTX records show it, hex bytes, structured field type, Begin name or page number; results listed with their page and context, counted by record type. The search runs while the file is still being indexed.
- **Extraction.** A page or page group as a document of its own with its resources, a resource, the font, PDF or image an object container holds, or the text of pages in UTF-8. The file itself is never modified.
- **Editing.** Change the text of a PTX, the value of a field or the bytes of any record, add records and triplets, delete records, pages or resources; changes wait, can be undone, and are saved to a new file with every length recomputed.
- **Raw view.** The whole file in hex from its first byte, whatever its structure, bytes outside records included; its bytes can be replaced, inserted and removed freely, to repair a file or to make an invalid one.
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
  --boxes <on|off>       labeled boxes under the bytes of the hex view
  --view <name>          center at startup: summary, records or raw
  --tree <on|off>        show the tree at startup
  --panel <on|off>       show the panel of details at startup
  --max-matches <n>      matches kept per search
  -V, --version          print the version and exit
  -h, --help             this help
```

The screen has a center, and what completes it, shown on demand:

```
 1 Summary  2 Records  3 Raw                              statement.afp  ?: keys
┌ Tree ──────────────┐┌ Records ───────────────────────────────────────────────┐
│▾ BDT DOC00001      ││     C31DB  TLE  DocumentType = Letter                  │
│  ▾ BPG PGN00001    ││     C32AA  PTX  Jane Doe | 12 Example Street           │
└────────────────────┘└────────────────────────────────────────────────────────┘
 Details  Matches 12  Anomalies 0  Changes 2
┌ Fields ────────────────────┐┌ Hex ───────────────────────────────────────────┐
│TRNDATA  "Jane Doe"         ││ D1 81 95 85 40 C4 96 85                        │
└────────────────────────────┘└────────────────────────────────────────────────┘
 Space commands  Enter info  e edit  +- triplets  Esc back  Tab panel  ? keys
```

- **The center** is the summary of the file, its records, or its raw bytes (`1`, `2`, `3`).
- **The tree** shows and hides with `T`.
- **The bottom panel**, shown and hidden with `i`, has four tabs (`[`, `]`): the details of the selected record (fields and hex), the matches of the current search, the anomalies, the changes to save. It follows the center, and moving in a list of matches, anomalies or changes moves the center.
- **Info**, what the references say about a field, opens with Enter on it. A record's own anomalies show in red under its fields.

Enter goes further in (summary, records, details, info), Esc back to the center, then hides the bottom panel. On a small screen, the tree shows only while it has the focus, then the bottom panel too; `z` gives the whole screen to a panel; with `T`, the center shares it with the tree, still without the bottom panel.

### Keys

The last line shows the keys most useful where the focus is. Space lists every command, to be found by typing a word of its name, with its key; `?` shows all keys.

| Key | Action |
|---|---|
| Space | commands by name |
| `1` `2` `3` | center: Summary, Records, Raw |
| `T` | show or hide the tree |
| `i` | show or hide the bottom panel |
| `[` `]` | previous, next tab of the bottom panel |
| Enter, Esc | further in, back |
| Tab, Shift-Tab | next, previous panel |
| `z` | zoom the focused panel (Esc to leave) |
| `/` | search |
| `*` | search the selected record's type |
| `n` `N` | next, previous match |
| `m` | go to the matches; again, back to the center |
| `a` `A` | next, previous anomaly |
| `p` | go to page |
| `:` | go to an offset (hex), in the raw view |
| `x` | extract the selected page, resource, text… |
| `e` | edit the text of the selected PTX, or the selected field |
| `E` | edit the bytes of the selected record in the hex view |
| `d` | delete the selected record, or the element it begins |
| `+` | add a record after the selected one; in the fields, a triplet or a repeating group |
| `-` | remove the selected triplet or repeating group |
| `U` | restore the selected record as it is in the file |
| `u` | undo the last change |
| `w` | save the changes to a new file |
| `o` | open the file saved, in place of this one |
| `t` | hex text column: EBCDIC or ASCII |
| `b` | hex view: show or hide the boxes, to fit twice as many bytes |
| `q` | quit |
| ↑↓ `j` `k`, PgUp PgDn, `g` `G` | move, scroll |
| ← → `h` `l` | tree: fold, unfold, go to parent |

### Search

| Query | Finds |
|---|---|
| `invoice` | text in EBCDIC and ASCII |
| `e:invoice`, `a:invoice` | text in EBCDIC only, ASCII only |
| `ptx:total amount` | text as PTX records show it, even cut by control sequences or in UTF-16BE |
| `x:5A 00 10` | hex bytes |
| `sf:BPG`, `sf:D3A8AF` | structured fields of a type |
| `name:INV` | Begin fields whose name contains the text |
| `page:3` | the third page |

Text ignores case when typed in lowercase, as vim's `smartcase`; `\c` anywhere forces any case, `\C` the exact case. The hex view's text column switches to the encoding a match was found in.

After `sf:`, the types that fit what is typed (start of an acronym or hex ID, part of a name) are listed, those in the file first with their number of records; Tab, ↑ and ↓ choose one.

`ptx:` looks in PTX records only. A space matches a space, a move along the line or a new line, and a word cut by a move within its line is still found, so that text placed word by word or letter by letter reads as on the page. Each PTX record is searched on its own.

### Extraction

`x` lists what can be written from the selected element and those that hold it:

| Choice | Written |
|---|---|
| as a document | the resource groups before the document, its Begin and End, what applies to the page or page group (tags, medium maps, the last Invoke Medium Map), then the page or group itself |
| its records only | from Begin to End, as they are |
| the resource | what a BRS holds, without its BRS and ERS: the form resource libraries take |
| the object it contains | the object data of a container, such as a TrueType font or a PDF |
| its text | the text of PTX records, in UTF-8, one line per line of the page |

Bytes are copied as they are, in the same envelope. All the inline resources are kept, used or not; document indexes are left out, since their offsets would be wrong. An existing file is never overwritten.

### Editing

Changes are kept apart until saved, and the file opened is never modified: `w` lists them and writes a new file. Changed records are marked `~`, added ones `+` and deleted ones `-` in the list; `u` undoes the last change, `U` takes back what was done to the selected record whatever was done since (a deleted page comes back whole); quitting with unsaved changes asks first. Search and extraction work on the file as it was opened.

`e` lists the pieces of text of a PTX, starting on the one under the hex cursor, so that `/ptx:` then `e` goes straight to a text to change. Enter changes a piece, Enter again applies it. Text stays in its encoding (press `t` first if it is ASCII rather than EBCDIC), and lengths are recomputed, over several control sequences if needed.

- Text is placed piece by piece: what follows on the line does not move, so a longer text may run into it, and text aligned on the right no longer is.
- A character the encoding lacks is refused, but nothing tells whether the font has it: embedded fonts often hold only the characters of the original text.
- Text described by glyph IDs (glyph layout chains) is not what the printer presents: it cannot be edited.

In the Fields panel, `e` changes the selected field as its type calls for: a line of text, a number, a code picked among the documented ones or typed in hex, flags gone through with Space. Text keeps its encoding, and the lengths of what holds it follow: triplet, repeating group, control sequence, record. Renaming a Begin renames its End, as they must match; a message tells when a reference still has the old name of a resource (its BRS has a name of its own, to change too). Lengths, and fields saying what a triplet or a control sequence is, are not edited this way. Values are checked against the size and type of the field, not against the ranges the references give.

`+` lists what can be added, typing filters the list:

- in the list of records, what the element holds according to the references (a page takes text objects, images, tags…), then, dimmed, everything else. A Begin comes with its End;
- in the fields, the triplets the structured field takes, those it needs and lacks first, or a repeating group. They go after the selected triplet, else at the end. `-` removes one.

What is added has its mandatory fields, with spaces, zeros or the first documented value, to be filled in with `e`; a new PTX holds a text at the origin, in the first font of the page. The tree shows the file as it was opened: save, then `o`, to see added elements in it.

`E` edits the bytes of any record in the hex view, decoded as they are typed: the fields, the info sheet and anomalies follow. Nothing changes until Enter applies it; Esc gives up.

| Key | Action |
|---|---|
| `0`–`9`, `a`–`f` | replace the byte under the cursor, two digits each |
| `i`, `o` | insert a zero byte before, after the cursor |
| `x` | remove the byte |
| Tab | type in the text column instead (Ins and Del insert and remove) |

The length of the record (and its RDW) follows; it cannot be typed. The lengths its data holds do not: after inserting a byte in a triplet or a control sequence, its length is to be changed too, as the anomalies shown then remind.

`d` deletes a record at once. On a Begin or an End, it deletes the whole element, after a confirmation telling whether a reference to a deleted resource remains. Document indexes are not updated: a warning tells when their offsets become wrong.

### Raw view

`3` shows the file as it is, the cursor on the same byte as in the hex view, with the details of the record under it below; Esc goes back to the records. Record headers are in blue, with the type of the records beginning on a row at its end if there is room; bytes in no record are in red, those added or changed in green. Search, pages and anomalies work there too.

`e` types bytes, with the same keys as `E`, plus Backspace to remove the byte before and `u` to undo; Esc stops. Unlike `E`, nothing is recomputed nor refused: changing a length cuts the file differently. This is why changes to bytes and changes to records are not pending together, and why afpeek opens the file once written, to index it again.

## Configuration

Settings are read from `~/.config/afpeek/config.toml` (or `$XDG_CONFIG_HOME/afpeek/config.toml`; on Windows `%APPDATA%\afpeek\config.toml`); command-line options override them. `afpeek --print-config` writes a commented example: search case (`smart` by default), maximum matches, EBCDIC code page (`cp500`, `cp037`), the hex view's text column and boxes, and what the screen shows at startup. A bad file never prevents afpeek from starting: the problem is shown in the status bar and defaults apply. See `docs/architecture.md`, "Configuration".

## Roadmap

After 1.0, in order: a CLI able to write JSON (every NOP of a file, for example), then visualizing blocks (images, graphics, bar codes, font characters). Also planned: labels under the bytes of the raw view, selecting a range of bytes to copy, extract or replace, a Resources tab linking each reference to its resource, rendering whole pages, and an MCP server for AI-driven AFP handling.

## Development

Rust (edition 2024), Cargo workspace, reproducible environment through `flake.nix`. The Rust version is pinned by `rust-toolchain.toml` and resolved by `rust-overlay`, itself locked in `flake.lock`. To change it: `nix flake update rust-overlay`.

```sh
nix develop                          # dev shell (or direnv: .envrc has `use flake`)
cargo build
cargo test --workspace
cargo test -p afpeek-core index::    # one module; append a test name to run a single test
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run -p afpeek-tui -- file.afp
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

## Documentation

- [`docs/architecture.md`](docs/architecture.md): `afpeek-core` modules and types, build order.
- [`docs/references.md`](docs/references.md): the AFP specifications used, where to find each topic, format notes.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
