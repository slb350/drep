# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Keep the private sccache socket path short on workers with a deep
  runtime directory. Mutation scratch and compiler caches stay on disk.

### Changed

- Renamed two Rust test modules so offline workers include both suites
  while still excluding credential files.

## [3.3.1] - 2026-12-30

### Fixed

- Oversized diffs now trim unchanged context and, when necessary, split
  into requests of at most 256 KiB. Drep preserves every changed line,
  reuses cached parts and reports a file as reviewed only when all parts
  succeed.

## [3.3.0] - 2026-12-30

### Added

- Review Blood sources and manifests in named, directory, staged and
  push checks. Blood projects now require `blood` on PATH. Drep runs
  frozen lint with compiler diagnostics and also runs Bandage when
  `bandage.toml` is present.

## [3.2.4] - 2026-12-29

### Changed

- Refresh the Rust 1.88-compatible lockfile with no advisory behind any move:
  `cargo audit` and `osv-scanner` report no vulnerabilities, warnings or findings
  before or after. Nineteen packages update; `sirocco` and `adler32furious` are
  added only as optional, uncompiled `flate2` entries. `open-agent-sdk` 0.11.14
  to 0.11.16 carries its fetched changelog's streaming and request-preparation
  fixes without a public API change. The four reported dependency holds remain
  in place.

### Security

- A C or Ruby file whose name its linter would rewrite fails the check instead
  of passing unlinted. cppcheck deletes `"` from a path and turns `\` into `/`,
  and RuboCop reads a path holding `*` as a glob. A commit adding `ev"il.c`
  beside a benign `evil.c` made cppcheck 2.23.0 check `evil.c` alone and exit
  clean, which hid an out-of-bounds write, and `e*[v].rb` beside `ev.rb` did the
  same to RuboCop 1.93.0. Such a file now makes that tool's run unavailable,
  naming the file and the character, and `check` exits 2 until it is renamed.

### Performance

- Staged and branch checks reuse configuration lookups across files that
  share a directory and index conflicting paths by their parent directory.
- Large checks use less memory during cache preflight and while waiting for
  provider capacity. A slow fallback can keep reviewing one file while the
  primary takes the next. Findings still follow input order.
- `lint-docs` skips unnecessary HTML and link scans on ordinary prose.
  Unmatched brackets and unclosed HTML blocks no longer trigger repeated
  searches through the remaining text.

### Fixed

- The provider chain now rejects concurrency limits that would stall requests
  or panic during setup, including limits supplied directly by library callers.
  `doctor` reports these invalid limits after applying site policy.

## [3.2.3] - 2026-12-26

### Changed

- `check` and `doctor` reuse configuration lookups across sibling directories.
  `check` scans the Git index once for flags and filters, avoids copying UTF-8
  diffs, and builds the set of reviewable lines only for payloads that fit.
- Staged checks use Git’s built-in first-commit handling to skip a separate
  lookup of `HEAD`.
- `lint-docs --staged` reads multiple documents in one Git process, with
  individual reads for filenames the batch protocol cannot represent.

## [3.2.2] - 2026-12-23

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit`
  and `osv-scanner` reported no vulnerability or OSV finding before the update and nothing
  after it, and nothing is ignored or allowlisted. The substantive moves are `open-agent-sdk`
  0.11.14, which stops retrying a request that could never be built - such as an invalid
  `base_url` - through the whole backoff budget; `openssl` 0.10.83, which fixes undefined
  behavior in the PSK and PEM password callbacks and in the AES key-wrap paths; and
  `openssl-sys` 0.9.119 with `openssl-src` 400.1.0, whose `vendored` feature now builds
  OpenSSL 4, so the arm64 Linux cross build carries OpenSSL 4.1.0 where it carried 3.6.3.
  `tokio` 1.55.0 no longer enables `parking_lot` under `full` and moves its Windows API
  bindings to `windows-bindgen`, `tracing` 0.1.45 and `cc` 1.15.0 carry minor fixes, and
  `smallvec` 1.16.7, `httpdate` 1.0.4, `libc` 0.2.192 and `autocfg` 1.5.2 are patch updates;
  `hyper-rustls` 0.27.11 and `zlib-rs` 0.6.10 move in the lockfile only, because no target
  instances either. Every gate the refresh runs passed after the update, so no package was
  held back because it broke one; the three held-back entries keep their existing reasons.

### Security

- A file whose name begins with `@` is linted as a file. checkstyle and ktlint
  read an `@name` argument as a file of further arguments, and both do so by
  default. A commit adding `@Evil.java` beside an `Evil.java` whose comment read
  `-x Real -x @` made checkstyle 14.5.0 skip every other file it was handed and
  exit clean, and `val note = "!RealK.kt"` in `EvilK.kt` did the same to ktlint
  2.0.0 for `@EvilK.kt`. `check --staged` then reported no linter finding for
  any of the six files, although four broke the project's configured rules. Such
  a name now reaches the tool as `./@Evil.java`, the guard already applied to
  names beginning with `-`.

## [3.2.1] - 2026-12-18

### Fixed

- Push review rounds now follow the base commit. Local fixes share the
  three-round default, and a new remote base gets a fresh budget.
- Only fresh findings that block under `--fail-on` consume a round. A complete
  passing cache-only retry clears that cycle. Staged subsets cannot clear it.

## [3.2.0] - 2026-12-17

### Added

- GDScript (`.gd`) and Godot Shader (`.gdshader`, `.gdshaderinc`) now receive
  separate Godot 4.x semantic reviews and appear in `drep doctor`. Upgrading
  brings these previously skipped files into the configured provider's review
  scope. Only `gdlintrc` or `.gdlintrc` enables deterministic gdlint checks.
- The pre-commit manifest selects source paths directly for staged and full
  checks, including shaders without an identify tag. The push hook always
  invokes the ref adapter, including for files present only on the pushed tip.

## [3.1.14] - 2026-12-17

### Changed

- Update the pinned CI tool installer from taiki-e/install-action v2.90.12 to v2.90.19 in the Rust and weekly
  mutation workflows.

## [3.1.13] - 2026-12-16

### Security

- A Codex review can no longer view local images or start subagents. Codex CLI turns its
  `view_image` tool on by default, and current releases offer the model a `collaboration`
  namespace that spawns subagents, which `--disable multi_agent` no longer reaches. Run with
  drep's arguments, Codex 0.177.4 and 0.150.0 offered both. A `view_image` call made through
  Codex's JavaScript tool host read a PNG from outside the review's empty working directory and
  sent it to the model, and the event stream drep checks for tool activity showed nothing but
  the final message, so drep accepted the review as clean. drep now passes
  `--disable view_image` and `-c agents.enabled=false`, and the same run fails with
  `tools.view_image is not a function`.
- The lockfile takes `serde_json` 1.0.156 to 1.0.157 and `Cargo.toml` declares `serde_json = "1.0.157"` as a
  floor, for the two advisories `cargo audit` and `osv-scanner` reported against 1.0.156; their RustSec records,
  fetched this run, are the source for this. `RUSTSEC-2026-0649` reports that deserializing
  `serde_json::value::RawValue` from a `serde_json::Map<String, Value>` holding untrusted data could yield content
  that is not a single valid JSON value - a string smuggling a comma or newline into the structure `RawValue` is
  commonly embedded into - affecting `>=1.0.131, <1.0.157`. `RUSTSEC-2026-0650` reports that a crafted input using
  the `$serde_json::private::RawValue` marker bypasses the deserializer's 128-level nesting-depth guard and
  overflows the stack while parsing a `Value`, affecting `>=1.0.29, <1.0.157`; the record categorises it as a
  denial of service. 1.0.157 is the release that fixes both; its published sources change `raw.rs` and `de.rs`,
  where both advisories place the fix.
- drep reaches 0650, not 0649. Nothing in the tree deserializes `RawValue`, and the record states that
  `from_str`/`from_slice`/`from_reader` and `from_value` deserialization is not affected by it; 0650 names plain
  `Value` parsing, and drep parses untrusted model output, Codex JSONL lines and tool output with
  `serde_json::from_str::<Value>`, so the floor closes a live route rather than only one closed by the lockfile.
  The lock pins this checkout and a packaged build, but a consumer resolving `drep-ai` from the registry takes
  whatever its own resolver prefers, and neither drep's former `^1.0` requirement nor `reqwest`'s `^1.0` excludes
  the vulnerable range. `^1.0.157` sits inside every parent's requirement, so `cargo tree -i serde_json` still
  prints a single `serde_json v1.0.157` over drep, `open-agent-sdk` and `reqwest` - one shared copy - and it
  excludes a major line, so it cannot force a second. `open-agent-sdk` 0.11.13 declares the same floor, but the
  `open-agent-sdk = "0.11.3"` bound still admits 0.11.3 through 0.11.12, which declare none, so drep's floor is
  not redundant. No advisory is ignored or allowlisted: there is no `audit.toml` and no ignore entry.
- The update's other security-relevant moves: the yanked `serde`, `serde_core` and `serde_derive` 1.0.229 the
  audit warned about are replaced with 1.0.230, which fresh resolution excludes anyway, so no floor is needed;
  and `open-agent-sdk` 0.11.12 to 0.11.13, whose own changelog cites both advisories above, declares the same
  `serde_json` floor and changes no public API. The remaining moves - `cc` 1.14.0, `hyper` 1.13.1, `tokio`
  1.54.2, `mio` 1.2.6, `socket2` 0.6.7, `rand` 0.10.5 and the rest - are the ordinary Rust 1.88-compatible
  refresh; `rustls` 0.23.49 moves in the lockfile only, because nothing in the resolved graph compiles it.

## [3.1.12] - 2026-12-09

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit`
  and `osv-scanner` reported no vulnerability or OSV finding before the update and nothing
  after it, and nothing is ignored or allowlisted - there is still no `audit.toml` and no ignore
  entry. The audit's one warning before the update was the yanked `pin-project-lite` 0.2.18,
  which the update replaces with 0.2.19; that release's own changelog cites a `PinnedDrop`
  parse bug as the reason 0.2.18 was yanked. The substantive moves are `blake3` 1.8.9, which
  fixes out-of-bounds reads in its AVX2 and AVX-512 assembly (a direct dependency, compiled
  into every release binary), `serde_json` 1.0.156, which fixes invalid UTF-8 in one
  deserialization error message, and `http` 1.6.0, which trims header-map size and speeds up
  URI parsing; `cc` 1.13.0 inherits `RUSTFLAGS` only when compiling for Cargo's target, which
  concerns the arm64 Linux cross build, and `rustls` 0.23.48 moves in the lockfile only,
  because nothing in the resolved graph compiles it. Every gate the refresh runs -
  `cargo fmt --all --check`, `cargo clippy --all-targets --all-features`,
  `cargo test --all-targets --all-features`, `cargo test --doc --all-features`,
  `RUSTDOCFLAGS=-D warnings cargo doc --no-deps --all-features --document-private-items` and
  `cargo +1.88 check` - passed after the update, so no package was held back because it broke
  one.

### Fixed

- An API key holding a non-ASCII character, such as a non-breaking space or a curly quote
  picked up from a web page, is refused where it enters: `drep auth login` and an
  `api_key_command` report it as unusable, and a key from `${VAR}`, a literal `api_key` or
  the store makes the provider's configuration fatal at startup. `http` 1.6.0 rejects such a
  key in the header the SDK builds from it, and the SDK reports that as a request error
  without a status, which drep read as a transport failure: the gate failed over to the
  next provider instead of stopping, as it does when the endpoint answers a bad key with a 401.
  The message names the `api_key` field and never quotes the key.

### Security

- A file that moves into review is reviewed. git detects renames by default,
  and a pure rename prints no hunk, so committing a `payload.txt` that no
  check reads and then renaming it to `payload.py` left the Python file with
  no hunk, no linter run and a clean exit from `check --staged`, `--diff` and
  the pre-push gate; an edited rename showed only the lines around its edits,
  and a `diff.renames=copies` copy behaved like a pure rename. A move now keeps
  git's rename view only when its source was already reviewed as the same
  language. Otherwise, including a rename between two languages such as
  `tool.py` to `tool.sh`, the diff is read again with `--no-renames` and the
  moved file is reviewed as the new file it is.

## [3.1.11] - 2026-12-02

### Security

