# Loom compiler port

This standalone experimental crate is for differential testing on trusted development inputs. No application or helper links it. Trust enforcement, resource limits and bytecode compatibility are incomplete. Keep external documents in the existing isolated Swift service.

Based on [TelegramMessenger/loom-rs](https://github.com/TelegramMessenger/loom-rs/tree/3be0da5c051b1b218c969a055e43598ff28368ed) at 3be0da5c051b1b218c969a055e43598ff28368ed, MIT (see LICENSE). Includes the compiler, standard declarations, modules, feature catalog, selected front-end tests and the page types and expression evaluator needed for constant folding. There is no renderer, runtime session or third-party crate dependency. FEATURES.md is the imported catalog used by build.rs.

## Development

From rust/ run `cargo test -j 6 --release -p loom-compiler` and `cargo build -j 6 --release -p loom-compiler`. No network is required.

The binary fixtures in tests/bytecode.rs cover successive format versions and come from the Swift CLI. The AST fixtures are historical parser cases from the import.

`loom-compile OUTPUT PROFILE MODULES < paths.txt` compiles the files listed one per line and writes the bytecode, output, diagnostics and status of each to the new directory OUTPUT. Use `-` for no profile or no modules. It exits with 0 even if a file has errors, so read the `.status` files. Imports stay inside the nearest parent directory named `Loom`, or the directory of the input. Do not use this development executable on external input.

## Source CLI preview

Build the engine-free `loomc-source` and batch compiler with `cargo build --release -j 6 -p loom-compiler` in `rust/`. Build the combined `loomc` with `cargo build --release -j 6 -p loom-cli`. It delegates source tools to `loom-tools` and looks for a sibling `loomc-runtime` for execution commands. The companion is pending the switch. Neither program is installed in the application.

Compile with a source path, `-o`, `--dump`, `--skip-modules`, `--profile`, `--prelude` and repeatable `--library`. Profile files use `profile.json`. Use `--modules` for the Telegram module directory. Compare source commands, exit status, standard streams and output files with `python3 -B compiler/transcripts.py --swift /path/to/loomc --rust target/release/loomc`.

The batch binary and loomc use the same compilation driver. Set `LOOM_DUMP=1` to include the compiled instructions in the output of the batch binary.

The proof binary also accepts `loom-compile OUTPUT PROFILE MODULES --document TRUST` with a trust level of `app`, `user` or `untrusted`. This writes the documents before Metal library embedding. Without the option embedding is included.

For source ranges, set `LOOM_SOURCE_MAP=1` and use `--document TRUST`. This mode matches Swift’s `compileWithSourceMap` before unused expressions and actions are stripped. Each successful input also writes a `.map` file with one line per node in node-index order. The three decimal fields give the node index, inclusive UTF-16 start and exclusive UTF-16 end. The public Rust entry point is `compile_with_source_map`.

Inspection also returns `Compiled::document_functions`. Each pure function carries its expression index in this document and its parameter count. Actions identify whether they are asynchronous. Higher-order functions have a distinct entry. The batch binary writes the ordered entries to `.functions` alongside the source ranges.

The inspection result includes the component call tree and source sites for surviving nodes. The batch binary writes these to `.symbols` in a fixed order.