- Review can no longer be evaded by a file name that carries padding (ASCII
  whitespace or control bytes) around its extension or claimed whole name. A
  branch under review chooses its own file names, and git hands drep those
  names back exactly as spelled - a trailing space unquoted, every other
  padding byte quoted and decoded - so a staged `evil.py` whose name ends in
  a space reached language detection with `Path::extension`'s answer
  `"py "`, matched no registered language, and left the file with no hunk,
  no failure and a clean exit: the primary pre-commit gate passed a source
  file it never reviewed. The same padding defeated `is_markdown` (a staged
  `doc.md` with a trailing space fell outside the doc gate's file class),
  the whole-name claims (a padded `Dockerfile` was not a Dockerfile), and
  `*.csproj` marker discovery (a project file named `Widget.csproj` with a
  trailing space left `dotnet format` unconfigured and the deterministic
  layer silently skipped). Every name classification now consults the name
  with its padding removed, exactly as it already folds case; the one
  definition is `languages::without_name_padding`.
- `lint-docs --staged` no longer reads git's name-only listings through the
  trimming git wrapper. `git diff --name-only` prints a leading or trailing
  space in a name unquoted, and `spawn_git` trimmed its whole output, so a
  `doc.md` whose name begins with a space, staged beside the unpadded
  `doc.md`, arrived as two unpadded lines: both `:0:` reads fetched the
  benign document while the attacker's was never
  analyzed, and the run reported clean. The diff queries now read their
  output verbatim through `spawn_git_verbatim` - a name may legitimately
  begin or end with whitespace of its own, and only a single-value answer is
  served by trimming it.

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit` and
  `osv-scanner` reported no vulnerability, warning or OSV finding against `main` before the update
  and nothing after it, and nothing is ignored or allowlisted - there is still no `audit.toml` and
  no ignore entry. Every gate the refresh runs - `cargo fmt --all --check`,
  `cargo clippy --all-targets --all-features`, `cargo test --all-targets --all-features`,
  `cargo test --doc --all-features`,
  `RUSTDOCFLAGS=-D warnings cargo doc --no-deps --all-features --document-private-items` and
  `cargo +1.88 check` - passed after the update, so no package was held back because it broke one.
  20 packages moved, the lock still resolves 255 of them, and none enters or leaves it.
- Two dependency edges move with those versions. `blake3` 1.8.8 requires `constant_time_eq ^0.6.2`
  where 1.8.7 required `^0.4.2`, which is the one entry to cross a major: its packaged `CHANGES`
  records the canonical repository moving to Codeberg and a build script that detects
  inline-assembly support from the rustc version, 0.6.1 a minimum-`rustversion` fix and 0.6.2 the
  AArch64 ILP32 build, and the two published `src` trees differ in those plumbing details and in
  no constant-time comparison. `rustversion` was already resolved here under `encoding_rs` and
  `wasm-bindgen`, so the new edge adds no package. `open-agent-sdk` 0.11.11 added a direct
  `url = "2.5.9"` requirement of its own, so `cargo tree -i url` now lists this crate,
  `open-agent-sdk`, `reqwest`, `tower-http` and `wiremock` under dev over a single `url v2.5.9`.
  `Cargo.toml`'s floor stays: the SDK's covers only a resolve that takes 0.11.11 or later, while
  `open-agent-sdk = "0.11.3"` still admits 0.11.3 through 0.11.10, which declare no `url`
  requirement, and neither `reqwest`'s `^2.4` - in 0.12.28 or in 0.13.5 - nor `tower-http`'s `^2.5`
  excludes 2.5.8.
- `open-agent-sdk` 0.11.10 to 0.11.12 is the move that touches the review backend, and its own
  `CHANGELOG.md` is the source for this. 0.11.11 stops an automatic tool loop from running
  `UserPromptSubmit` hooks on its own internal continuation - one that blocked empty prompts failed
  the loop after its tools had run - stops that continuation clearing a pending interrupt, and stops
  a tool schema of `{"type": "object"}` with no `properties` being sent as a tool with one required
  parameter named `type`. 0.11.12 is allocation work in streaming, image and request-assembly paths
  plus its own test and mutation speedups, and lists no public API change. drep is on neither fix:
  it calls `query()` with no hooks and no tool definitions.
- Four entries change what a build does beyond metadata. `toml` 1.2.3 and `toml_parser` 1.1.7
  "Error, rather than stack overflow in serde, for many dotted keys" - their own
  `crates/toml/CHANGELOG.md` and `crates/toml_parser/CHANGELOG.md` - which is the parser drep runs
  on the local `drep.toml` and on `.drep/acknowledgements.toml`, a path a branch under review
  writes. `ignore` 0.4.35 and `globset` 0.4.22 are one upstream range, both tagged from commit
  `669cb4c`, and among its 76 commits the ones the file walk reaches are: keep reading ignore files
  after an invalid UTF-8 line, treat a lone `!` gitignore line as a no-op, parse trailing spaces in
  gitignore patterns, keep the builder root in an empty matcher, detect symlink loops above the
  search root, bound `{...}` alternate nesting depth to prevent a stack overflow, exclude the path
  separator from a character class, and fix `matches_all` across required extensions. `arrayvec`
  0.7.9 fixes undefined behaviour in the `IntoIter` slice, `Clone` and `Debug` methods and a
  stacked-borrows violation on the `retain` panic path, under `blake3`, which computes
  acknowledgement fingerprints. `ipnet` 2.12.3 rejects IPv4 octets with a leading zero and
  compressed IPv6 addresses with too many groups (its packaged `RELEASES.md`), through `hyper-util`
  and `reqwest`.
- `hyper` 1.13.0 and `h2` 0.4.21 are the stack a streamed review response travels on, and neither
  release calls itself a security release. `hyper` fails a parked h2 request with a connection error
  when the connection closes, stops `SendRequest` reporting ready while a request is still pending,
  treats a final body chunk shorter than `Content-Length` as an error, drops `Content-Length` when a
  response also carries `Transfer-Encoding`, strips every header named in a `Connection` header and
  drains in-flight requests before dispatcher shutdown. `h2` preserves a received `END_STREAM`
  across a connection error or EOF, requeues flow-control credit released when the receive window
  shrinks, keeps GOAWAY errors, never indexes sensitive exact dynamic-table HPACK matches, and
  retunes its concurrent-reset-stream defaults. `clap` and `clap_builder` 4.6.10 reduce
  per-argument parse overhead. `anyhow` 1.0.105 makes reallocated boxed errors downcastable and
  raises its minimum tested compiler to 1.88, this crate's floor.
- The rest are narrow or off the compiled path. `cc` 1.12.0 passes `CPPFLAGS` to C and C++ compiles,
  guards a null `BSTR` and a COM enumerator infinite loop in `find-msvc-tools` 0.1.16 and regenerates
  target info; `cc` is a build-dependency of `blake3` for its C intrinsics and of `openssl-sys` on
  the vendored-OpenSSL arm64 Linux cross build. `crc32fast` 1.5.6 caches the detected x86 kernel and
  builds the aarch64 PMULL kernel only with `neon`, on the `flate2` path AGENTS.md keeps enabled for
  models.dev's compressed responses. `async-compression` 0.4.53 and 0.4.54
  and `compression-codecs` 0.4.49 add a `zrip` zstd backend and reject brotli large-window streams by
  default, and drep compiles neither codec - `cargo tree --target x86_64-unknown-linux-gnu -i brotli`
  matches no package, because only reqwest's `gzip` feature is on. `zlib-rs` 0.6.9 is likewise
  recorded as a `flate2` dependency that no target instances: `cargo tree --target all -i zlib-rs`
  prints nothing.
- Three packages are held back, none forced and none behind an advisory. `reqwest` stays at 0.12.28,
  behind 0.13.5: 0.13 is semver-major and so outside `Cargo.toml`'s `0.12`, and `open-agent-sdk`
  0.11.12's index entry still requires `reqwest ^0.12.28`, whose copy drep shares rather than
  building a second HTTP and TLS stack into every binary; the index gives 0.13.5 `rust_version`
  1.85.0, so this hold is not the MSRV. `ordered-float` stays at 5.4.0, behind 5.5.1, whose index
  entry declares `rust_version` 1.90 against this crate's 1.88 floor; it reaches the graph through
  `saphyr` alone, so no release binary carries it. `saphyr` stays at 0.2.2, behind 0.4.1, whose index
  entry declares `rust_version` 1.85.0: the hold is the declared `0.2.2` requirement rather than the
  floor, because within `0.x` every minor version is an API break and 0.4 is two of them ahead, so
  taking it migrates the release-contract test rather than refreshing the lock. `Cargo.toml`'s
  `[dev-dependencies]` comment and the comment above the `url` floor are updated to match this run.

## [3.1.10] - 2026-11-23

### Security

- Redacted endpoint credentials (`user:password@`) across all remaining `Debug` and error paths
  (`AuthStore::Debug`, `AuthStore::set` errors, `wizard::Plan::Debug`, and `ChoiceBackend::Debug`).
- Bounded Codex `MalformedFinal` error excerpts (`DETAIL_EXCERPT_CHARS`) and preserved structured
  `ReadBoundedError` variants across Codex capture readers.
- Made `drep init`'s `.gitignore` updates atomic via a private sibling temporary file, closing the
  in-place truncation and symlink-swap window, and fixed the dangling-symlink pre-settlement check
  in `drep init` so existing dangling symlinks are settled before keys are stored.
- A `go vet` failure no longer prints `go list`'s reason raw. When `go list` cannot place a
  requested directory in the workspace, as for a module `go.work` does not use, its message names
  the directory unquoted, and its JSON escapes decode back into the directory's own bytes. A branch
  adding a Go file under a directory whose name held an OSC 52 clipboard write put that write, and
  the line break go adds to the message, into `drep check`'s failure block. The reason is now
  bounded and stripped of control characters through the runner's `stream_detail`, as every other
  tool stream already is.
- The lockfile takes `url` 2.5.8 to 2.5.9 and `Cargo.toml` declares `url = "2.5.9"` as a floor, for
  `RUSTSEC-2026-0592` (alias `GHSA-hrj5-67jp-wqp9`), whose own record is the source for this: through
  2.5.8, `Url::origin()` handled a `blob:` URL by parsing its path as another URL and calling itself
  on the result whatever that inner URL's scheme was, so `Url::parse()` of 10,000 `blob:` prefixes
  followed by `https://example.com/` - 50,020 bytes - and one call to `origin()` overflowed the
  default 2 MiB stack of a spawned thread. A stack overflow aborts the process and `catch_unwind()`
  does not catch it, so one such URL crashes any program calling `Url::origin()` or
  `url::quirks::origin()` on untrusted input. 2.5.9 follows the URL Standard: it takes the inner
  origin only for `http`, `https` and `file`, returns an opaque origin otherwise and never calls
  itself. The published sources agree - 2.5.8's `origin.rs` recurses unconditionally where 2.5.9's
  matches on the inner scheme - and 2.5.9 therefore answers `blob:ws://...` and nested `blob:` with
  an opaque origin where 2.5.8 answered with a tuple origin.
- drep does not reach the defect today. The advisory names `url::Url::origin` and
  `url::quirks::origin` as the affected functions; grepping every crate source the graph extracts
  locally - 276 crate versions, including both sides of every move below - finds those two referenced
  nowhere but inside `url` itself, and drep's own use of the crate is the single `reqwest::Url::parse`
  in `auth::display_endpoint`. The bound closes a route rather than fixing a live defect, and the
  comment above it says so.
- The lockfile alone is not the fix here, unlike the `rustls` entries this lock records with no target
  building them: `url` is compiled into every release target through the HTTP client, the lock pins
  this checkout and a packaged build but a consumer resolving `drep-ai` from the registry takes what
  its own resolver prefers, and neither `reqwest`'s `^2.4` nor `tower-http`'s `^2.5` can be tightened
  from here. `^2.5.9` sits inside both, so the graph keeps one shared copy - `cargo tree -i url` still
  prints a single `url v2.5.9` - and the bound excludes a major line, so it cannot force a second copy
  either. No advisory is ignored or allowlisted: no `audit.toml` and no ignore entry exists.

### Fixed

- Fixed Codex readiness probing timing out on machines with large Codex session histories by
  probing `codex --version` and `codex -c forced_login_method="chatgpt" login status` instead of
  `codex doctor --json` (whose SQLite integrity and rollout-parity scans can exceed 2 minutes).
- Updated `.pre-commit-hooks.yaml` `types_or` to cover all 23 registered languages introduced in
  v3.0 (adding `c`, `c++`, `c#`, `dockerfile`, `elixir`, `groovy`, `java`, `kotlin`, `lua`, `php`,
  `ruby`, `scala`, `shell`, `sql`, `svelte`, `swift`, `terraform`, and `vue`) and pinned its
  coverage in `tests/integration/published_hooks.rs`.
- Fixed `diff::uncommitted::flagged_differences` double-joining a relative `root` onto paths
  already prefixed with `root`.
- Made `review_budget::Budget::reset` tolerate concurrent lease removals (`NotFound`) and compute
  retention in a single `read_dir` pass.
- Updated `taiki-e/install-action` in `.github/build-setup.yml` to `v2.90.6` and regenerated
  `.github/workflows/release.yml` via `dist generate`.
- A remote mutation run no longer leaves live named pipes in the checkout. `scripts/mutants-remote.sh` kept its SSH
  session's two control pipes under `target/mutants/remote-session-*` for the whole run, so a `grep -r` over the
  checkout could open one, read the transport's messages and hang both processes; one such search stalled a run for 25
  minutes. The pipes are now made under the mutation scratch root beside the checkout and removed as soon as both ends
  are open. The EXIT and PIPE traps are installed before the pipes are made, the EXIT trap kills any session job still
  running, and each run first removes the session directories a killed run left behind in either place, stopping with an
  error if one cannot be removed. A failed result mirror now shows rsync's error beside its warning.
  `tests/mutants-remote.sh` checks this against ssh, rsync and mkfifo stand-ins, and `validate` and the macOS test job
  now stop after an hour instead of six.
- A remote mutation run that ends early now stops its SSH session under bash 5. `scripts/mutants-remote.sh` backgrounded
  the session through a shell function, which bash runs in a subshell; bash 3.2 skipped that fork for the function's
  trailing `command ssh`, but bash 5 does not, so the cleanup killed and reaped the subshell and left ssh running with
  the checkout and host locks. The session now starts through `ai1_ssh_session`, which execs ssh, so the job is ssh
  itself on every bash.

### Changed

- Pooled `open_agent::Client` instances inside `LlmClient` to reuse HTTP/TLS connections across
  files while clearing conversation history on every clean completion and discarding clients on
  transport errors.
- Reduced git subprocess overhead in `drep check --staged` and `--diff` by sharing a single
  working-tree view, avoiding eager `has_head` probes, streaming filtered diff parsing, and running
  independent `git` queries concurrently in `Budget::for_repo` and `hooks::install`.
- Gated response-cache eviction on actual writes, offloaded eviction via `spawn_blocking`, switched
  `Cache::get` to a single open/stat read, and pre-hashed `(system_prompt, content)` once per
  failover chain.
- Memoized deterministic tool workspace root discovery (`ConfigCache`), merged shared cross-language
  tools (`eslint`, `cppcheck`) into one invocation per workspace, scanned glob config markers with a
  single `read_dir`, and parsed `drep.toml` once in `drep doctor`.
- Bounded payload rendering memory (`render_within`), cached per-language system prompts, avoided
  cloning the model-quirks registry on cache hits, avoided allocating on clean `json_parsing`,
  `acknowledgements`, `files::is_ignored_dir`, and `languages::detect` lookups, accelerated
  `docs` linting, and deferred Tokio runtime creation for synchronous CLI subcommands.
- Consolidated atomic sibling-temp file publication (`atomic_file`), named-path rejection mapping
  (`FailureReason::from_rejected`), raw TOML entry predicates, and `diff::repository_root`.
- Consolidated all seven top-level integration test crates into a single binary at
  `tests/integration/main.rs` and disabled the empty `[[bin]]` test harness (`test = false`) and
  `[lib]` doctest pass (`doctest = false`) in `Cargo.toml`, cutting per-mutant compilation and
  linking from 11 compilations / 10 links to 4 compilations / 3 links with zero change to test or
  mutant coverage.
- Accelerated mutation testing in `scripts/mutants-run.sh` and CI (`rust.yml`, `mutants.yml`)
  without excluding any mutants: disabled DWARF debuginfo on mutation builds
  (`CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_PROFILE_DEV_DEBUG=0`), capped per-worker test threads,
  added `.config/nextest.toml` (`[profile.mutants]` fail-fast and 10s/30s per-test timeouts so
  infinite-loop mutants fail in seconds instead of waiting out the 120s suite floor), and wired
  pinned `cargo-nextest@0.9.152` and `sccache@0.19.0` (private per-run Unix socket, persistent
  bounded disk cache beside the checkout, clean server shutdown on exit).
- The Rust 1.88-compatible lockfile refresh that carries it: `cargo audit` and `osv-scanner` reported
  that one vulnerability against `main` before the update and nothing after it, and every gate the
  refresh runs - `cargo fmt --all --check`, `cargo clippy --all-targets --all-features`,
  `cargo test --all-targets --all-features`, `cargo test --doc --all-features`,
  `RUSTDOCFLAGS=-D warnings cargo doc --no-deps --all-features --document-private-items` and
  `cargo +1.88 check` - passed after the update, so no package was held back because it broke one.
  19 packages moved, the lock still holds 255 of them, and the only dependency-edge change is the
  `url` floor above; every other move is a compatible bump inside a bound this file already declared.
- Four of these change what a build does beyond the advisory, each from the upstream source fetched
  for it. `toml` 1.2.2 and `toml_parser` 1.1.6 "handle a stack overflow on invalid TOML files" (their
  own `crates/toml/CHANGELOG.md` and `crates/toml_parser/CHANGELOG.md`), and that is the parser drep
  runs over the local `drep.toml` and over `.drep/acknowledgements.toml`, which a branch under review
  writes.
  `walkdir` 2.5.1 detects symlink loops above the root of the walk (v2.5.0...v2.5.1), under `ignore`,
  which drives the walk `drep check` performs. `regex` 1.13.2 fixes incorrect match offsets for
  alternations whose branches start with the same repetition, a `BoundedBacktracker` panic when the
  haystack exceeds its capacity and a `PikeVM` panic on excess capture slots, and drep matches its
  fence, tool-output and payload patterns through it. `bytes` 1.12.2 fixes sign extension in
  `try_get_int` and `try_get_int_le` and preserves buffer order in `Chain::chunks_vectored`, on the
  `h2` and `hyper` buffers a streamed review response is assembled from.
- `url` 2.5.9 and `form_urlencoded` 1.2.3 are one release upstream (`servo/rust-url`, the tag range
  v2.5.8...v2.5.9, whose last commit bumps both), and besides the origin fix that range carries parser
  work the endpoint parse reaches: percent-encoding `^` in a path, preserving the host in `file:` URLs
  containing drive letters, rejecting backslashes in the port state of non-special URLs, and a
  quadratic parse of `..` segments after a long authority. The `form_urlencoded` half is
  `Serializer::for_suffix`, whose published source shows a `panic!("invalid length ...")` replaced by
  clamping `start_position` to the target's length. `clap` 4.6.9 keeps the derive from raising
  `unused_result` and 4.6.8 reduced its `dev`-profile stack usage, while `clap_lex` 1.1.2 ships
  sources byte-identical to 1.1.1 - the move is its lockfile and metadata alone.
- The rest are narrow, each from its changelog or, where none is published, from the commits between
  the two tags: `hashbrown` 0.17.2 no longer leaks the allocator when an empty table is dropped and
  keeps `ProbeSeq::move_next` in wrapping arithmetic; `bstr` 1.14.0 moves to Unicode 18; `zeroize`
  1.9.2 implements `optimization_barrier` with `core::hint::black_box` where `asm!` is unstable and
  optimizes slice zeroization; `compression-codecs` 0.4.48 adds a `zrip` zstd backend, which is not
  the backend the `gzip` feature builds; `pin-project-lite` 0.2.18 fixes a `Drop` implementation check
  for an always-unsized type; `cc` 1.11.3 is documentation about the archiver arguments it passes on
  MSVC targets, and `cc` is what the vendored-OpenSSL arm64 Linux cross build compiles; `smallvec`
  1.16.6 is the repository metadata pointing at `smallvec/smallvec` plus its release workflow and
  style, its published `src` differing only in import and `where`-clause formatting. `regex-automata`
  0.4.19 and `regex-syntax` 0.8.12 are the same 1.13.2 release, whose changelog names the
  `regex-syntax` fixes inside it. Neither `bstr`, `walkdir` nor `smallvec` publishes a changelog.
- Three packages are held back, none forced and none behind an advisory. `reqwest` stays at 0.12.28,
  behind 0.13.5: 0.13 is semver-major and so outside `Cargo.toml`'s `0.12`, and `open-agent-sdk`
  0.11.10's index entry still requires `reqwest ^0.12.28`, whose copy drep shares rather than building
  a second one; the index gives 0.13.5 `rust_version` 1.85.0, so this hold is not the MSRV.
  `ordered-float` stays at 5.4.0, behind 5.5.1, whose index entry declares `rust_version` 1.90 against
  this crate's 1.88 floor; it reaches the development graph through `saphyr` alone, so no release
  binary carries it. `saphyr` stays at 0.2.2, behind 0.4.0, whose index entry declares `rust_version`
  1.85.0: the hold is the declared `0.2.2` requirement rather than the floor, because within `0.x`
  every minor version is an API break and 0.4 is two of them ahead, so taking it migrates the
  release-contract test rather than refreshing the lock.

## [3.1.9] - 2026-11-22

### Changed

- Updated the GitHub Actions pins for the Rust CI cache, the mutation-test installer, and
  crates.io trusted publishing. The mutation workflows still install `cargo-mutants` 27.1.0.

## [3.1.8] - 2026-11-18

### Changed

- The semantic review prompt for Python no longer asks the model to check PEP 8 naming and structure. ruff already
  enforces that style deterministically, and the semantic pass is told to omit nits, so the line only invited findings
  the pass is meant to skip.

## [3.1.7] - 2026-11-16

### Security

- A Codex backend failure no longer prints Codex CLI text raw. An event or item `type` the JSONL
  parser refused was quoted whole in the failure, and a JSON `\u001b` escape in it decodes into a
  real escape character, so a type holding one put an OSC 52 clipboard write or a forged report line
  into `drep check`'s failure block. The refused type is now quoted through `text::excerpt` at 64
  characters. A malformed event line's decoder error, which serde_json writes with the offending
  string value in full, is excerpted at 400 characters rather than reaching the terminal at up to
  1 MiB.

### Fixed

- `lint-docs` no longer reports a `bare_url`, a `link_syntax_invalid`, an `empty_heading` or a
  `missing_space_after_heading` inside an HTML block (CommonMark 0.31.2, section 4.6). A `<pre>`
  holding a `#include` or a `#!` line was reported as a malformed heading, and the text of a
  `<div>`, `<details>` or `<p align="center">` block as markdown, though a renderer passes all of it
  through as raw HTML. The new `docs::html_block` marks the lines of blocks that start at an
  indentation under four columns: `<pre`, `<script`, `<style` or `<textarea` (start condition 1) to a
  line holding any of their end tags, a processing instruction, declaration or CDATA section
  (conditions 3 to 5) to its closing marker, and a block-level tag from the spec's list
  (condition 6) or any complete tag alone on its line (condition 7) to the next blank line.
  Condition 7 cannot interrupt a paragraph, and no block starts inside a code fence or a closed
  comment. A block whose end marker never comes is plain text, as an unclosed comment already is,
  so one stray `<pre` does not silence the rest of the file. Comments (condition 2) keep their
  existing handling, and containers such as a quote are not tracked. `tab_character`, `long_line` and
  `trailing_whitespace` still fire inside a block.
- `go vet` is handed the package directory of each changed file, once, as `./dir`, in place of the files themselves.
  Handed files, it type-checks them as a package of their own, so a diff touching one file of a multi-file package
  reported every symbol the package's other files declare as an `undefined` finding, and a diff spanning two directories
  failed with "named files must all be in one directory", which made `drep check` exit 2 on any Go change across
  packages. Its findings are now narrowed back to the changed files, as clippy's and tsc's are, so a pre-existing
  finding in an untouched file of the same package does not block. `ToolSpec::accepts_files` is replaced by
  `ToolSpec::arguments`, a `ToolArguments` of `Files`, `GoPackages` or `Project`.
- `go list -e -json` runs before `go vet`, because one directory with no buildable file, such as a `tools.go` behind
  `//go:build tools`, or one package with an unresolvable import aborts vet for every package in the call. A changed
  file the build excludes is now reported in the new `ToolOutcome::excluded` and is neither failed nor counted as
  compiled, the same as CI's `go vet ./...` treats it, and a package that fails to load reports its load errors as
  findings. A file whose `//go:build` line does not parse is vetted, not excluded, so it surfaces as that package's load
  error, and a directory `go` cannot place in the workspace makes the tool `Unavailable` with `go`'s own reason. Those,
  and every type-check failure `go vet` reports, block wherever they point: a commit that changes a signature in one
  file breaks the call in another, and the package that did not compile was not vetted. Such a finding in a file the
  commit did not touch is named from the repository root. A compile failure in a dependency, which `go list` does not
  see and `go vet` prints with no `vet:` prefix in a directory it was not handed, is kept the same way.

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit` and
  `osv-scanner` reported no vulnerability, no warning and no OSV finding against the committed
  `Cargo.lock` before the update, and none after it, so no `Cargo.toml` requirement changed and no
  advisory is ignored or allowlisted. 12 packages moved and the lock still holds 255 of them - no
  package was added or removed and no dependency edge changed, only versions, checksums and the
  `syn` version each proc-macro dependent names. The two direct dependencies are `open-agent-sdk`
  0.11.9 to 0.11.10 and `rpassword` 7.5.4 to 7.5.5; the rest arrive through them and through
  `reqwest`, `tokio` and the derive crates: `crc32fast` 1.5.4 to 1.5.5 on the `gzip` path that
  decodes the compressed models.dev response, under `flate2`, `compression-codecs`,
  `async-compression` and `tower-http`; `rustls-pki-types` 1.15.1 to 1.16.0 through `reqwest`;
  `rand` 0.10.3 to 0.10.4 through `open-agent-sdk`; `mio` 1.2.4 to 1.2.5 and `errno` 0.3.14 to
  0.3.15 under `tokio` and `tempfile`; `itoa` 1.0.18 to 1.0.19 under `http`; `syn` 3.0.9 to 3.0.10
  for the derive macros; and `cc` 1.11.1 to 1.11.2 as `openssl-src`'s build dependency, which is the
  vendored OpenSSL compile the arm64 Linux release cross-build does. Two entries change no shipped
  binary: `bumpalo` 3.20.3 to 3.20.4 is reached only through `wasm-bindgen`'s macro chain, so no
  release target compiles it, and `rustls-webpki` 0.103.16 to 0.103.17 is recorded in the lock
  without being compiled. Both are confirmed by `cargo tree --target all -i <name>` for the targets
  drep builds, the check already recorded for the `rustls` family.
- Two of these are worth a run's attention, each from the upstream source fetched for it.
  open-agent-sdk 0.11.10 lands two wire-protocol tolerances (its `CHANGELOG.md` at the repository
  URL): a `base_url` with a trailing slash no longer posts to `/v1//chat/completions`, which strict
  servers answer with 404 - `complete_json` hands the SDK `LlmClient::base_url` exactly as
  `drep.toml` spells it, so an entry written `https://api.z.ai/v1/` sat in that path - and an SSE
  event whose `data` field is empty or whitespace-only is skipped like a comment keep-alive instead
  of failing the stream with `EOF while parsing a value`, a retryable error that lost the model's
  answer. Its `timeout` documentation now matches reqwest's total-deadline behaviour, and no public
  API changed. `rpassword` 7.5.5 restores the terminal's settings before raising SIGINT, on Unix and
  Windows (v7.5.4...v7.5.5): `drep init` reads a pasted key through it, so interrupting that prompt
  left the terminal with echo still off.
- The rest are narrow, each from its own release notes and, where the repository publishes no
  changelog, from the commit list between the two tags: `rustls-pki-types` 1.16.0 hardens
  `DnsName` (it rejects confusables with IPv4 addresses, strips a single trailing dot and gains
  `into_owned`), `crc32fast` 1.5.5 folds from 64 bytes with PMULL on aarch64, `cc` 1.11.2 keeps GCC
  from merging identical variables under AddressSanitizer and regenerates its target info, `rand`
  0.10.4 rejects an invalid `UniformDuration` sampler state when deserializing, `syn` 3.0.10 skips
  rescanning an operand whose scan already failed, `itoa` 1.0.19 fixes a no-panic link failure for
  non-constant integers, `errno` 0.3.15 adds QNX 8, mlibc and NuttX support and fixes linking on
  Fuchsia, `mio` 1.2.5 gives every Windows named-pipe operation its own `OVERLAPPED` and adds
  vectored I/O there, and `bumpalo` 3.20.4 stops rewriting the empty footer's `ptr` field.
  `rustls-webpki` 0.103.17 adds RFC 6962 signed-timestamp-frame decoding, in a crate no drep target
  compiles.
- Three packages are held back, none forced and none behind an advisory. `reqwest` stays at 0.12.28
  behind 0.13.5: the index gives 0.13.5 `rust_version` 1.85.0, so this hold is not the MSRV but the
  semver-major jump plus `open-agent-sdk`'s own index entry still requiring `reqwest ^0.12.28` -
  re-read for 0.11.10 this run - whose copy drep shares rather than building a second HTTP and TLS
  stack into every binary. `ordered-float` stays at 5.4.0 behind 5.5.1, the one genuine MSRV hold:
  5.5.0 and 5.5.1 both declare `rust_version` 1.90 against the 1.88 floor, and it reaches the graph
  through the `saphyr` dev-dependency alone, so no release binary carries it. `saphyr` stays at
  0.2.2 behind 0.3.4, whose index entry declares `rust_version` 1.85.0: that hold is the declared
  requirement, not the floor, because within `0.x` a minor version is an API break and taking 0.3 is
  a migration of the release-contract test rather than a `cargo update`. The `[dev-dependencies]`
  comment now names 0.3.4, which is what this refresh reports as available.
- The `check` unit tests that run the built binary find it under Rust 1.100's Cargo, whose new
  build-directory layout (Rust 1.100.0 release notes, cargo#17354) puts a unit-test executable
  under `<profile>/build/<package>/<hash>/out/` instead of `<profile>/deps/`. `assert_cmd`'s
  fallback looks beside `deps/` only, so 13 of them panicked with "`CARGO_BIN_EXE_drep` is unset".
  The fixture now walks up from the test executable to the nearest directory holding `drep`,
  stopping at Cargo's `CACHEDIR.TAG`. The old layout still resolves. No shipped behaviour changes.

## [3.1.6] - 2026-11-12

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit` and
  `osv-scanner` reported no vulnerability, no warning and no OSV finding against the committed
  `Cargo.lock` before the update, and none after it, so nothing is traced to a `Cargo.toml`
  requirement and no advisory is ignored or allowlisted. 15 packages moved and the lock still holds
  255 of them - no package was added or removed and no dependency edge changed, only versions and
  checksums. The two direct dependencies are `open-agent-sdk` 0.11.8 to 0.11.9 and `toml` 1.1.8 to
  1.2.1, whose index entries declare `rust_version` 1.85 and so sit under this crate's 1.88 floor.
  The rest arrive through them: the `gzip` path that decodes the compressed models.dev response -
  `async-compression` 0.4.51 to 0.4.52 with `compression-codecs` 0.4.46 to 0.4.47, `flate2` 1.1.10
  to 1.1.11 and `crc32fast` 1.5.3 to 1.5.4 - the native-TLS path - `openssl` 0.10.81 to 0.10.82 with
  `openssl-sys` 0.9.117 to 0.9.118, `mime` 0.3.17 to 0.3.18 and `cc` 1.10.0 to 1.11.1 - and
  `smallvec` 1.16.4 to 1.16.5 with `winnow` 1.0.4 to 1.0.5 and the `toml` support crates
  `serde_spanned` and `toml_datetime` 1.1.2 to 1.1.3 and `toml_writer` 1.1.3 to 1.2.0.
- Two of these are worth a run's attention, each from the upstream source fetched for it.
  open-agent-sdk 0.11.9: a tool-call delta streamed without an `index`, or with `null`, is now
  delivered instead of failing the whole stream with a `missing field` parse error, which was a
  retryable stream error that lost the model's call; a delta with no index but an `id` opens a new
  call emitted in arrival order and one with neither continues the most recent such call, indexed
  streams are unchanged, and the delta type is internal, so no public API changed. `openssl`
  0.10.82 fixes three memory-safety defects in its own changelog - an out-of-bounds write in
  `CipherCtxRef::cipher_update`, `cipher_update_vec` and `cipher_update_inplace` with the Triple-DES
  key wrap ciphers, an out-of-bounds write in `PkeyCtxRef::verify_recover` when the output buffer is
  shorter than the recovered data, and a use-after-free in `X509StoreContextRef::verify_cert` and
  `current_cert` called after `init` returned - and `openssl-sys` 0.9.118 accompanies it. No RustSec
  or OSV record covers either, drep's own audits included, so that bump is preventive rather than
  the fix for a listed advisory. Everything else is narrower: `flate2` 1.1.11 completes sync flushes
  across output-buffer boundaries and keeps gzip header read progress across an input error,
  `crc32fast` 1.5.4 bounds-checks its x86 SIMD loads and denies unsafe code outside the SIMD
  backends, `mime` 0.3.18 replaces a recursion with a loop to avoid a stack overflow, `cc` 1.11.1
  fixes `wasm32-none-component` target parsing, `winnow` 1.0.5 supports `usize` with `hex_uint`, and
  the `toml` family's 1.2 line is listed as performance work on serialization and deserialization
  with no parse-behaviour change - which matters because `drep.toml` is parsed with it.
- Three packages are held back, none forced and none behind an advisory. `reqwest` stays at 0.12.28
  behind 0.13.5: the index gives 0.13.5 `rust_version` 1.85.0, so this hold is not the MSRV but the
  semver-major jump plus `open-agent-sdk` 0.11.9's own index entry still requiring
  `reqwest ^0.12.28`, whose copy drep shares rather than building a second one - now recorded in the
  `Cargo.toml` comment next to the requirement. `ordered-float` stays at 5.4.0 behind 5.5.1, which
  declares `rust_version` 1.90 against the 1.88 floor and so is the one MSRV hold; it reaches the
  development graph through `saphyr` alone, so no release binary carries it. `saphyr` stays at 0.2.2
  behind 0.3.3, whose index entry declares `rust_version` 1.85.0: that hold is the declared
  requirement, not the floor, because within `0.x` a minor version is an API break and taking 0.3 is
  a migration of the release-contract test rather than a refresh.

### Fixed

- **Security:** a site policy's `refuse_markers` now covers a staged or branch review whose working
  tree holds a directory symbolic link. Staged, `--diff` and `--pre-commit-push` runs read every hunk
  from the object store of the repository they run in, but the marker probe asked git only about each
  hunk's working-tree directory. When the checked-out commit recorded `pkg` as a link into another,
  unmarked repository, or the working tree had an unstaged one, pushing a branch whose tip held
  `pkg/a.py` sent that file from the marked repository to the model, because the link target's
  repository answered the policy question. The repository the run is rooted in is now always probed as
  well. Each hunk's own directory is still probed, so a submodule printed under `diff.submodule=diff`
  keeps its own policy.
- **Security:** `lint-docs --staged`, the hook `drep init` installs, now lints the staged document whose
  name begins with a stage number and a colon. It read each staged file as `:<path>`, and git reads
  `:0:doc.md` as `doc.md` at merge stage 0. So a staged `0:doc.md` was linted with the content of the
  `doc.md` beside it, and its unclosed fence passed the hook. A staged `1:doc.md` failed the commit
  because merge stage 1 was not there. The stage is now always given explicitly, as `:0:<path>`.
- `lint-docs` now reads an indented line directly after an ATX heading or a thematic break as code
  (CommonMark 0.31.2, sections 4.1, 4.2 and 4.4). Both are one-line blocks that end the paragraph
  before them, so no blank line is needed, yet drep treated them as paragraph text and reported a
  `bare_url`, `tab_character` or `long_line` inside the sample that follows. `---` ends the paragraph
  above it whether it is a setext underline or a break. An unindented heading or break also closes an
  open list, and `- - -` is a break rather than a list item. `#hashtag`, seven `#`, a four-column
  indented `#` line and a `#` line inside a fence stay as they were. A setext underline that is not
  also a break (`=` of any length, or `-` and `--`) is still read as text.

## [3.1.5] - 2026-11-04

### Changed

- The Rust 1.88-compatible lockfile refresh, with no advisory behind any of it: `cargo audit` and
  `osv-scanner` reported no vulnerability, warning or OSV finding against `Cargo.lock` before the
  update and none after it. `open-agent-sdk` 0.11.7 to 0.11.8; `ignore` 0.4.33 to 0.4.34 with
  `globset` 0.4.20 to 0.4.21; `encoding_rs` 0.8.42 to 0.8.44 and `utf8_iter` 1.0.4 to 1.1.0, both
  under `reqwest` through `url` and `idna`, and the latter now listing `utf_types` 1.0.0 - the one
  package the lock gains, `Apache-2.0 OR MIT`, `rust-version` 1.83, published from
  `github.com/hsivonen/utf_types` by the author of `utf8_iter`; `log` 0.4.34 to 0.4.35 and
  `openssl-probe` 0.2.1 to 0.2.2, both on the native-TLS path (`log` also under `ignore`);
  `rustix` 1.1.5 to 1.1.6 through `tempfile`; and the `wasm-bindgen` family 0.2.129 to 0.2.130 with
  `wasm-bindgen-futures` 0.4.79 to 0.4.80 and `js-sys` and `web-sys` 0.3.106 to 0.3.107, which
  resolve only for `wasm32` targets and so compile into no drep binary. No `Cargo.toml` requirement
  changed, so each of these sits inside a bound this file already declared.
- open-agent-sdk 0.11.8 is the entry that changes what a review does at runtime, and its changelog
  is the source for this: a stream from an OpenAI-compatible server that omits `id`, `object`,
  `created` or `model` from its chunks - fields the SDK never reads, only `choices` - is no longer
  rejected with `Failed to parse SSE event data: missing field`, which lost the whole response as a
  retryable stream error, and a missing field now deserializes to its empty value. No public API
  changed, so `run_one_query` needs none. That release also moved the SDK's own `rustls-webpki`
  lock entry to 0.103.16 for `RUSTSEC-2026-0382`; drep took that version in 3.1.4, so this update
  carries no security fix of its own.
- Three packages are held back and none is behind an advisory. `reqwest` stays at 0.12.28, behind
  0.13.5: 0.13 is semver-major and so outside `Cargo.toml`' `0.12`, and `open-agent-sdk` 0.11.8's
  index entry still requires `reqwest ^0.12.28`, whose copy drep shares rather than building a
  second one - the index gives 0.13.5 `rust_version` 1.85.0, so this hold is not the MSRV.
  `ordered-float` stays at 5.4.0, behind 5.5.1, which declares `rust_version` 1.90 against this
  crate's 1.88 floor; it reaches the development graph through `saphyr` alone, so no release binary
  carries it. `saphyr` stays at 0.2.2, behind 0.3.3, whose index entry declares `rust_version`
  1.85.0: unlike `ordered-float` this hold is the declared requirement rather than the MSRV, because
  within `0.x` a minor version is an API break, and taking 0.3 is a migration of the release-contract
  test rather than a lockfile refresh.

### Fixed

- **Security:** an endpoint's `user:password@` no longer reaches drep's output. reqwest takes it out of
  the URL and sends it as HTTP Basic auth, so a gateway behind a password is configured as
  `endpoint = "https://drep:${GATEWAY_PASSWORD}@host/v1"`, and `${VAR}` expansion puts the secret in the
  loaded endpoint. `check`'s failover block and its `--format json` `endpoint` field printed that
  endpoint whole for every provider that served a file after a failover, which put the password in CI
  logs and saved reports. `drep doctor`'s and `drep init`'s provider listings, `drep auth list`, `login`
  and `logout`, and the `Debug` output of `LlmConfig` and `LlmClient` printed it too. Each now prints the
  endpoint as `https://<redacted>@host/v1` through `auth::display_endpoint`, which reads the URL with the
  parser reqwest uses and prints an endpoint that does not parse, or parses with no host, as
  `<redacted>` when it contains an `@`. An endpoint without a credential prints as written. The cache
  identity keeps the raw endpoint, so changing the password still starts the cache cold. `drep doctor`
  also no longer echoes an `api_key` that only *contains* a `${VAR}`: `sk-live-secret-${SUFFIX}` printed
  the literal part of the key, which is most of it. Only a value that is exactly one `${NAME}` is shown;
  any other value reads as "a literal value".
- `lint-docs` no longer reports a `bare_url`, a `tab_character`, a heading defect, a `long_line` or a
  `link_syntax_invalid` inside an indented code block (CommonMark 0.31.2, section 4.4). Four columns
  of indentation, a tab counting to the next tab stop, make a line code when it follows a blank line,
  another code line, a fence or the top of the file; blank lines between two code lines belong to the
  block, so they no longer count as a run of `multiple_blank_lines`. A line indented under a list
  item, and one that continues a paragraph, is still prose, because the item's content offset is not
  tracked and a miss there would hide a real finding. `trailing_whitespace` still fires in code. The
  rule lives in `docs::indented` and folds into the same per-line flag the fence check feeds, now
  named `Line::in_code`.

## [3.1.4] - 2026-10-28

### Changed

- **Security:** the lockfile takes `rustls-webpki` 0.103.15 to 0.103.16, the version RustSec lists as
  patched - `>=0.103.16, <0.104.0-alpha.1` - for `RUSTSEC-2026-0382` (CVE-2026-111943), which its own
  text describes as certificate paths containing distrusted emSign intermediate public keys being
  accepted when the configured trust anchors allow such paths, those private keys now being well
  known, and 0.103.16 rejecting paths that carry them. `rustls-webpki` is not a dependency of drep:
  `Cargo.lock` records it because it is `rustls`' certificate verifier and `reqwest` lists that TLS
  backend among its optional features, which neither drep (`native-tls-vendored`) nor `open-agent-sdk`
  0.11.7 (`json`, `stream`) enables, so `cargo tree --all-features --target all -i rustls-webpki`
  resolves nothing and no gate compiles it - the 1.88 build reaches `hyper-tls` and `native-tls` and
  stops there. The lockfile is therefore the whole fix: a `Cargo.toml` requirement cannot name a crate
  this one does not depend on, and adding one would build a second TLS stack into every release binary.
  No advisory is ignored or allowlisted: no `audit.toml` and no ignore entry exists.
- The rest of the Rust 1.88-compatible lockfile refresh: `open-agent-sdk` 0.11.6 to 0.11.7, `tokio`
  1.53.3 to 1.54.1, `cc` 1.8.0 to 1.10.0 with `find-msvc-tools` 0.1.14 to 0.1.15, the `icu_*` crates
  2.3.x to 2.4.0 with `tinystr` 0.8.5, `yoke` 0.8.4, `zerovec` 0.11.9 and `zerovec-derive` 0.11.7,
  `crc32fast` 1.5.2 to 1.5.3 and `smallvec` 1.16.3 to 1.16.4. `cc` is the build-dependency of the
  vendored OpenSSL the aarch64 Linux cross-build compiles, the `icu_*` line sits under `url` and so
  under `reqwest`, and `crc32fast` under the `flate2` that serves `reqwest`' `gzip` feature. A
  mid-stream Anthropic `error` event of a kind other than `overloaded_error`, `rate_limit_error` or
  `api_error` - `invalid_request_error`, say - is what open-agent-sdk 0.11.7 changes: it now reaches
  the caller as `Error::Api` with no status instead of a retryable `Error::Stream`, so the SDK's own
  retry no longer re-sends a request the server rejected for a fault in the request itself, and no
  public API changed.
  tokio 1.54.0 raises its own minimum to 1.85, still under this crate's 1.88 floor, and moves Unix
  child stdio onto `mio::unix::pipe`; 1.54.1 reverts its "remove the runtime handle from timers".
- Two packages are held back and neither is behind an advisory. `reqwest` stays at 0.12.28, behind
  0.13.5: 0.13 is semver-major and so outside `Cargo.toml`' `0.12`, and `open-agent-sdk` 0.11.7's
  index entry still requires `reqwest ^0.12.28`, whose copy drep shares rather than building a second
  one - the index gives 0.13.5 `rust_version` 1.85.0, so this hold is not the MSRV. `ordered-float`
  stays at 5.4.0, behind 5.5.0, which declares `rust_version` 1.90 against this crate's 1.88 floor;
  it reaches the development graph through `saphyr` alone, so no release binary carries it.

### Fixed

- **Security:** `--diff` and `--pre-commit-push` no longer pass a commit on lint findings that come
  from a different tree. The deterministic tools read the working tree, but in branch modes drep
  never checked that the working tree held the commit being checked. The pre-push hook checks
  `--tip <local_oid>`, so pushing a branch that was not checked out (`git push origin feature`
  from `main`) linted whatever `main` had on disk. An uncommitted fix to a pushed commit also made
  ruff report the fixed content and pass a push that still held the finding. Branch modes now list
  every path where the working tree may differ from the tip (`HEAD` without `--tip`): the
  working-tree changes `--staged` already refused, plus `git diff --cached <tip>`. A tool that would
  read one of those paths fails with `uncommitted_changes` and the same message `--staged` gives,
  which now also says how to recover before a push. A tip that starts with `-` is refused before
  git sees it.
- `lint-docs` no longer reports a URL inside a raw HTML tag or comment that runs over several lines.
  A logo written as `<img` / `src="https://..."` / `alt="...">` on separate lines, the usual shape
  once a README tag outgrows one line, had its URL reported as a `bare_url`, and so did the text of
  a commented-out section and any bracket in it as `link_syntax_invalid`. A line ending now counts
  as the whitespace it is between a tag's parts and may sit inside a quoted value or a comment, and
  a `<!--` opening a line (at most three spaces in) runs over blank lines to its `-->` as an HTML
  block does. A tag or comment that is never closed is still plain text, as is anything past a blank
  line that ends a paragraph. A code span is recognised over a line ending in the same scan, so a
  backticked comment opener still opens nothing. The scan lives in `docs::html` with the tag grammar
  that moved out of `docs::links`.

## [3.1.3] - 2026-10-20

### Changed

- **Security:** the lockfile takes `rustls` 0.23.45 to 0.23.46, the version RustSec lists as patched
  for the four advisories cargo-audit and osv-scanner reported against `main`: `RUSTSEC-2026-0346`,
  a client session's `Debug` output exposing TLS secrets, `RUSTSEC-2026-0347`, buffered application
  data reaching the outer server after an ECH rejection, `RUSTSEC-2026-0348`, Brotli certificate
  decompression allocating up to 1 GiB before authentication, and `RUSTSEC-2026-0349`, an
  unauthenticated `ServerHello` downgrading later connections to classical key exchange. `rustls` is
  not a dependency of drep: `Cargo.lock` records it because `reqwest` names the TLS backend it can
  also be built with, and neither drep (`native-tls-vendored`) nor `open-agent-sdk` 0.11.6 (`json`,
  `stream`) enables it, so `cargo tree --all-features --target all -i rustls` resolves nothing and
  no gate compiles it. The lockfile is the whole fix: a `Cargo.toml` requirement cannot name a crate
  this one does not depend on, and adding one would build a second TLS stack into every release
  binary.
- The release-contract test parses its YAML with `saphyr` 0.2.2 in place of `serde_yaml_ng` 0.10.0,
  which clears the one warning that remained: `RUSTSEC-2024-0449`, `unsafe-libyaml` unmaintained.
  `serde_yaml_ng` 0.10.0 is that crate's newest release and still depends on `unsafe-libyaml`, whose
  repository is archived and whose advisory carries an empty `patched` list, so no update to any
  `serde_yaml_ng` version clears it and the parser itself had to change. Of the safe-Rust parsers
  that advisory names, `saphyr` is the only one that builds on this crate's 1.88 floor -
  `serde-saphyr` 2.0.0 and `noyalib` 0.0.58 both declare `rust-version` 1.89 - and its `encoding`
  feature is off, because it exists to decode non-UTF-8 byte streams and would pull a second
  `encoding_rs` copy into the development graph. `saphyr`'s `Index` panics where a `Value` enum
  yields null, so the Dependabot test reads `updates` and `exclude-paths` through `SafelyIndex::get`
  and still treats an update entry with nothing to exclude as the valid configuration it is. Neither
  crate reaches a release binary: both are development dependencies.
- Refresh the Rust 1.88-compatible lockfile: `open-agent-sdk` 0.11.5 to 0.11.6, `tokio` 1.53.2 to
  1.53.3, `libc` 0.2.190 to 0.2.191, `syn` 3.0.8 to 3.0.9, `unicode-ident` 1.0.26 to 1.0.27,
  `async-compression` 0.4.50 to 0.4.51 (with `compression-codecs` 0.4.45 to 0.4.46 and
  `compression-core` 0.4.33 to 0.4.34), `equivalent` 1.0.2 to 1.0.3 and `schannel` 0.1.29 to 0.1.30.
  `open-agent-sdk` 0.11.6 is the one with a visible effect: an error a server reports inside an
  OpenAI-protocol stream now reaches the caller as `Error::Api` carrying the server's own status,
  where 0.11.5 surfaced a `Stream` parse failure or finished cleanly. drep reads `status_code()` on
  the error it is handed and passes the number to `is_retryable_status`, so a 429 or a 503 in a
  stream now fails over to the next provider and a 400 stops that file without failing over and
  without demoting the provider for the rest of the run, instead of failing over on a status drep
  never saw. `reqwest` stays at 0.12.28: 0.13.5 is semver-major, outside this crate's `0.12`
  requirement and `open-agent-sdk` 0.11.6's `^0.12.28`, whose single copy drep shares rather than
  building a second one. cargo-audit with `--deny warnings` and osv-scanner both report nothing
  against the resulting lockfile.

### Fixed

- **Security:** a repository can no longer make drep read or write files outside it through a committed symbolic link,
  and a parse error no longer prints the file it failed to parse. `check` and `acknowledge` read
  `.drep/acknowledgements.toml` through a link, and the "could not parse" error printed the line the parse failed on. A
  branch under review that committed the store as a link to `~/.netrc` therefore printed a password, and one linked to
  `/proc/self/environ` printed the whole process environment, every exported API key included. `acknowledge` also wrote
  the store through a linked `.drep` directory, and `drep init` appended its `drep.toml` entry through a linked
  `.gitignore`, editing the file it pointed to outside the repository, or creating it when the link was dangling. A link
  at `.drep` or at the store is now refused, `drep init` reports a linked `.gitignore` instead of writing it (git does
  not follow one either), and an acknowledgement parse error carries toml's message alone, excerpted. A corrupt
  credential store's parse error quoted the line it failed on too, which in that file is an endpoint and its key, so
  `drep auth list`, `check` and `init` could print a stored key; it now carries the message alone.
- `lint-docs` no longer reports a URL inside a raw HTML tag as a `bare_url`.
  `<img src="https://...">` and `<a href="https://...">`, the usual way a README centres a logo or links
  an image, were reported with the rest of the tag (`https://example.com/a.png">`) as the URL, and
  the advice to wrap it as `[text](url)` would break the tag. A tag is recognised by CommonMark's
  grammar for raw HTML, so `x<y https://example.com>` is still plain text, and only the tag is
  skipped: a URL written between two tags is still reported. A URL or an unmatched bracket inside an
  HTML comment on the same line is skipped too. A tag or comment that ends on a later line is still
  read as text.

## [3.1.2] - 2026-10-12

### Fixed

- **Security:** a model's unknown severity and a file's name can no longer drive the terminal reading `check`'s or
  `lint-docs`' text output. A finding whose `severity` was not one drep knows failed the file with a "malformed finding"
  reason that quoted the value whole, so a model steered by the code under review could put an escape sequence such as
  an OSC 52 clipboard write, a newline forging a report line, or kilobytes of text into the "could not be analyzed"
  block. A file name is the repository's text too, and a branch under review can name a file with an escape sequence or
  a newline in it: the diff decodes git's quoting back to those bytes, and the finding line and the failure block
  printed them raw. The quoted severity is now bounded and has its control characters replaced, and a file name holding
  a control character is printed as a quoted, escaped string, in full. Every other name prints as before.
  `--format json` escapes ESC and the other C0 control characters, and is unchanged.
- **Security:** text from a model or an endpoint can no longer drive the terminal reading drep's output. `check`'s text
  output printed a finding's kind (the model's `category`) and its suggestion as they came, so a model steered by the
  code under review could send an escape sequence, such as an OSC 52 clipboard write, or a newline that printed a forged
  finding line. An HTTP endpoint's error response reached the "could not be analyzed" block whole, at any length and
  with its escape sequences, and a provider that went down repeated it for every later file it skipped. `drep init`
  printed the endpoint's model names in its menu as sent, and offered a model whose id held an escape sequence. Kinds,
  suggestions and endpoint error bodies are now bounded and have their control characters replaced, as finding messages
  already were, model names in the menu are too, and a listed model whose id holds a control character is no longer
  offered. `--format json`, which escapes ESC and the other C0 control characters, was not affected.
- `lint-docs` reads code fences as CommonMark does, so a document that renders correctly no longer fails the hook. It
  treated every line starting with three backticks as a toggle, which reported `unclosed_code_fence`, the one finding
  `--fail-on error` blocks on, for a `~~~` sample holding a backtick line, for a four-backtick fence documenting a
  three-backtick sample, and for a block holding a line with an info string, and read the contents of a `~~~` sample as
  prose, so a shebang line in one was a heading with no space after its `#`. Three or more backticks or tildes now open
  a block, only the same character at least as long with nothing after it closes it, and a block left open runs to the
  end of the file. A document with a real unclosed `~~~` fence is now reported too, and the suggestion no longer tells
  its author to close it with backticks. An `<https://...>` autolink is no longer reported as a `bare_url`.
- `lint-docs` reads inline code spans as CommonMark does. A span is opened by a run of backticks and closed by the next
  run of the same length, so a URL or bracket inside a double-backtick span, the documented way to show a literal
  backtick, was reported as a `bare_url` or an unbalanced bracket. A run of backticks with no partner of its own length
  is now plain text, and a later span on the line still counts as code.
- The crates.io publish job runs in a `release` environment that deploys only from `v*` tags, which only repository
  admins can create, as crates.io recommends for trusted publishing, so a copy of the workflow anywhere else cannot
  obtain a publishing token.
- **Security:** `check --staged` no longer lets its linters pass content the commit does not hold. The semantic review
  reads the committing index, but ruff, eslint, clippy and the other deterministic tools read the working tree, so after
  a partial `git add -p`, an edit made after staging, or a commit from an alternate index they linted the working-tree
  version and a lint-failing staged file could pass. In staged mode drep lists every file whose working-tree state the
  commit does not hold, untracked files git does not ignore, a dirty submodule whatever `diff.ignoreSubmodules` says,
  and an edit to a file marked `assume-unchanged` or `skip-worktree` included (a flagged file is compared with its index
  blob, a flagged link by its text, a flagged submodule by its checked-out commit and its own changes), and a file a
  clean filter rewrites whose raw bytes differ from what checking out its blob writes (Git LFS aside), and a linter that
  would read one no longer runs. A whole-project tool, or one that can follow imports or sourced files (every per-file
  tool but gofmt, hadolint and ktlint, which read only the files they are given; a `.luacheckrc` is a Lua script that
  can load more, and a PHPCS ruleset can name custom sniffs), is refused by any of them, since a path dependency, an
  import or a sourced helper can sit anywhere in the repository, under any name and in another language (a C++ file
  includes a C header). The other three are refused by a file they lint or one of their config markers in the file's
  directory or any above it, followed through a symlink to its target, a link whose target was deleted included. drep
  reads the listing NUL-separated, so a name that begins with a space is itself. Each file it would have linted fails
  with `uncommitted_changes`, naming the paths and suggesting `git stash --keep-index --include-untracked`. A file whose
  linter's configuration is staged but missing from the working tree fails the same way rather than going unlinted, a
  nested marker such as Checkstyle's `config/checkstyle/checkstyle.xml` and one a sparse checkout left out included; a
  staged file a sparse checkout left out refuses its tool, which could never read it, and the checkout's other absent
  files refuse nothing. Files git ignores stay out of it: dependencies, build outputs and generated code such as
  `node_modules` and `target/` are what a tool reads in every mode, CI included, and no commit holds them. drep never
  modifies the working tree, and a commit made from a working tree that holds exactly what is staged is unaffected
  (#39).
- **Security:** `check --staged` and `lint-docs --staged` run from a pre-commit hook no longer pass `git commit -a`,
  `git commit <paths>` or a commit from an index the committer chose unreviewed. Those commits are made from an index
  git names to the hook in `GIT_INDEX_FILE`; drep removed the variable with the rest of the hook's git environment, read
  `.git/index` as it stood before the commit, and reported "No issues found" for changes it never saw. The staged diff
  now reads the index the hook names when the hook runs in the repository being checked, and a hook index it cannot
  resolve fails the review. `lint-docs --staged` also reads each document's content from that index rather than from the
  working tree, so it reviews what the commit records after a partial `git add` too, and no longer blocks a clean commit
  over an unstaged edit. Run from a subdirectory, the staged and branch queries behind `check` and `lint-docs` now cover
  every file the commit or branch changes and name each one from that directory (`../README.md` for one above it),
  whatever `diff.relative` says. Before, `lint-docs --staged` there reported every staged document unreadable and exited
  2, and under `diff.relative=true` it left out every file outside the directory and read the top level's document in
  place of a staged one of the same name, and passed it. A file above that directory takes no linter configuration from
  it: `sub/..` compared as inside `sub/`, so the top level's `top.js` could be checked against `sub/`'s configuration.
- `check --staged`, `check --diff`, `check --pre-commit-push` and
  `lint-docs --staged` no longer pass a changed file unreviewed. When its name
  held a space, a non-ASCII letter such as `é`, a quote or a backslash, which
  git quotes or marks with a tab, or when configuration reshaped `git diff`'s
  output (`diff.noprefix`, `diff.mnemonicPrefix`, `diff.dstPrefix` from git
  2.45, `color.ui=always`, `diff.external`, `diff.suppressBlankEmpty`), drep
  found no lines to review and reported "No issues found";
  `diff.suppressBlankEmpty` instead misnumbered the lines after a blank one.
  drep now decodes git's quoted paths, pins the diff format it parses, and
  keeps an added line whose text starts `++ b/` inside its hunk rather than
  reading it as a new file's header.
- **Security:** the same diff modes could still review less than a commit
  contained. A source file git labels binary (a committed `binary` or `-diff`
  attribute, or one NUL byte, which rustc accepts in a comment) and a symlink
  replaced by a regular file produced no hunks, and a change with no hunks
  passes the gate; a textconv driver reviewed its converted text instead of
  the committed text. drep now passes `--text` and `--no-textconv`,
  includes type changes, and reads each hunk body by the counts in its `@@`
  header as git does, so no line of content can pose as a file header.
- Mutation runs in one checkout no longer delete each other's results and
  scratch copies. The hook, a manual run and an offloaded run each hold a kernel
  lock on `target/mutants.lock` and wait up to
  `DREP_MUTANTS_HOST_LOCK_WAIT_SECONDS` for it, and a commit with no staged Rust
  changes exits before taking it. A script started by the lock's holder carries
  on under the inherited lock, and the ai-1 host lock is taken the same way, so
  `flock(1)` is no longer required. Each run's scratch is
  `<checkout>.mutants-tmp/run`, emptied when the run starts and ends.
- An offloaded run mirrors the checkout into its own directory under the ai-1
  role's cache, named for the machine and the checkout's path, so two checkouts
  can no longer sync into one tree. `DREP_MUTANTS_DIR` and
  `DREP_MUTANTS_REMOTE_HOST_LOCK` are removed: the role's unit supplies the host
  lock and job count. The transport accepts any well-formed `*-mutants` role and
  leaves the list of roles to ai-1's `offload.py`.
- The staged hook mutation-tests what is being committed: it writes the index
  to a tree, builds a copy of that tree on ai-1 or locally, and fails if the
  index changed during the run, because `git commit` reads the index after the
  hook. Unstaged edits and untracked files no longer reach the run.
- Mutation offloads go only to homelab-ai-1. `DREP_MUTANTS_HOST` is removed and
  the transport owns the host: callers use `ai1_ssh`, `ai1_push` and `ai1_pull`,
  which accept only the options the scripts use, in place of `ssh` and `rsync`
  wrappers that parsed every argument for a host. A host set in
  `DREP_MUTANTS_HOST` had no role unit to name the host lock, so the session
  aborted without running or falling back.
- Both mutation lanes start from a clean checkout. cargo-mutants 27.1.0 builds
  every mutant in a copy of the tree without `target/`, so the retained
  `target/` never shortened a sweep.
- The Codex stdin-writer test (`a_direct_child_exit_cannot_leave_the_stdin_writer_waiting_on_a_grandchild`) required the
  call to finish within 3 seconds and failed under full-suite load at 4.12 s. On Linux it guarded nothing: dash gives a
  background command `/dev/null` as stdin, so its grandchild never held the pipe. The grandchild now holds stdin under
  either shell and drains it once Codex is reaped, so a writer that waits past Codex's exit, grace period included,
  returns a false success and fails the test with no clock involved. Every fake Codex fixture in the codex and chain
  tests now shares one generous 30-second deadline from `test_support`, where they had 5 or 10 seconds, along with the
  clean-review output they had each copied.

### Changed

- Refresh the Rust 1.88-compatible lockfile: `cc` 1.6.0 to 1.8.0, `hyper` 1.11.1
  to 1.12.0, `h2` 0.4.19 to 0.4.20, `serde_json` 1.0.151 to 1.0.154, `syn` 3.0.6
  to 3.0.8, `tokio-util` 0.7.19 to 0.7.20, `toml` 1.1.6 to 1.1.8 (with
  `toml_parser` 1.1.5, `toml_datetime` 1.1.2, `serde_spanned` 1.1.2 and
  `toml_writer` 1.1.3), `smallvec` 1.16.2 to 1.16.3, `zeroize` 1.9.0 to 1.9.1
  and `want` 0.3.1 to 0.3.2. cargo-audit and osv-scanner reported no
  vulnerability, warning or OSV finding before or after the update, so no
  `Cargo.toml` requirement changed. Of these, `hyper` 1.12.0 drops a
  `content-length` the client added itself once `transfer-encoding` is present,
  `h2` 0.4.20 rejects two `content-length` values that disagree, a response with
  no `:status` and a `GOAWAY` naming a stream, and `zeroize` 1.9.1 gives
  `Zeroizing` an opaque `Debug` and no longer reads uninitialized memory in the
  fallback its `optimization_barrier` used. `h2` and `zeroize` sit under the
  HTTP client every review request goes through; `cc` is the build dependency
  `blake3` and `openssl-sys` use, which is what the arm64 Linux release target
  compiles OpenSSL with. `reqwest` stays on the 0.12 line at
  0.12.28: 0.13 is a semver-major release outside `Cargo.toml`'s `0.12`
  requirement and `open-agent-sdk` 0.11.5 still depends on 0.12, whose copy drep
  shares rather than building a second one.
- Refresh the Rust 1.88-compatible lockfile, moving `yoke-derive` from yanked
  0.8.3 to 0.8.4, `open-agent-sdk` to 0.11.5, `cc` to 1.6.0, `async-compression`
  to 0.4.50, `compression-codecs` to 0.4.45, `lazy_static` to 1.5.1, `libc` to
  0.2.190, `mio` to 1.2.4, `tokio` to 1.53.2 and `tokio-rustls` to 0.26.6.
  `reqwest` stays on the 0.12 line at 0.12.28: 0.13 is a semver-major release
  outside `Cargo.toml`'s `0.12` requirement, and `open-agent-sdk` 0.11.5 still
  depends on 0.12, whose copy drep shares rather than building a second one.
- CI's Linux lane builds every item's documentation (`cargo doc --no-deps --all-features --document-private-items`),
  whose warnings Cargo.toml's `[lints]` already denies. Clippy does not run rustdoc's lints and most modules are
  private, so a broken intra-doc link such as the one just fixed in `src/cli/check/refusal.rs` passed every gate.
- Refresh the Rust 1.88-compatible lockfile to `hyper-rustls` 0.27.10 and
  `rand` 0.10.3, and pin the current Rust-toolchain and install Action
  revisions by exact SHA. Synchronize workflow labels and repository guidance
  with the completed homelab-ai-1 runner migration.
- Refresh compatible Rust dependencies and pin `taiki-e/install-action`
  2.87.21 by its upstream commit in validation, mutation and release setup.
- Pull requests from this repository's own branches now run diff mutation on ai-1 after Linux and macOS validation pass,
  as pushes to `main` already did. A pull request mutates its head commit over the changes since it left its base branch
  (`base.sha...head.sha`), and a newer push to it cancels the superseded run. Forked pull requests still never reach a
  homelab runner.

## [3.1.1] - 2026-09-19

### Changed

- Refresh the Rust 1.88-compatible dependency graph. `encoding_rs` 0.8.41
  brings its current decoder correctness, panic-safety and SIMD work to the
  provider-error response path, `cc` 1.4.7 preserves configured compiler flags
  during executable checks, and `rustls` 0.23.45 fixes TLS 1.3 handshake
  messages being accepted across encryption-level boundaries
  (`RUSTSEC-2026-0285`). The remaining updates stay within their existing
  compatible version ranges, and self-hosted workflows pin the week-old
  `taiki-e/install-action` 2.87.12 rather than the same-day 2.87.16 release.

### Fixed

- Serialize credential-store updates under a cross-process lock and merge each
  login or logout over the latest on-disk state, preventing concurrent drep
  commands from losing an unrelated key or resurrecting a removed one. Sync
  the containing directory after atomic publication so a successful save also
  survives a crash or power loss.
- Keep `drep init` from replacing a repository hook with a self-recursing
  chainer when `core.hooksPath` resolves to the repository's own hooks
  directory.
- Count interrupted response-cache temporary files toward the configured size
  ceiling, while continuing to leave foreign files untouched.
- Stop waiting on a background descendant that inherited Codex stdin after the
  direct CLI process has exited. An incomplete payload remains a fail-closed
  transport error, and a nonzero Codex exit retains its own diagnostic.
- Keep platform-specific private-directory creation inside one compiled
  function so the mutation gate can exercise the active behavior instead of
  reporting the inactive platform twin as a survivor.

## [3.1.0] - 2026-09-06

### Added

- Register Lua (`.lua`) with luacheck, run as
  `luacheck --formatter plain --codes --no-color` and parsed by the existing
  compiler-style position parser. `.luacheckrc` is the opt-in gate,
  `lua_modules/bin/luacheck` is preferred over PATH, and `lua_modules` and
  `.luarocks` are treated as vendored. The `plain` formatter produces the
  `file:line:col:` shape the parser reads; `--codes` keeps the `(W212)`
  identifier needed to silence a rule. Verified against Luacheck 1.2.0: a
  warning run reports findings, a clean run is an empty stream, and a luacheck
  that cannot read its config reports the file unanalyzable rather than clean.
- Pin `serial_in_repository` and `establishes_compilation` across the whole
  registry rather than a hand-written list of five tools. The latter had no
  test, and it suppresses an LLM compile-failure claim, so a linter wrongly
  marked as establishing compilation would silently discard real findings on
  every file it returned clean.

### Changed

- Refresh the Rust 1.88-compatible dependency graph, including
  `open-agent-sdk` 0.11.3, which removes unused runtime dependencies and fixes
  request-state cleanup. Provision cargo-zigbuild 0.23.4 for arm64 Linux
  releases and pin the current install Action used by validation, mutation and
  release jobs.
- Resolve explicit file targets and rejections in one pass, avoiding repeated
  filesystem probes and file-type checks. Limiter guards release their permits
  through normal field cleanup, and parser errors use derived formatting.
- Simplify rendering, cache, init, and diff test fixtures; remove duplicate
  assertions and stale commentary. Cache recovery tests retain the original
  endpoint, and newline-only documentation has an explicit expected result.
- Strengthen cache eviction, review-lease ownership and aging, diagnostic
  output, and child-process limits using existing test cases. Timeout checks
  exercise real polling and termination without a one-second fixture delay.

## [3.0.0] - 2026-09-03

### Added

- Thirteen more registered languages: Shell, Swift, C, C++, C#, Ruby, PHP, Vue,
  Svelte, Terraform, Elixir, SQL and Docker. Each brings the deterministic tool
  its ecosystem actually ships - shellcheck, swiftlint, cppcheck, dotnet format,
  rubocop, phpcs, tflint, credo, sqlfluff, hadolint - with Vue and Svelte
  routed to the eslint the project already configures. Every tool's output
  shape was captured from the real binary rather than from documentation, and
  `tests/real_tool_output.rs` holds those captures against the shipped specs, so
  a tool changing its format fails there instead of silently reporting every
  file clean.
- A `config_files` entry may be a `*.ext` glob, matching any file in the
  directory with that extension. C# is the first language whose workspace is
  identified by a glob rather than a fixed name: MSBuild has to run from the
  directory holding the `.csproj` or `.sln`, and those are named after the
  project. Only a leading `*.` is a glob, so every existing literal marker
  still costs one `exists` rather than a directory read.
- A language can claim a whole file name, not only an extension.
  `Path::extension` answers `None` for `Dockerfile`, `Gemfile` and `Rakefile`,
  so an extension-only registry dropped them ahead of both analysis layers -
  the same silent pass unregistered `.java` produced, on files most
  repositories have. Extension is matched first, so a name can never shadow a
  language that claims the suffix and `Dockerfile.ts` stays TypeScript.
- `filename_prefixes`, claiming a name's dotted variants.
  `Dockerfile.dev`/`Dockerfile.prod`/`Containerfile.web` are an unbounded
  family an exact list cannot cover, and unclaimed they were dropped from
  walk, staged and diff modes exactly as `Dockerfile` itself once was. The
  extension lookup still runs first, and a variant must carry a non-empty
  suffix after the dot, so `Dockerfile.` itself is not claimed.
- A registry well-formedness test over every language, asserting the
  contracts the type system cannot state: dot-prefixed single-suffix ASCII
  extensions, non-empty command and timeout on every tool, no `config_flag`
  without `config_files`, and single-component `vendored_dirs`. Each of
  those was once broken silently - a `vendor/bundle` entry that could never
  match anything was the one that existed on disk.
- `.shellcheckrc` at the repository root, opting drep's own `scripts/` into
  shellcheck through its own gate. shellcheck is now a required install for
  committing script changes here.

### Changed

- `parsers.rs` is a directory module with one submodule per output *shape*
  rather than per tool. Five of the checkers drep now ships emit SARIF, so they
  share one parser and a sixth SARIF producer costs a table entry instead of a
  parser. `definitions.rs` is split by ecosystem for the same reason: both
  files were near the 600-line limit with thirteen languages due.
- `ToolSpec.output_format` and `diagnostics_stream` are fieldless enums
  rather than strings. A typo'd format failed only at runtime when the tool
  ran, and a typo'd stream silently selected stdout; the dispatch match and
  the stream selection are now exhaustive at compile time.
- `ALL_LANGUAGES` is concatenated from each ecosystem file's own `FAMILY`
  slice rather than maintained as one hand-written list, so a language
  defined but never registered is invisible to no one: it would sit
  unregistered in the file that defines it. The registration order now keeps
  each family together, which moves Vue and Svelte up beside TypeScript in
  `doctor`'s listing.
- cppcheck runs with `--error-exitcode=2`. It otherwise exits 0 *with*
  findings, leaving the runner's exit-status guard inoperative for it: a
  cppcheck release that moved or renamed its SARIF stream would have read as
  a permanent clean pass.
- tflint runs with `--recursive`, because bare tflint lints only the module
  in its working directory and a commit touching `modules/*/` produced no
  findings while passing the layer. Verified against the real binary: the
  recursive run descends, reports each finding's uri relative to the
  invocation directory, and exits non-zero when any module has findings.
  Each module's config is its own - a nested module without `.tflint.hcl` is
  linted under tflint's defaults rather than the root config.
- The canonical spelling of a path is resolved only after the exact spelling
  has missed, on both sides of the narrowing. Every resolution is a
  `realpath`, and under an ordinary checkout nothing ever misses, so building
  the canonical index up front spent one syscall per finding and per planned
  file on an answer nothing read.
- One lookup answers "which config file is present here" for both the
  eligibility check and `config_flag`, so the two cannot disagree about what
  counts as present.

### Fixed

- A failed `dotnet format` run reported every C# file clean, and the same
  hole existed for `go vet` and tsc. Their parsers skip lines they do not
  recognise by design, so a run whose every line is an error of a shape the
  parser does not know - MSBuild's position-less
  `x.csproj : error NETSDK1004` on an un-restored checkout, a rejected tsc
  option - parsed as zero findings on a non-empty stream with a non-zero
  exit, which the empty-stream guard cannot see. A non-zero exit with zero
  parsed findings is now `Unavailable` for the three skipping formats, with
  the unmatched lines as the detail. The JSON-shaped parsers already error
  on such output.
- A tflint error run reported every Terraform file clean. tflint reports
  runtime errors - plugins never installed, arguments it dropped - as a
  SARIF `tflint-errors` run whose results carry no location (verified
  against the real binary); parsed as a finding, the empty path matched
  nothing the run was asked about and was narrowed away. A SARIF result with
  no usable location is now rejected with the tool's own message as the
  detail, so the run is `Unavailable`. A `physicalLocation` with no `region`
  remains a real finding and still defaults to line 1, and the empty
  `tflint-errors` run a healthy tflint emits stays clean.
- On a symlinked checkout, a whole-project tool's findings were dropped or
  kept their resolved spelling. The child process runs with
  `current_dir(workspace_root)`, so a tool deriving paths from its cwd
  spells them through resolved symlinks - or emits `../..`-carrying
  relatives, as tflint `--recursive` does - while drep's own paths keep the
  spelling it was given. `retain_requested` and the `run_one` rewrite now
  compare through one shared resolver in both the exact and the canonical
  form, instead of each keeping its own slightly different normalisation.
- shellcheck, rubocop, credo, sqlfluff and ktlint findings with no filename
  rendered as `:1:1: ...` instead of falling back to the checked file's name
  the way the ruff/eslint parser does.
- eslint findings all displayed as errors: the per-message `severity` (1 or
  2) was never read. Same display-truth class as the tsc fix, and just as
  invisible to the gate.
- A `*.csproj` glob marker matched a *directory* named `Widget.csproj`,
  which would run `dotnet format` one level above the project it was meant
  to find. Glob markers now match files only.
- The MSBuild suffix strip ate any trailing bracketed token, project name or
  not, so a message legitimately ending in `[field]` lost it. Only a
  bracketed project-file path is stripped now.
- Tool messages reached the terminal raw: the JSON reporters decode `\u001b`
  escapes faithfully, so a crafted diagnostic carried a working terminal
  escape into the report, and a multi-kilobyte message pushed the actionable
  findings off the screen. The finding line now goes through
  `text::excerpt` like every other text drep did not write. A tool's own
  stdout and stderr reach the `detail` field the same way now: that path
  bounded bytes and stripped nothing, so an escape sequence in a tool's
  stderr still reached the terminal through `doctor` and the failure block.
- A tool declaring a `*.ext` glob marker alongside `config_flag` would have
  been judged configured by the glob and then run without the config it
  cannot start without, because the flag looked its markers up as literal
  paths. Latent rather than live: `dotnet format` has the glob markers and
  checkstyle has the flag.
- Ruby's `vendored_dirs` listed `vendor/bundle`, dead data the ignore check
  could never match because it compares single path components. Elixir's
  listed `deps`, which joined the global ignore union and would have
  silently unwalked a checked-in `deps/` of real source in a non-Elixir
  repository - the hazard the JVM family already excludes `out` for.
- A whole-project tool that reports absolute paths had every finding dropped.
  `retain_requested` compared reported paths against the caller's list as
  strings, and that list is workspace-relative because `plan_tasks` builds each
  argument by stripping the workspace root - so `dotnet format`, which prints
  the absolute path on every diagnostic line, matched nothing and every C# file
  came back clean. Both sides are now compared as absolute paths. tsc and
  clippy were unaffected because both answer relative.
- `go vet` diagnostics on Windows were silently dropped. The position parser's
  file group forbade a colon, so an absolute path like `C:\src\main.go:12:6:`
  never matched, and because that parser skips what it cannot match the run
  reported clean. The group is lazy now, resolved by the mandatory
  `:line:col:` suffix, and a Go package header still fails to match.
- cargo diagnostics all displayed as errors. A clippy warning rendered as an
  error because the severity was hardcoded rather than read from the message's
  `level`. The gate is unaffected either way, since any deterministic finding
  blocks whatever its severity, but the line the user reads now says what the
  compiler said.
- `parse_lines` built its rewrite suggestion as `command[..len - 1]`, which
  underflows on a `usize` when the argv is empty. `parse_output` is public, so
  a spec naming that format with no command panicked the gate rather than
  reporting a finding. A spec with no rewrite command to name now gets no
  suggestion.
- tsc warnings were reported as errors. The regex has always matched `warning`
  alongside `error` while the parser assigned `Severity::Error` to every match,
  so the rendered line called a warning something the compiler never said. The
  gate was unaffected - a tool finding blocks whatever its severity - but the
  severity word is now read.
- `json_kind_name` was untested: the error for a non-array tool payload
  asserted only the kind it *wanted*, so the half naming what actually arrived
  passed under any answer and two mutants survived on it.

## [2.9.0] - 2026-09-02

### Added

- Java, Kotlin, Scala and Groovy are registered languages. A repository of
  `.java` files previously reported "No source files drep recognises were found
  here" and `drep check` exited 0 having sent nothing to the model, because
  unknown extensions are dropped at language grouping ahead of both halves. That
  is the silent pass drep exists to refuse, and on a 200-file Java repository it
  was the whole of drep's answer. Java gets checkstyle and Kotlin gets ktlint;
  Scala and Groovy ship with no deterministic tool, since scalafmt, scalafix and
  CodeNarc are build plugins rather than CLIs. `.gradle` counts as Groovy, so a
  change to a build script is read. `.kts` is Kotlin, which covers
  `build.gradle.kts` because `Path::extension` reports `kts` for it.
- `ToolSpec::config_flag`, for a checker that will not find its own config.
  ruff reads `pyproject.toml` out of the working directory unprompted;
  checkstyle exits 1 with "Must specify a config XML", so without this it could
  never run at all. When set, the config path `config_files` already discovered
  is appended as `[config_flag, <path>]` ahead of the file arguments, first
  match in declaration order.
- `sarif` and `ktlint` output parsers. SARIF is written against the 2.1.0 spec
  rather than against checkstyle, since it is where the rest of the JVM linters
  converge, and it strips the `file:` URI scheme and percent-decodes the path so
  findings are filed under a path that matches the files drep was asked to
  check. A Windows producer's `file:/C:/repo/Sample.java` also loses the root
  slash RFC 8089 puts ahead of the drive letter: left in place it makes the path
  drive-relative, so it matches nothing in the absolute-path table `check` uses
  to rewrite a finding back to the path the user asked about, and every finding
  keeps a location no file has. ktlint's reporter is
  shaped like eslint's with different keys throughout, so it gets its own format
  rather than teaching the `json` parser to guess between the two.

### Changed

- Trusted pushes to `main` now run mutation testing only for production code in
  the complete pushed diff, after Linux and macOS validation accept the same
  revision. The exhaustive 1,490-mutant sweep remains on Legion as a weekly
  Sunday backstop and an explicit default-branch manual workflow instead of
  consuming several hours after every ordinary push. A controlled 28-mutant
  Legion benchmark took 8m50s at seven workers, 7m48s at five, 7m20s at four,
  6m45s at three, and 6m49s at two; three workers were fastest and stayed below
  the service's 9 GiB memory-reclaim threshold. Developer mutation offload now
  defaults to Legion's reserved Ethernet address too; homelab-2 is no longer a
  hosted or developer mutation owner.

## [2.8.0] - 2026-08-31

### Security

- Model traffic now treats every configured endpoint as an exact origin. The
  `open-agent-sdk` floor is 0.11.2, which refuses redirects for both completion
  request paths, and drep's own authenticated `GET /models` client now does the
  same. Neither cross-origin nor same-origin `30x` responses can replay a
  protocol key or configured credential header; the original status is
  reported instead.

### Added

- `[llm.headers]` on an `[[llm]]` entry: extra HTTP headers sent with every
  request to that provider, for an endpoint that identifies its clients by
  `User-Agent`, bills against a header, or authenticates outside its protocol's
  default scheme. A name here replaces the one drep or the protocol would
  otherwise send, so an `Authorization` in this table is the one that goes out,
  and `${VAR}` expands in a value as it does anywhere else in the file.
  `backend = "codex"` rejects the table with the other HTTP-only fields. A header
  name or value that cannot be encoded is rejected at load, naming the entry and
  the header but never the value, because leaving it to the request meant one
  identical failure per reviewed file — each rendered as a transport failure,
  which reads as the endpoint being down. Two spellings of one name are rejected
  the same way and for the same reason: header names are case-insensitive, so
  `Authorization` and `authorization` in one table are one header, only one of
  them is sent, and which one is decided by byte order rather than by anything
  the file says. The canonical effective set is part of cache identity because
  an arbitrary header may select a tenant, model route, or feature variant;
  values reach only the cache digest, never a log or cache file as text.

- drep now sends `User-Agent: drep/<version>` when nothing is configured.
  reqwest sends no user agent by default, and an endpoint that logs or bills per
  client cannot attribute a request that carries none. `drep doctor` lists the
  headers a provider will actually send, marking the ones drep supplied —
  `headers: User-Agent (default), X-Tenant-Token` — and never their values, since
  a project or tenant token is the ordinary thing to put in a header. The
  effective set is resolved once in `config::effective_headers`, so the report,
  `{:?}` and the request cannot disagree about it.

### Changed

- Full mutation CI now runs on the repository-scoped `homelab-legion` runner,
  while Linux validation and release remain on `homelab-1`. At the 2.8.0 tag,
  developer mutation offload still defaulted to `homelab-2`. The job's
  bounded timeout is now seven hours. A 30-mutant sample using the same Legion
  service limits, seven-worker setting, and tracked mutation command took 6
  minutes 4 seconds; extrapolating that sample across the current 1,491-mutant
  set puts a healthy sweep beyond the former three-hour ceiling.

- The per-mutant test-time floor is now 120 seconds. During the first full
  seven-worker Legion sweep, seven independent test phases reached the former
  60-second floor together after 47-61 second parallel builds, while adjacent
  mutants completed the same suite in 24-54 seconds. The higher floor provides
  headroom for the observed shared-capacity delays instead of classifying them
  as mutation-induced nontermination.

- An absent `api_key` now omits the protocol authentication header instead of
  sending `Bearer not-needed` or `x-api-key: not-needed`, so a custom header can
  be the complete authentication scheme. `drep doctor` labels the credential
  line as the protocol key and does not prescribe a login when configured
  headers may authenticate the request.

- `max_tokens` is now part of response-cache identity. Changing the output
  ceiling issues the differently bounded request instead of reusing a complete
  answer produced under the previous limit.

- An unknown key in `drep.toml` is now a load error instead of being silently
  dropped, at the top level and in an `[[llm]]` entry alike. serde discarded it
  without a word, so a `[llm.headers]` table written against a drep that could
  not send one, or a `max_reveiw_rounds` that ran at the default, produced a
  config that read as configured and did nothing of what it said. `drep.toml`
  was laxer about this than the site policy file, which has rejected unknown
  keys since it arrived. One consequence worth knowing: this is the only pass
  that does not skip a disabled entry, because serde rejects before there is an
  entry to skip, so a parked provider carrying a field from a newer drep now
  refuses to load the file.

## [2.7.2] - 2026-08-31

### Changed

- Refreshed the Rust 1.88-compatible lockfile, including `open-agent-sdk`
  0.11.1, and updated the release and mutation toolchain to
  `taiki-e/install-action` 2.87.2 and `cargo-zigbuild` 0.23.3.

### Fixed

- Model-quirks cache publication now uses a random, exclusively created sibling
  file, so an attacker-planted predictable temporary symlink cannot redirect
  the fetched registry into another user-writable file.
- Foreign global hook detection now requires the repository hook path to be the
  command's executable word, so harmless mentions such as
  `echo hooks/pre-push` cannot be mistaken for a working forwarder that enforces
  the commit gate.
- The homelab-1 release runner now exposes its cached `dist` to job steps. The
  runner's `.path` file overrides the service unit's `PATH` for every step and
  was missing the Cargo bin directory, so the v2.7.1 global artifact job failed
  with `dist: command not found` after all four local builds had succeeded. The
  `ExecStartPre` gate now asserts that entry alongside dist's version, so the
  runner refuses to start rather than failing a release.

## [2.7.1] - 2026-08-29

### Fixed

- Updated the runtime `chacha20` dependency from the yanked 0.10.1 release to
  0.10.2, which fixes an SSE4.1 intrinsic used by the SSE2 backend for the RNG
  and legacy 64-bit-counter variants. The dependency remains compatible with
  drep's Rust 1.88 minimum.
- Developer mutation offload now uses a user-owned cache tree on homelab-1
  instead of the protected GitHub-runner checkout, so staged and manual sweeps
  can sync without colliding with CI ownership.

## [2.7.0] - 2026-08-26

### Added

- `api_key_command` in an `[[llm]]` entry: an argv drep runs to mint a
  credential, for a gateway whose tokens expire in minutes. It runs with no
  shell, once per process, and its stdout trimmed at both ends is the
  credential; nothing is written to disk, and more than 64 KiB of it is
  refused rather than truncated. The configured helper's exit is decisive
  even if a background grandchild inherited stdout, so an unrelated descendant
  cannot turn a successful helper into a timeout. The resolution order is an
  explicit `api_key`, then `api_key_command`, then the endpoint-keyed store,
  then nothing. Setting it alongside `api_key` is a load error, and
  `backend = "codex"` rejects it with the other HTTP-only fields. A failing
  helper exits 2 and does not fall through to the next provider, for the reason
  a 401 does not — routing around a broken credential path is what hides it —
  and the diagnostic names the program and its exit status and nothing else,
  because a misconfigured helper can print the token to either stream.
  Malformed `${...}` references likewise omit the raw argument, which may carry
  a secret. `drep doctor` really invokes the helper, so one behind a biometric
  or approval prompt prompts on every `drep doctor`; in a repository whose site
  policy refuses review, or whose policy could not be evaluated, neither
  command invokes it at all.

- A machine-level policy file above `drep.toml`, at
  `/Library/Application Support/drep/site.toml` on macOS and
  `/etc/drep/site.toml` elsewhere. `DREP_SITE_CONFIG` names it on a machine that
  has none installed, and cannot displace one that is: an override that could
  would leave the layer one `export` away from off. Only `NotFound` makes that
  machine path absent; another metadata error keeps it authoritative, and a
  dangling policy symlink fails to load rather than becoming no policy. A
  repository checkout can tighten what the site allows but never loosen it.
  `max_concurrent_ceiling` lowers every enabled provider's `max_concurrent`,
  applied to the effective value so a repository cannot raise itself by
  deleting the line. A missing file is no policy and is not an error; a file
  that exists and cannot be read or parsed exits 2 rather than running
  unenforced, because a policy that silently fails to load reports as
  compliance. Unknown keys are rejected, so a typo is loud, and the file
  carries no provider and no credential. Both site fields are rejected in
  `drep.toml` rather than silently ignored. `drep doctor` reports whether a
  policy is in effect, the path it came from, and which providers it lowered.

- `refuse_markers` in the site policy file names files whose presence at a
  repository's root refuses semantic review, for repositories whose source
  must never be sent to a third-party model. Presence is the whole signal: drep
  never opens the marker, and a directory or a broken symlink bearing the name
  counts too; only `NotFound` means absent, while another marker-inspection
  error fails closed. The repository consulted is the one holding the bytes of
  each file drep would send, resolved through git, so a check run from a
  subdirectory of a marked checkout is refused, and so is a run whose named
  paths lie in a marked repository other than the one it was rooted in —
  including a marked checkout nested inside an unmarked one. Paths mode
  canonicalizes a named source symlink before both reading and choosing policy
  scope, so the target repository decides in either direction. A working
  directory outside any repository does not by itself stop a run whose reviewed
  files resolve. A refused review is an unanalyzed result and exits 2, reported
  in `--format json` as `kind: "site_policy_refused"` with the marker and policy
  paths; no provider is contacted and no cached verdict is served, created or
  evicted, including under `--cache-only` and `--push-gate`. `drep doctor` also
  skips the auth store, credential helpers and Codex probing when policy refuses
  review or cannot be evaluated. Deterministic tools still run and still gate,
  and `drep lint-docs` is unaffected. The field is site-only and is rejected in
  `drep.toml`, which `drep init` gitignores.

### Changed

- Dependabot now excludes cargo-dist's generated release workflow so Action
  updates remain source-owned and regenerable instead of opening transient
  edits to generated YAML.

## [2.6.1] - 2026-08-23

### Fixed

- Credential-store updates now use a randomly named, exclusively created 0600
  sibling before atomic publication. A pre-planted symlink at the former
  predictable temporary filename can no longer receive serialized API keys.
- Hand-maintained GitHub workflows now pin every external Action to a verified
  upstream commit instead of a mutable tag. GitHub vulnerability alerts and
  automated security updates are enabled, and a weekly Dependabot lane keeps
  workflow Action revisions current; the release build-setup source is pinned
  and covered by the weekly security inspection. Validation explicitly
  requests only read access to repository contents. The cargo-dist workflow
  remains generator-owned.
- `scripts/mutants-run.sh` now exports `TMPDIR` as a sibling of the checkout
  (`<checkout>.mutants-tmp`, override with `DREP_MUTANTS_TMPDIR`), sweeps
  stale `cargo-mutants-*.tmp` copies before each run and removes its own on
  exit. cargo-mutants deletes its per-job tree copies only on a clean exit,
  and Strix mounts `/tmp` as a tmpfs, so copies stranded by a cancelled or
  timed-out job were pinning RAM (31 GiB from five runs in a sibling
  repository). Interrupted child tests are covered too: their known
  `drep-diff-test-*` repositories share the dedicated scratch root. Cleanup is
  narrowly scoped through `find -delete` and never invokes `rm` or `rmdir`. A
  config test pins the location and the sweep.
- macOS release matrix jobs now install their own stable Rust toolchain and
  declared target before cargo-dist runs, so a runner service does not depend
  on an interactive shell's Cargo path or mutable machine-global toolchain.

## [2.6.0] - 2026-08-22

### Added

- Authoritative semantic checks now enforce a three-round remediation budget
  per branch and worktree. A round counts only when a fresh provider response
  still contains an actionable finding after compiler-grounded suppression and
  acknowledgements. Cached verdicts and deterministic tools remain available
  at the limit; a cold fourth review exits 2 without contacting a provider.
- `max_review_rounds` configures the default, while
  `--max-review-rounds N` and `--unlimited-reviews` explicitly authorize a
  longer cycle. Text and JSON output report counted, reset, unlimited and
  limit-reached states.

### Changed

- All validation and release jobs now run on repository-scoped homelab
  runners: Linux and global release work use the hardened Strix service, while
  native macOS validation and both Apple release targets use the Xcode-equipped
  M1 Mac mini. Forked pull requests cannot execute on either LAN host, and the
  cargo-dist release workflow is tag-only. Strix's quick Linux gates share one
  runner allocation, and the full mutation sweep starts only after successful
  main-push validation. The Mac validation toolchain includes Clippy because
  the suite verifies compiler-grounded review suppression with a real fixture.
  The arm64 Linux release lane declares Strix's x86_64 host explicitly so
  cargo-dist selects cross-compilation, and its build setup installs pinned Zig
  0.16.0 and cargo-zigbuild 0.23.0 without relying on system Python writes.
  Native TLS is vendored for releases so that cross-build compiles OpenSSL for
  arm64 instead of requiring a target sysroot on Strix.
- Clean complete diff and push checks reset the remediation cycle. Clean
  staged subsets and named-path checks do not erase full-branch accounting;
  clean responses, acknowledged or compiler-disproved findings, and pure
  analysis failures refund their pending reservation.
- Review-round state is stored outside the response cache under worktree-local
  Git metadata. Atomic slot claims prevent concurrent oversubscription, and
  stale pending or incomplete claims recover after a killed process.

## [2.5.1] - 2026-08-22

### Changed

- Refreshed the locked Rust dependency graph to the newest releases compatible
  with the declared Rust 1.88 minimum, including direct runtime dependencies
  `blake3` and `ignore` plus their HTTP, Unicode, and build-time transitive
  dependencies.
- Full mutation CI now runs on the repository-scoped Strix GitHub Actions
  runner for pushes to `main` only. Hosted Linux, macOS, lint and MSRV lanes
  remain unchanged; the duplicate multi-hour hosted mutation job is gone.
  The persistent runner keeps only `target/` between sweeps and fails closed
  on any other ignored or untracked workspace state. Its dedicated no-login
  account is isolated from user homes and private-network egress, and every
  external contributor's fork workflow requires maintainer approval. The job
  retains a 90-minute stuck-run ceiling, with enough headroom for the measured
  full sweep to finish when Strix is serving another repository concurrently.
- Source-file discovery now delegates directly to the allocation-free language
  registry lookup instead of allocating lowercase and dotted extension strings
  for every path visited by the repository walk.

## [2.5.0] - 2026-08-21

### Added

- `drep check --pre-commit-push` adapts pre-commit's pre-push environment to
  drep's diff input. The published hook disables filename arguments and reviews
  the exact `PRE_COMMIT_FROM_REF...PRE_COMMIT_TO_REF` hunks; pre-commit's
  explicit all-files case for a new root branch remains all-files.

### Changed

- Semantic review now asks only for concrete, reachable defects worth fixing
  before merge. Optional hardening, implausible extreme edge cases, nits,
  subjective preferences, cleanup, and speculative findings are explicitly out
  of scope. Autonomous remediation should stop after three LLM-driven fix
  rounds by default and hand remaining advisory findings to a person; drep
  deliberately keeps reviewing so a round counter cannot hide a new defect.
  Because the system prompt is part of the response-cache identity, upgrading
  intentionally starts this policy with cold semantic-review entries.

### Fixed

- The published pre-commit pre-push hook no longer passes changed filenames to
  `drep check`. Filename input selected whole-file mode, so a small follow-up
  fix caused the model to reconsider unchanged code around it instead of
  receiving the same diff-hunk scope as drep's native hook.

## [2.4.0] - 2026-08-21

### Added

- LLM findings now carry a source-sensitive fingerprint. `drep acknowledge
  <fingerprint>` records a reviewed false positive in
  `.drep/acknowledgements.toml`; the finding stays suppressed while its file,
  category and surrounding source are unchanged, and expires automatically
  when that code changes.

### Changed

- Deterministic tools are planned per nearest configured ancestor. Workspace
  members can own their own `eslint.config.*`, `tsconfig.json`, `Cargo.toml`,
  `pyproject.toml`, or other supported config while still resolving a
  repository-hoisted executable. `tsc` now runs the configured project rather
  than receiving file arguments that make it ignore `tsconfig.json`. Tool
  fan-out is capped at four processes and repository clippy tasks are
  serialized to avoid creating Cargo lock contention.
- Clippy allows up to 30 minutes for Cargo's own build-directory lock and names
  that lock wait if the extended ceiling is exhausted. Other deterministic
  tools retain the two-minute ceiling.
- A non-empty unparseable model response is attempted three times, then handed
  to the next configured provider. This is per-file recovery: it does not
  demote the provider for later files.

### Fixed

- LLM responses explicitly identify findings that claim compilation failure.
  When clippy, tsc, or go vet succeeds for that same file in the same check,
  drep suppresses the disproved claim while retaining semantic findings.

- Pre-push reviews no longer resume a remote connection that may have sat idle
  for the whole LLM run. The generated and published hooks use a cache-first
  push gate: a cold review completes and caches, exits 3 with an explicit
  `git push` retry instruction, and the immediate retry reconnects and uses the
  cached verdict. `drep check --cache-only` exposes the no-network lookup.
- Hook installation now distinguishes drep-managed scripts by a header marker,
  resolves the active hooks directory before writing anything, refreshes stale
  managed chainers, and never treats a comment mentioning a hook path as an
  active chainer. Cache entries are published through a unique sibling file and
  atomically replace the destination, so concurrent writers cannot expose
  partial JSON or follow a planted destination symlink.
- Push-gate retries preserve cache misses for files outside the retried diff,
  multi-ref hooks retain the semantic status order `2 > 1 > 3 > 0`, and empty
  provider-chain failures render a stable diagnostic instead of assuming an
  attempt exists.
- Generated pre-push hooks fail closed when drep exits with an unknown nonzero
  status. Analyzer calls that accidentally mix files are partitioned before
  review, so findings cannot be attributed to the first path in release builds.
  Foreign hooks are classified byte-safely, backed up byte-for-byte under
  `--force`, and an existing recovery backup is never overwritten.

## [2.3.0] - 2026-08-20

### Added

- **ChatGPT/Codex subscription review is a first-class backend, separate from
  the OpenAI API.** `drep init --provider codex` writes an endpoint-less,
  keyless `backend = "codex"` entry and invokes a separately installed Codex
  CLI with ChatGPT authentication forced. Each review is ephemeral and runs in
  an empty directory with a read-only sandbox, no approvals, ignored user and
  project configuration, an allowlisted environment, disabled tool surfaces,
  bounded output and a strict response schema. The JSONL event parser rejects
  any command, file, MCP, web or subagent activity as a contract violation and
  surfaces terminal error events without guessing their class from prose.
- `drep doctor` reports the Codex CLI version, ChatGPT-managed authentication
  and isolation mode without retaining or printing account details. The
  interactive wizard checks the same readiness before producing a plan;
  `drep auth --provider codex` points to `codex login` and never mutates drep's
  API-key store.
- HTTP and Codex providers now share a backend boundary, so either can sit in a
  failover chain. Cache identity separates HTTP endpoint/protocol from Codex
  CLI version, ChatGPT auth mode and reasoning effort, including when both
  backends use the same model name. Existing HTTP cache entries miss once
  because their backend identity now carries an explicit `http:` namespace.

### Changed

- The existing `openai` preset is now labelled **OpenAI API** to make its
  per-token API billing distinct from ChatGPT/Codex subscription allowance.
  Its endpoint, model, key variable and Chat Completions wire contract are
  unchanged and covered by an OpenAI-specific mock-server test.

### Fixed

- Independent Kimi review hardened the Codex subprocess boundary, including
  bounded stdout and stderr capture, child cleanup, event validation and
  diagnostic redaction. It also tightened atomic config publication, cache
  ownership and eviction, terminal finish handling, configuration validation,
  and the remote mutation-sweep argument contract.

## [2.2.0] - 2026-08-20

### Added

- **`drep init` writes `temperature` and `max_tokens` for the model you picked,
  not for its provider.** Both are properties of a model, and the presets held
  one value each: `kimi` sent no temperature because `k3` refuses one, and a
  required `max_tokens` of 200,000 because that is a number the endpoint
  accepts. The wizard now consults a distilled, weekly-refreshed copy of
  [models.dev](https://models.dev) - the one index publishing `temperature` and
  `limit.output` per model - so `k3` gets its own 131,072 and
  `kimi-for-coding` gets 32,768, where one provider-scoped number could not
  have been right for both. `GET /models` cannot answer this: it carries ids
  and nothing else.

  The registry only ever narrows. It may withdraw a `temperature` and may lower
  a *required* `max_tokens`; it never introduces either, because sending a
  parameter drep would have omitted is the direction that produces a 400, and a
  400 neither fails over nor retries. An index that disagrees with an endpoint
  therefore cannot break a provider that worked before this existed.

  Nothing about it can stop `drep init`. A missing, unreadable, unparseable or
  wrongly-shaped cache means "refetch"; a failed fetch falls back to a stale
  copy, or to the preset's own values; a model the registry does not name keeps
  the preset's values, which is what `drep init` wrote before. `--provider`
  runs do not consult it at all, so a scripted setup still needs no network.
  `DREP_QUIRKS_PATH` relocates the cache, which otherwise sits beside
  `auth.toml`.

  The rendered `drep.toml` says which of the two it wrote, because "this is the
  model's own limit" is a claim in a file you commit.

### Changed

- **open-agent-sdk 0.10.0.** Streamed text now reaches drep one `StreamEvent`
  per delta while the stream is open, where 0.9.x concatenated the whole
  response into a single block at its end. `run_one_query` already appended
  every text block it received, so the assembled response is byte-identical and
  nothing failed to compile - which is the hazard, since the types are
  unchanged and only the event count differs. `src/llm/client/tests/streaming.rs`
  now delivers the same bytes as one delta and as nine, splitting inside a JSON
  key and inside a number, and asserts the extracted value is the same; it
  fails against a client that keeps the first block, keeps the last, or joins
  the fragments with a separator.
- `a_response_with_no_finish_reason_is_retried` finally tests what it is named.
  Its fixture reported `"stop"`, because under 0.9.x a stream that never sent a
  `finish_reason` yielded no text at all and the case could not be written.
  0.10.0 delivers the text and finishes as `Unspecified`, so
  `test_support::sse_without_finish_reason` builds the real thing.
- `auth::ensure_dir_private` is now the single definition of "create this
  directory, and narrow it to 0700 only if drep made it", shared with the
  quirks cache. The two files sit in the same directory, so a second copy that
  only called `create_dir_all` would have left the credential store's own
  directory world-readable whenever the cache happened to be written first.
- The registry document is fetched compressed. models.dev serves it gzipped at
  399 KB against 4.01 MB uncompressed, and `reqwest` was built without the
  feature, so drep asked for the whole thing. On a 2 Mbit link that is 16
  seconds of an interactive command against a 20-second timeout. One
  consequence is deliberate: `reqwest` strips `Content-Length` from a response
  it decodes, so the header check is now a shortcut and the streaming cap is
  the bound - and it counts decoded bytes, which is what gets allocated.
- `crate::http` holds the one bounded GET. `drep init` makes two plain requests
  of its own, for the model listing and the registry document, and each had
  written its own client and body read.
- One models.dev fixture, in `test_support`, instead of one per suite. The two
  copies disagreed about whether `glm-5.3` accepts a temperature, so neither
  was readable as the fixture's claim. It now refuses one and `glm-5.2`
  accepts, which puts both directions on the same endpoint.

### Fixed

- **The registry could widen a fact instead of narrowing it.** Two providers
  may publish the same `api` URL, and nothing says their model lists are
  disjoint - models.dev ships `minimax` and `minimax-coding-plan` at one
  endpoint. Duplicate entries were merged last-wins, and an omitted field
  defaults to the permissive answer (`temperature: true`, no limit), so a
  sparse entry landing second re-introduced a parameter the model rejects.
  Which entry lands second is an accident of the vendor id's sort order. Facts
  now narrow field by field, which is the one guarantee the registry makes.
- **The credential store was written in place.** `auth.toml` was opened with
  `truncate`, so a crash, a full disk or a serialization failure between that
  and the last byte left it empty or half-written - and it is the one file drep
  holds that cannot be regenerated. It is now written to a sibling created 0600,
  synced, and renamed over the target.
- **`auth::normalise` lowercased the path of an endpoint with no scheme.** Its
  own rule is that a URL path is case-sensitive, and the scheme-carrying branch
  followed it; `localhost:11434/V1` did not, which is the spelling a local
  server is most likely to be typed as. Two such endpoints collapsed onto one
  entry, and one of them got the other's key.
- **Writing `drep.toml` followed a dangling symlink.** `Path::exists` reports
  false for a symlink whose target is missing while `fs::write` creates that
  target, so the "refuse to overwrite" guard saw nothing there and the config
  went to a path nobody named. The write is now one `create_new` call, which
  also closes the gap between the check and the write.
- The git environment scrub covers `GIT_OBJECT_DIRECTORY`,
  `GIT_ALTERNATE_OBJECT_DIRECTORIES` and `GIT_QUARANTINE_PATH` as well. They
  redirect where a child `git` reads and writes objects, so an inherited one
  points at the outer repository while every other setting names the intended
  one.
- **The model listing was read without a size ceiling.** `drep init` asks an
  endpoint the user has just typed which models it serves, holding a key while
  it does, and buffered whatever came back. The registry fetch written beside
  it had a ceiling and a chunked read from the start; the older listing call
  kept `text()`. Both now go through `crate::http::read_bounded`, which is the
  point of having one of it.
- **A rendered `drep.toml` claimed a model's output limit was unknown while
  printing it.** The comment above `max_tokens` is decided by whether the
  registry named the model's own limit, and that was read off `limit <
  fallback` - so a model publishing exactly the preset's fallback got the
  "not known here" wording for a number the registry had named.
- A failed hook rename left its temporary file behind. `drep init` is a command
  people re-run, so a repeatedly-failing install accumulated one file per
  attempt in `.git/hooks`. The quirks cache already cleaned up after itself.
- **`the_required_max_tokens_leaves_headroom_against_the_models_window`
  asserted something untrue.** `k3` publishes an output ceiling of 131,072 and
  `kimi-for-coding` 32,768, so the preset's 200,000 was above both rather than
  below either. The value stays - the endpoint is verified to accept it, and it
  is now only the fallback for a model the registry cannot name - and the test
  says what it actually pins.

## [2.1.0] - 2026-08-20

### Added

- **`drep init` is now interactive.** Run it with no `--provider` on a terminal
  and it asks: which provider (the preset table, with descriptions), which
  model and endpoint, where to get a key and then the key itself, whether to add
  a fallback provider, which hooks, and whether to gitignore the config.
  `--provider` still takes the scripted path unchanged; `--non-interactive`
  forces it, and `--interactive` forces the wizard where stdin is a pipe.
- **Keys are stored per machine instead of being exported by hand.** A pasted
  key goes to `~/.config/drep/auth.toml` (macOS:
  `~/Library/Application Support/dev.slb350.drep`) at mode 0600, keyed by
  endpoint, and the rendered `drep.toml` then carries no `api_key` line at all.
  `api_key = "${VAR}"` still works and still wins over the store, which is what
  CI needs. `DREP_AUTH_PATH` relocates the store.
- **`drep auth list` / `login` / `logout`**, for rotating a key, adding one for
  a hand-edited endpoint, and checking what is held. None of them prints a key.
- **`drep init` adds `drep.toml` to `.gitignore`** by default, asking first in
  the wizard. `--no-gitignore` opts out. It asks git rather than reading the
  file, so an existing rule (including a glob) is recognised, and a `drep.toml`
  that is already *tracked* is reported with the `git rm --cached` fix instead
  of being silently appended to a file that cannot affect it.
- **`doctor` reports where each provider's key comes from** - the config, the
  store, or nowhere.
- **The wizard writes a failover chain**, not just one provider, so the
  local-first/cloud-fallback pairing the chain was built for is reachable
  without hand-editing the file.
- **The wizard offers the models the endpoint actually serves.** After the key
  is entered, `drep init` asks `GET {endpoint}/models` and lists what came back,
  preselecting the preset's default when the endpoint still offers it and saying
  so when it does not. A model name outside the list is still accepted, and an
  endpoint with no listing route falls back to typing one exactly as before.
  This replaces a hardcoded default that nothing checked, where a typo or a
  model outside your plan surfaced as a 404 on the first push.
- **Re-running `drep init` on a configured repository now offers to replace
  it**, printing what is currently configured first and defaulting to no. That
  is how you switch providers; `drep auth login` rotates a key without touching
  the config. Non-interactive runs still refuse and name `--force`.

### Fixed

- **A second `drep init` half-applied itself.** The existing-config check ran at
  the config *write*, which is after the wizard has already stored a pasted key.
  So the second run asked every question, saved the credential, failed on
  "drep.toml already exists" and exited 0 - leaving the store changed, the
  config untouched and the provider not switched. The decision now happens
  before the first question.

- **Three subscription-plan providers, and a second wire protocol to reach two
  of them.** `drep init` gains `zai`, `minimax` and `kimi` presets alongside the
  existing four. Verified against the live endpoints on 2026-08-19: z.ai
  `glm-5.3` returned 7 findings in 32.6s,
  MiniMax `MiniMax-M3` 7 findings in 6.0s, Moonshot `k3` 6 findings in 28.7s.
  All three found the `eval()` on file contents and rated it `error`.
- **`protocol = "anthropic"`** on an `[[llm]]` block, for endpoints exposing the
  messages API rather than chat completions. Kimi for Coding and MiniMax publish
  their subscription tiers only that way. The default is `openai`, so no existing
  file changes. `doctor` tags a non-default protocol in its provider listing.
- **open-agent-sdk 0.9.0** carries the protocol itself: request path, auth
  header, body translation and streaming vocabulary, with extended thinking
  routed to the reasoning channel the SDK already had. Depended on from
  crates.io; it was briefly a path dependency during development, which also
  broke the remote mutation sweep, since `strix.local` cannot resolve a path
  that exists only on one machine.

### Changed

- **`temperature` is now `Option<f32>`; an absent value sends no temperature at
  all** rather than defaulting to 0.2. Two of the four models with presets
  reject the parameter outright — `k3` answers `only temperature 1 is allowed
  for this model`, `gpt-5.6-sol` refuses any value — and a 400 neither fails
  over nor retries, so "send none" had to be expressible. `drep.toml` in this
  repository now writes `temperature = 0.2` explicitly.
- **The cache key includes the protocol.** `api.minimax.io` serves `MiniMax-M3`
  over both `/v1` and `/anthropic/v1`; keying without it files one protocol's
  answer where the other looks for its own. Existing entries miss and re-run
  once.
- `json_parsing`'s inline test module was split into
  `src/llm/json_parsing/tests/` (four files, verbatim) as the file approached
  the 600-line limit.

### Fixed: response parsing and credentials

- **A response that was already JSON could be mangled by a fence *inside* it.**
  The extraction ladder tried the fence strategy first, so a valid JSON answer
  whose finding text quoted "```" had `working` replaced by that inner fence's
  body, and every later strategy then ran on prose - reporting `Unparseable` for
  an answer that was JSON from the first character. The whole response is now
  parsed before any fence is looked for. Found by drep's own pre-push gate,
  reviewing `json_parsing.rs`, which is the file that does this.
- **`drep auth`'s store no longer chmods a directory it did not create.**
  `save` narrowed the parent to 0700 unconditionally, so a `DREP_AUTH_PATH`
  under `/etc` would have taken `/etc` with it. Only a directory drep creates is
  narrowed; the file's own 0600 is what guards the key.
- **The store file is created 0600 rather than written and then chmodded**, so
  the key is never briefly world-readable, and a key containing a control
  character is refused at the prompt instead of failing on the first request.
- **Endpoint normalisation no longer lowercases the URL path.** Scheme and host
  are case-insensitive; a path is not, so `/API/v1` and `/api/v1` on one host
  collapsed onto a single entry and could hand one endpoint's key to the other.
- **`doctor` never prints a literal `api_key`.** A `${VAR}` reference is echoed,
  because showing which variable is the point; a literal value is reported as
  present without its contents, since that output is what gets pasted into bug
  reports and CI logs.
- **`wizard::Plan` hand-writes `Debug`**, having held pasted keys behind a
  derived one.
- **`temperature` is rendered with `{:?}`**: `Display` writes `1.0` as `1`,
  which TOML reads as an integer and `config::load` then rejects - from a file
  `drep init` had just reported writing.
- **The cache key formats temperature as a shortest round-trip float.** Six
  decimal places is coarser than `f32`'s resolution near 1.0, so two distinct
  temperatures could share a key.
- **Answering "Replace drep.toml?" no longer authorises overwriting a foreign
  git hook.** The interactive answer applies to the config it asked about;
  `--force` remains the only thing that clobbers a hook drep did not write.
- **No test writes to the process environment.** `std::env::set_var` is `unsafe`
  in edition 2024 because a concurrent reader is a data race, and `cargo test`
  is multi-threaded - the three call sites' "single-threaded test process"
  safety comments were simply untrue. The auth path and the wizard's
  environment lookup are now injected instead.

- **A leading `<think>...</think>` block is stripped before the JSON extraction
  ladder runs.** MiniMax's M-series over its OpenAI-compatible endpoint, and
  most local llama.cpp and MLX builds of Qwen, emit the whole reasoning trace
  inline in `message.content`. Deliberation about a code review quotes code, so
  that trace carries a fenced block of its own, and `FENCE_RE` takes the first
  fence — the ladder selected the reasoning's sample, every later strategy
  failed on it, and the file came back `Unparseable`, which by design neither
  fails over nor retries. Every file would have failed with the fallback never
  consulted.
- `api.kimi.com/coding/v1` requires `max_tokens` and answers a bare
  `invalid_request_error` 400 without it, which names no field. The `kimi`
  preset sets 200,000; the rule that presets carry no cap otherwise is now
  asserted as an exact exception list rather than a blanket prohibition.

### Fixed: compatibility and test stability

- The declared MSRV is 1.88. `ignore` 0.4.30 uses let-chains without declaring
  its own `rust-version`; measured builds fail on 1.86 and 1.87 and pass on
  1.88. Pinning the dependency back would freeze the file walk. Raising the
  floor also enabled the matching clippy lints in the source and tests.
- `two_endpoints_serving_the_same_model_do_not_share_a_cache_entry` failed on
  Linux and passed on macOS. Run one's mock servers were dropped at the end of
  a block, which frees their ephemeral ports, and Linux hands the next listener
  a port it just released - so the "revived head" came up on the address the
  fallback had used, the two endpoints were the same string, and the keys
  matched. The servers now live for the whole test, and it asserts the two
  endpoints differ before comparing keys. Nothing was wrong with the cache key.
  The same failure took the mutants job with it, as a failing baseline.
- The first full mutation sweep in CI found a survivor: deleting the `!` from
  `!missing.contains(&spec.name)` in `doctor::write_tools_section` made the
  missing-tools list permanently empty, and no test noticed. Both tests that
  cover it branch on whether a real binary happens to be installed on the
  machine, and both take their "nothing is missing" path when it is - the same
  path the broken version takes, which is why it passed on a runner that has
  `tsc`. Two tests now ask the question with no dependency on the machine,
  against a language whose tool is a command name nothing can have: one for the
  list being populated, one for a tool shared by two languages appearing once.
  Verified by applying the mutation by hand and watching them fail.
- The v2.0.0 release built and published every binary, then failed to push the
  Homebrew formula. The `publish-homebrew-formula` job passes the
  whole `dist plan` manifest to the runner as one environment variable, Linux
  caps a single environment variable at 128 KB (`MAX_ARG_STRLEN`), and the
  release manifest exceeded it because cargo-dist embeds the changelog section
  twice. Release entries now stay concise so the manifest remains below the
  process limit.

## [2.0.0] - 2026-08-19

drep is a Rust binary, and the scope is much smaller. It runs the linters and
formatters your repository already configures, sends the code you changed to an
LLM for review, and gates commits and pushes on the result. That is all it does.

### Added

- A single binary for macOS and Linux, x86_64 and arm64. Install with the shell
  installer from the release, or `brew install slb350/tap/drep`.
- `drep init` writes `drep.toml` and native git hooks, handling `core.hooksPath`
  so a repository-local hook is not silently ignored.
- A failover chain: `[[llm]]` is an ordered array, and a timeout, refused
  connection, 429, 5xx or empty answer falls through to the next provider. A 401
  does not, because that is a broken key.
- `drep lint-docs`, ten rule-based markdown checks with no LLM and no network,
  gated by `--fail-on <severity>`.
- `drep doctor` reports which languages, tools and providers are visible.

### Changed

- Deterministic tool findings gate; LLM findings inform unless `--fail-on` opts
  them in. Splitting by source rather than severity is what makes the gate
  calibratable.
- Exit 2 means something that should have run did not: an unreachable endpoint,
  a file too large for the model, a configured tool that is not installed. It is
  never reported as a pass.
- Configuration is `drep.toml`. `api_key` names an environment variable rather
  than holding a secret.
- Python, JavaScript, TypeScript, Go and Rust are all first-class. Adding a
  language is an entry in one table.

[Unreleased]: https://github.com/slb350/drep/compare/v3.3.1...HEAD
[3.3.1]: https://github.com/slb350/drep/compare/v3.3.0...v3.3.1
[3.3.0]: https://github.com/slb350/drep/compare/v3.2.4...v3.3.0
[3.2.4]: https://github.com/slb350/drep/compare/v3.2.3...v3.2.4
[3.2.3]: https://github.com/slb350/drep/compare/v3.2.2...v3.2.3
[3.2.2]: https://github.com/slb350/drep/compare/v3.2.1...v3.2.2
[3.2.1]: https://github.com/slb350/drep/compare/v3.2.0...v3.2.1
[3.2.0]: https://github.com/slb350/drep/compare/v3.1.14...v3.2.0
[3.1.14]: https://github.com/slb350/drep/compare/v3.1.13...v3.1.14
[3.1.13]: https://github.com/slb350/drep/compare/v3.1.12...v3.1.13
[3.1.12]: https://github.com/slb350/drep/compare/v3.1.11...v3.1.12
[3.1.11]: https://github.com/slb350/drep/compare/v3.1.10...v3.1.11
[3.1.10]: https://github.com/slb350/drep/compare/v3.1.9...v3.1.10
[3.1.9]: https://github.com/slb350/drep/compare/v3.1.8...v3.1.9
[3.1.8]: https://github.com/slb350/drep/compare/v3.1.7...v3.1.8
[3.1.7]: https://github.com/slb350/drep/compare/v3.1.6...v3.1.7
[3.1.6]: https://github.com/slb350/drep/compare/v3.1.5...v3.1.6
[3.1.5]: https://github.com/slb350/drep/compare/v3.1.4...v3.1.5
[3.1.4]: https://github.com/slb350/drep/compare/v3.1.3...v3.1.4
[3.1.3]: https://github.com/slb350/drep/compare/v3.1.2...v3.1.3
[3.1.2]: https://github.com/slb350/drep/compare/v3.1.1...v3.1.2
[3.1.1]: https://github.com/slb350/drep/compare/v3.1.0...v3.1.1
[3.1.0]: https://github.com/slb350/drep/compare/v3.0.0...v3.1.0
[3.0.0]: https://github.com/slb350/drep/compare/v2.9.0...v3.0.0
[2.9.0]: https://github.com/slb350/drep/compare/v2.8.0...v2.9.0
[2.8.0]: https://github.com/slb350/drep/compare/v2.7.2...v2.8.0
[2.7.2]: https://github.com/slb350/drep/compare/v2.7.1...v2.7.2
[2.7.1]: https://github.com/slb350/drep/compare/v2.7.0...v2.7.1
[2.7.0]: https://github.com/slb350/drep/compare/v2.6.1...v2.7.0
[2.6.1]: https://github.com/slb350/drep/compare/v2.6.0...v2.6.1
[2.6.0]: https://github.com/slb350/drep/compare/v2.5.1...v2.6.0
[2.5.1]: https://github.com/slb350/drep/compare/v2.5.0...v2.5.1
[2.5.0]: https://github.com/slb350/drep/compare/v2.4.0...v2.5.0
[2.4.0]: https://github.com/slb350/drep/compare/v2.3.0...v2.4.0
[2.3.0]: https://github.com/slb350/drep/compare/v2.2.0...v2.3.0
[2.2.0]: https://github.com/slb350/drep/compare/v2.1.0...v2.2.0
[2.1.0]: https://github.com/slb350/drep/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/slb350/drep/releases/tag/v2.0.0
