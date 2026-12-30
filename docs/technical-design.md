# Technical design: drep

drep is one binary. It reads files, runs the tools the repository configures,
asks a model about the code that changed, and exits 0, 1, 2 or 3. There is no
server, no database, no platform client and no background work.

This document is the structure. `AGENTS.md` carries the invariants, each with
the defect that produced it; where the two overlap, this file says what the
shape is and `AGENTS.md` says why it cannot change.

## The pipeline

```text
arguments / --staged / --diff <ref>
        |
   files::expand_named  ->  Expansion { targets, rejected }
        |
   Work items  (path + content, or path alone when the file is too large)
        |
        +--> deterministic: languages::runner  ->  findings that gate
        |
        +--> semantic:      analysis::code_quality -> findings that inform
        |
   CheckOutcome { findings, unanalyzed }  ->  gate  ->  render  ->  exit code
```

`check` and `lint-docs` share the last two steps and nothing before them. They
own disjoint file classes: `files::is_scan_target` is registered-language
source, `files::is_markdown` is markdown, and nothing satisfies both.

## Modules

| Module | Responsibility |
| --- | --- |
| `main.rs` | clap entry point; turns every error into an `ExitCode` |
| `cli/check/` | `input`, deterministic tools, `refusal`, `review_budget`, rendering and exit codes |
| `cli/mod.rs` | the command surface, the shared `--fail-on` parser, and `MachineFiles` |
| `cli/lint_docs/` | markdown command, `--staged`, `--fail-on` |
| `cli/doctor.rs` | what languages and tools are visible here, which providers, and what site policy does to them |
| `cli/doctor/llm.rs` | the `LLM analysis` block: the raw-file listing and the credential probe |
| `cli/doctor/site_section.rs` | the `Site policy` block and the per-provider clamp note |
| `cli/init/` | `drep.toml` and native git hooks; `presets`, `config_file`, `hooks` |
| `cli/render.rs` | the finding line and the "could not be analyzed" block, shared |
| `languages/spec.rs` | `ToolSpec`, `LanguageSupport`, the registry |
| `languages/definitions/` | the language table: extensions, tools, conventions |
| `languages/runner/` | tool resolution, execution, and the output parsers |
| `files/` | file-class predicates, the walk, and CLI path expansion |
| `diff/` | `--staged` and `--diff <ref>`, by shelling out to git |
| `llm/chain.rs` | the provider chain: failover, demotion, per-provider cache key |
| `llm/backend.rs` | the HTTP/Codex backend boundary used by each provider |
| `llm/client/` | a thin layer over `open-agent-sdk` |
| `llm/codex/` | isolated Codex command, diagnostic, process bounds and JSONL parser |
| `llm/cache.rs` | content-addressed response cache |
| `llm/concurrency.rs` | the permit limiter |
| `llm/json_parsing.rs` | tolerant extraction of JSON from a model response |
| `llm/models.rs` | asking an endpoint which models it serves |
| `llm/quirks.rs` | the cached model-quirks registry, distilled from models.dev |
| `analysis/payload.rs` | rendering a file or hunk set into the prompt payload |
| `analysis/code_quality.rs` | the semantic pass |
| `analysis/findings.rs` | `Severity` and its ordering |
| `docs/` | the markdown checks: `fence`, `lines`, `links`, `blocks` |
| `config.rs` | `drep.toml`: parse, `${VAR}` expansion, validation |
| `config/env.rs` | `${VAR}` substitution and the one definition of a reference |
| `config/site.rs` | the machine-level policy file, the concurrency ceiling, and the marker refusal |
| `auth.rs` | the per-machine credential store, keyed by endpoint |
| `auth/command.rs` | resolving a provider credential by running a configured argv |
| `text.rs` | `excerpt`, the only bounding of text drep did not write |

## Two layers, split by source

`languages/` is the only place a language is named. A `LanguageSupport` carries
its extensions, its deterministic tools and the conventions its prompt names;
`languages::detect(path)` answers "which language" everywhere. Register a
family under `definitions/` and include its paths in the published hook filter.
The Godot family separates GDScript from shader code and excludes engine
cache paths even for Git hunks and named files that bypass the walker.
The gdlint parser reads stderr because gdtoolkit 4.8 text output includes
parse failures there. Its GitLab JSON can omit those failures from a batch
that also contains ordinary lint findings.

Blood reports paths relative to `workspace.blood` even when invoked
inside a member. The configuration cache checks the workspace member
list (literal paths, `*` and `**`) before grouping packages. Unlisted
packages keep their own `package.blood` root. Both `doctor` and
`check` use this lookup. Blood lint emits structured findings with spans
or stops at a compiler rejection. The latter uses the existing
`typecheck` finding kind so narrowing keeps errors in callers. A refusal
without a usable location makes the tool unavailable. Bandage uses the
shared SARIF parser and its own `bandage.toml` marker.

**Deterministic** findings come from the project's own tools and always gate.
Three rules govern them:

- Repository-local resolution before PATH, so a project is checked by the
  version its CI runs.
- Each file is assigned to its nearest configured ancestor, decided by
  `ToolSpec::config_files`; batches are per tool and workspace. Local
  executable resolution walks from that workspace to the repository root, so
  hoisted dependencies remain available. Ordinary tool processes are capped
  at four concurrent invocations; repository-wide clippy tasks are serialized
  so workspace fan-out does not create build-lock contention itself.
- `unavailable` is not a pass. `ToolSpec::diagnostics_stream` exists because
  `go vet` writes diagnostics to stderr, and reading stdout alone reported
  every Go file clean.

A whole-project tool is invoked bare and its findings narrowed to the files
being checked: `cargo clippy` rejects path arguments, and passing paths to
`tsc` makes it ignore `tsconfig.json`, so both use `ToolArguments::Project`. `go vet` uses `ToolArguments::GoPackages`:
it is handed each changed file's package directory once, as `./dir`, because handed files it type-checks them as a
package of their own, and its findings are narrowed the same way. `go list -e -json` runs first, because one directory
with no buildable file or one package that fails to load aborts vet for every package in the call: a file the build
excludes is reported in `ToolOutcome::excluded` and leaves the batch, neither failed nor compiled, and a package's load
errors become its findings in place of a vet run. A type-check or load failure is kept through narrowing wherever it
points, since the package it names was not vetted. So is a finding in a directory vet was not handed, which is a
dependency that did not compile.
Clippy's process ceiling is 30 minutes because Cargo's build-lock wait happens
inside that process; other tools retain the two-minute default.

Under `--staged` the tools read the working tree while the commit holds the committing index. drep lists every path
whose working-tree state that index does not hold, untracked files git does not ignore, dirty submodules, edits to files
marked `assume-unchanged` or `skip-worktree`, which `git diff` hides, and files whose raw bytes a clean filter hides,
included (`diff::uncommitted_paths`); a `skip-worktree` file a sparse checkout left out is index-only, which no tool can
read but which can still configure one, and which refuses the task whose batch it is. Files git ignores are left out:
dependencies, build outputs and generated code are what a tool reads in every mode, and no commit holds them, and
refuses a tool that would read one. A tool `ToolSpec::reads_other_sources` says reads beyond its files (every
whole-project tool, and a per-file tool that follows imports or sourced files) is refused by any of them; one that reads
only its files by a file it lints or one of its config markers rooted in the file's directory or any above it within the
root, matched through a symlink by its target too, a marker link to a deleted target included. A file whose tool's
configuration is staged but missing from the working tree fails too. Each such file fails with `uncommitted_changes`;
drep never modifies the working tree. `--diff` and `--pre-commit-push` check a commit too, the tip (`HEAD` without
`--tip`), so they refuse in the same way: they list those paths and every path the index does not share with the tip
(`diff::diverging_from`). A push of a branch that is not checked out therefore refuses its linters rather than linting
another tree.

The planner groups files without a configured workspace by tool and parent
directory. It indexes conflicting paths by lexical parent and shares each
ancestor's marker lookup across sibling packages for this invocation.
Literal markers can name nested paths or lead through dangling symlinks.
An extension glob applies only to entries directly in its directory.
Working-tree and index-only changes retain separate evidence.

**Semantic** findings come from the model and inform unless `--fail-on` opts
them into gating. The model parses nothing, which is why multi-language support
needed no grammars. Severity thresholds over LLM output were never a usable
gate; splitting by source is what makes one calibratable.

The system prompt defines a high-signal merge-review threshold: a finding must
be concrete, reachable, materially consequential and worth fixing before
merge. It excludes speculative hardening, implausible extreme edge cases, nits,
cleanup and optional refactors.

Authoritative staged, diff, pre-commit-push and bare push-gate checks enforce a
three-round semantic-remediation budget by default. The accounting is
two-phase: an atomic pending slot is reserved before a cold provider request,
then retained only if a fresh finding blocks under the same `--fail-on`
threshold as the exit gate after compile-claim suppression and acknowledgements.
A fresh blocker retains the slot even on partial failure. Advisory results and
pure failures refund it.
Cached verdicts and deterministic tools remain available at the limit; a cold
semantic miss becomes `ReviewLimit` and exits 2 without contacting a provider.
Once reserved, the selected misses bypass cache so a concurrently published
cache entry cannot be counted as this process's fresh response.

Cache-only preflight processes one request at a time. A partially cached
diff keeps its cached findings and sends only missing parts for fresh
review under the same reservation. Provider reports count a file once
per provider, including when the answers span cache and live passes.
The producer validates each request, then waits for a permit on the first
eligible provider before preparing the next. Empty, unsupported and
unsplittable inputs need no permits. Each attempt releases its permit before failover. A batch of
unparseable replies can therefore wait on a slower fallback while the
primary handles new files. Results merge in input order.

Named-path checks and library calls can mix cache hits and misses. Each
provider's cache is checked before demotion or a permit wait. A queued miss
keeps its cache key and releases the prompt. The request is rendered again
from the same immutable hunks when the permit is available. No file is
reopened and no lookup is repeated after waiting. The chain validates each
effective concurrency limit before constructing the backend.

The slots live under the current worktree's Git directory, partitioned by
branch identity. Range checks append the resolved base commit to that identity
before hashing. The same commit feeds the diff, so aliases share a cycle,
changes to the local tip retain it and a new remote base starts a new cycle.
Checks without a base retain the branch-only key.
A worktree-wide advisory lock and fixed, atomically-created
filenames prevent concurrent checks from oversubscribing the configured limit.
Each pending lease carries an owner token; commit and refund verify it while
holding the same lock, so an expired owner cannot alter its successor's slot. A
passing, nonempty full diff, pre-commit-push or bare push-gate check removes
committed slots while preserving another process's pending reservation. This
includes a complete cache-only hit. The gate decides completion before the
warm-and-reconnect handshake changes a successful exit to 3. Empty branch
state is removed. Pending or incomplete slots older than seven days are
recoverable after a killed process. `max_review_rounds` defaults to 3;
`--max-review-rounds N` raises it for one run and `--unlimited-reviews` is the
explicit escape hatch.

Claim, commit and reset writes fail closed. They are authoritative quota state,
not disposable response-cache maintenance: reporting a clean reset that could
not be persisted would make the rendered cycle state disagree with the next
invocation. Cache eviction remains best-effort because losing cached responses
changes only latency, not authorization.

## Input and diff modes

`files::expand_named` is the single answer to "what did the user ask for, and
what could I not do with it". It returns `Expansion { targets, rejected }`,
resolves an empty argument list to the repository root, and takes one
`fs::metadata` per named path. A file the running command's predicate rejects
is `FailureReason::Unsupported`, carrying the extension and what to run
instead; a walk that finds nothing analyzable is legitimately empty.

Every `diff` query takes the file-class predicate as a parameter:
`staged_files`, `changed_since`, `staged_hunks`, `hunks_since`, `hunks_between`.
`check` passes `is_scan_target`, `lint-docs --staged` passes `is_markdown`.

drep, not the repository's attributes or the user's git configuration, decides
the diff format: every query runs through `diff::git_diff`, which passes
`-c core.quotePath=true -c diff.suppressBlankEmpty=false` and `--text
--no-textconv --no-ext-diff --no-color --src-prefix=a/ --dst-prefix=b/
--diff-filter=ACMRT`. `hunks::parse_unified_diff` reads each hunk body by the
counts in its `@@` header, as git's `apply.c` does, so hunk content cannot pose
as a file header, and `quoting::decode` decodes the paths git C-quotes.

The published pre-commit pre-push hook uses `--pre-commit-push` with filename
passing disabled. That adapter reads pre-commit's FROM/TO ref environment and
feeds it to `hunks_between`, so the published hook and the native hook both
review a pushed diff. When pre-commit deliberately omits refs for a new branch
whose history reaches a root commit, the adapter preserves its all-files
decision. Missing, partial or non-UTF-8 hook context fails instead of silently
falling back to paths mode.

Two size ceilings, deliberately separate. `analysis::payload::PAYLOAD_MAX_BYTES`
(256 KiB) applies to the rendered code in each request, including headers
and gutters. Diffs that fit retain their original context and cache keys.
On overflow, drep packs additions and removals in file order, splitting
only between lines. Runs containing only removals retain a neighboring
line so the reviewer can cite surviving code. When a request combines
unrelated removal blocks or switches to additions, it includes a separate
instruction and counts that text against the same limit. A replacement can use
a short addition from that run as a reference. The addition still gets
its own review with the other changes. Drep reserves
space for that line, splitting again if necessary. Acknowledgements for
these parts include the removed source as well as the surviving line, so
distinct removals sharing a line can be adjudicated independently.
Drep sizes all parts before sending any. Oversized whole-file checks, indivisible changes and
deletion excerpts without room for a surviving line fail with
`PayloadTooLarge`.
`cli::check::input::READ_MAX_BYTES` (8 MiB) only stops `read_to_string` pulling
a pathological file into memory. A file too large for the model is still
linted, through `Work::lint_only`.

## The LLM layer

### The payload

`analysis/payload.rs` renders each line as `{marker}{n:>6} |` followed by a
space, with a blank number for removed lines. The model is never asked to
derive a line number from an `@@` header, and a finding on a line outside
`Payload::valid_lines` is dropped rather than clamped to the nearest one.
The analyzer builds the set only when a response contains issues. Both
rendering and validation use the hunk's new-file line numbers, including
context lines. For split diffs validation is local to each part. A failed
part leaves the file unanalyzed even if another part produced findings.
The public renderer still returns the set alongside its text.

### The chain

`[[llm]]` is an array of tables and the order is the failover chain.
`Config::providers()` returns the enabled entries in file order and
`llm/chain.rs` tries them in turn. Each `Provider` owns a `ProviderBackend`:
`Http(LlmClient)` or `Codex(CodexClient)`. The chain, cache and analyzer depend
on that boundary rather than on an HTTP endpoint.

Two questions, deliberately answered by different predicates:

- `should_failover` decides whether the chain advances. Status-less failures
  (timeout, refused connection, empty body) and 408/429/5xx advance. A 401/403
  stops it, because that is misconfiguration and falling back would mask it. A
  non-empty unparseable body advances after three response attempts, because a
  fallback can salvage model-side garbling.
- `is_sticky` decides whether the failure is remembered for the run. It is
  the endpoint-level subset of failover errors plus authentication/contract
  failures. An unparseable answer advances for this file but is not sticky,
  because another file from the same provider may parse normally.

Backend failures carry a typed kind. Authentication and contract failures stop
and are sticky; a request-shaped failure stops without poisoning later files;
an explicitly classified usage-limit failure can fail over and is sticky.
Current Codex JSONL emits only a human message for terminal failures, so an
unknown nonzero exit stays `UnknownExit` and is never classified by matching
prose.

Demotion is sticky for the run and re-checked after the concurrency limiter,
because files run concurrently and a check taken only before acquiring a permit
stops nothing that had already started.

A one-provider chain collapses to that provider's own `FailureReason`;
`ChainFailed` appears only for a chain of two or more, keeping single-provider
errors direct while preserving per-provider detail for a failed chain.

### Responses

The response schema includes `compile_failure`, an explicit statement that the
finding claims the code cannot compile. Successful clippy, tsc, or go-vet
outcomes are carried back to the orchestrator per file; only a matching LLM
compile-failure claim is suppressed. Semantic findings are unchanged.

Each accepted LLM finding is fingerprinted from its file, category and nearby
source. `.drep/acknowledgements.toml` stores rejected fingerprints. Checks load
the file read-only and filter matches; `drep acknowledge` is the only writer,
publishing it atomically. Because line numbers are excluded from the hash, a
pure line shift does not resurrect a finding, while a local source edit does.
The store is repository content, so a symbolic link at `.drep` or at the file
is refused rather than followed, and a parse error reports toml's excerpted
message rather than the offending source line.

The HTTP backend uses `open-agent-sdk`. The subscription backend invokes
`codex exec --json` with ChatGPT authentication forced. It runs in an empty
temporary working directory with an allowlisted environment, ephemeral state,
read-only sandboxing, approval disabled, user/project configuration ignored,
and every tool surface that can be switched off disabled, including the
default-on `view_image` and the subagent tools behind `agents.enabled`. What
Codex keeps (its `exec` host, `apply_patch` and MCP resource readers) reaches
no file, network or server in that configuration. The payload is written to
stdin; the existing review contract is supplied as a replacement instructions
file; a strict output schema constrains the final agent message.

The subprocess deadline covers stdin, stdout, stderr and exit. Output is
bounded, the child is killed and reaped on timeout, and stderr is retained only
as a short sanitized excerpt. The JSONL parser accepts lifecycle/progress,
reasoning, todo-list and one final agent message followed by `turn.completed`.
Command, file-change, MCP, web-search and subagent events are contract
violations rather than ignorable progress. A terminal error event is surfaced
as a bounded `UnknownExit` diagnostic without classifying its human message.

`finish_reason` decides whether asking again can help. `Length` and
`ContentFilter` are request-shaped: the same request hits the same cap, so they
end the attempt as `ModelStopped`, never fail over and never demote. Everything
else stays retryable, including `Unspecified`, which several OpenAI-compatible
servers always return.

Three response outcomes, three rules:

| Outcome | Class | Retried? | Fails over? |
| --- | --- | --- | --- |
| Empty body | transport | yes | yes |
| Parsed only after brace-balancing (`Truncated`) | deterministic | no | no |
| No JSON at all | `Unparseable` | up to `NO_JSON_ATTEMPTS` | yes |

The no-JSON retry lives in `complete_json`, not in the SDK's retry layer:
returning `Err` there would surface it as `Transport` once attempts ran out,
which would misclassify a model-response problem as transport. A final
`Unparseable` may fail over for that file but never demotes the provider.

### Cache

A directory of one JSON file per entry under
`directories::ProjectDirs::cache_dir()`, sharded by the first two hex
characters of the key. The key is blake3 over six length-prefixed inputs and
includes a backend identity, not just the model, computed inside the failover
loop through `Provider::cache_key`. HTTP identity includes endpoint and wire
protocol. Codex identity includes ChatGPT auth mode, CLI version and reasoning
effort. One model served by the OpenAI API and by a ChatGPT subscription must
never share an entry. Defaults: 30-day TTL, 256 MiB.

Writes go through a uniquely named temporary file in the destination shard and
atomically replace the canonical entry. A concurrent reader therefore sees the
old complete JSON or the new complete JSON, never an in-progress write, and a
destination symlink is replaced rather than followed.

`--cache-only` walks the provider chain's cache identities without contacting
a backend. A miss is distinct from failed analysis and exits 3. `--push-gate`
uses that mode first: a warm diff passes immediately; a cold diff is reviewed
and cached in the foreground, then exits 3 so Git discards the remote
connection that sat idle during review. The next `git push` reconnects and is a
fast cache-only verdict. A failed warm or blocking finding retains exit 2 or 1
and never prints the reconnect instruction.

## Failure contract

The analyzers propagate transport and parse failures rather than swallowing
them. A file that could not be analyzed is counted, reported in its own block,
and makes the run exit **2**. Exit 1 means analysis ran and found something
blocking. `--format json` carries `unanalyzed` alongside `findings` so a
consumer can tell a clean run from one that never happened.

Exit 3 is the successful pre-push reconnect handshake, not a failure to
analyze: the missing review completed and is now cached, but the current Git
transport is intentionally abandoned before it resumes after a long idle.
Generated hooks map every unknown nonzero drep status to exit 2, so a crash,
signal, or future exit code cannot silently let a push through.

`LintOutcome` and `CheckOutcome` carry the gate's decision rather than letting
the renderer re-derive it from the findings and the threshold. The threshold
governs findings, not failures: `lint-docs` exits 2 for a file it could not
read whatever `--fail-on` says.

## Markdown

The ten checks share one document analysis. `docs::fence::Fences` is
derived once per file and is the single answer to "is this line inside a code
fence"; a check that tracks fence state itself is the bug. Which checks consult
it is decided by one question: would this check's advice be wrong inside a
fence? Headings, `long_line` and the link checks, yes. `tab_character`, yes,
because "replace tabs with spaces" would break a Makefile sample.
`trailing_whitespace`, no.

Fences are CommonMark 0.31.2's fenced code blocks: a run of three or more
backticks or tildes opens one, only the same character, at least as long and
followed by nothing, closes it, and a block left open runs to the end of the
file. The one deliberate relaxation is indentation, which is unbounded so a
fence inside a list item is still a fence. An indented code block (section
4.4) is code too: four columns after a blank line, another code line, a fence
or the top of the file. An indented line under a list item stays prose, since
the item's content offset is not tracked, and one that follows paragraph text
is a continuation. An HTML block (section 4.6, except the comment, which has
its own handling) is raw HTML to its end condition, so the heading and link
checks skip it; a block whose end marker never arrives is plain text. The link
checks treat an `<https://...>` autolink as a link.

Files without a `<` skip the HTML masks. A failed block search rules out
later closers of that kind. On lines with brackets or a possible URL, the
link scanner finds complete links from right to left and masks them from
left to right. This preserves the outer link in an image badge and avoids
rescanning the rest of the line for every unmatched opening bracket.

Severity answers whether the finding changes how the document renders, which is
what keeps `--fail-on` calibratable. `unclosed_code_fence` alone is `error`.

`lint-docs` touches `docs` and `files` and nothing else: no config file, no
provider chain, and no cache.

## Configuration

`drep.toml`, discovered under the repository root. `api_key` names an
environment variable rather than holding a secret, and `config::env_var_refs_in`
is the single definition of a `${VAR}` reference, shared by the substituter and
by `doctor`. The top-level `max_review_rounds` defaults to 3 and rejects zero.

A provider's credential is resolved in one pass, in `auth::resolve`, in this
order: an explicit `api_key`, then `api_key_command`, then the endpoint-keyed
store, then nothing — which `LlmClient::new` turns into an empty key so the SDK
sends no protocol authentication header. A configured header may provide the
endpoint's complete authentication scheme in that last case.
`auth::source_of` is the only statement of that order, and `doctor` calls it
rather than restating it. `api_key_command` is an argv run with no shell, whose
stdout trimmed at both ends is the credential — the trailing newline every
helper prints, and a leading space that a header value cannot carry anyway,
which `AuthStore::set` already trims off a pasted key. Setting it alongside
`api_key` is rejected at load, beside the unknown backend and the misspelled
protocol, because two answers to one question is not a precedence puzzle. A
malformed `${...}` reference reports only the shape of the defect, never the
argument that may contain a secret. A Codex entry rejects the command with the
other HTTP-only fields.

It resolves in that one pass, so each entry's command runs exactly once per
process: a short-lived credential re-minted per file fails per file, which the
chain's demotion logic reads as an endpoint problem. There is no disk cache and
no TTL behind it — drep is a short-lived process, so a credential on disk buys
nothing and adds a file worth stealing.

A failing command is fatal there, before the chain exists, which is what makes
it structurally unable to fail over. That is the same rule a 401 follows:
routing around a broken credential path is what hides it. The diagnostic names
the program and the exit status and nothing else, because a misconfigured
helper can print the token to either stream and an error message is the one
place it would escape. `KeyCommandError` carries no captured output, which is
what keeps that true of `{:?}` as well as of `Display`. Stdout is read with a
64 KiB ceiling while the direct child is polled for exit. That exit is decisive
even if a background grandchild inherited the pipe, so an unrelated descendant
cannot turn a successful helper into a timeout; the biased select and bounded
final drain retain bytes the helper wrote before exiting without waiting for
the descendant to close the pipe.

`backend` defaults to `http`. HTTP entries
accept `endpoint`, `api_key`, `api_key_command`, `headers`, `protocol`,
`temperature`, `max_tokens` and
`max_retries`; they reject the Codex-only `reasoning_effort`. A `codex` entry
requires `model`, accepts an optional `reasoning_effort`, and rejects every
HTTP-only field, so a subscription selection cannot silently become API
traffic. It requires the separately installed Codex CLI and ChatGPT-managed
login; drep's endpoint-keyed auth store is not involved.

Validation is deliberately strict at load, because each of these can only fail
later and less legibly: a file declaring no providers, or none enabled, is
rejected; `max_concurrent = 0` is rejected, since a semaphore with no permits
would hang with no message. Disabled entries are inert - `${VAR}` expansion and
field validation both skip them, and so does credential resolution, which for an
`api_key_command` also means no subprocess - so parking a cloud provider does not
require its key to be set. An unknown key in an entry is a load error rather than a silent drop, which is
what a `[llm.headers]` table written against a drep that could not send one used
to be: accepted, discarded, and indistinguishable from working. `LlmConfig`
hand-writes `Debug` to redact `api_key`, prints an `api_key_command` as its
program name plus an argument count, and prints `headers` as its names alone,
because an argv and a header value can each carry the credential too.

`[llm.headers]` and drep's own `User-Agent: drep/<version>` are merged once, by
`config::effective_headers` at `LlmClient::new`, and the result is stored as
`LlmClient::headers`. The default is only created when the configured table
names no user agent, matched case-insensitively, so an entry that sets one gets
one header rather than two. `complete_json` applies that resolved map and
settles no precedence of its own, which is what keeps the request, `LlmClient`'s
`Debug` and `drep doctor` answering the same question the same way: with the
default applied inside the request instead, a config naming one header printed
one and sent two, and a config naming none printed an empty set and still sent a
user agent - and the operator debugging a gateway 403 is asking `doctor`
exactly that. `doctor` marks a name the entry did not write as `(default)`,
comparing the configured set against the effective one rather than naming
`User-Agent` itself, so a second default cannot be added without that listing
reporting it. The resolved map still goes on after the SDK's protocol defaults,
and `AgentOptionsBuilder::header` replaces case-insensitively, so a configured
`Authorization` is the one sent. That replacement never has to choose between
two *configured* spellings, because `validate` refuses a table holding both:
the two are equal keys to HTTP and distinct keys to a `BTreeMap`, so the
surviving one would be chosen by byte order while `doctor` and both `Debug`
impls went on listing the other.

The cache key carries a conservative request identity: protocol, `max_tokens`,
and the effective header set, in addition to endpoint, model, prompt, and
temperature. Header names are canonicalised case-insensitively and values
remain exact hash inputs. drep cannot tell whether an arbitrary header is only
a credential or selects a tenant, route, or feature variant, so a rotation
cold-starts the cache rather than reusing an answer from a request that may have
reached different backing behavior.

Every HTTP endpoint is an exact origin rather than the start of a redirect
chain. `open-agent-sdk` 0.11.2 disables redirects for both completion request
paths; `http::client` independently disables them for drep's model-listing and
quirks fetchers. This is deliberately stricter than stripping selected headers
only on a cross-origin hop: an Anthropic `x-api-key` is not one of reqwest's
built-in sensitive names, and a same-origin redirect would replay even a
standard `Authorization` header. A `30x` therefore reaches the caller's normal
status classification and no second request is made.

### The site policy layer

`drep.toml` is per-repository and `drep init` gitignores it, so a control written
there is per-developer and opt-in — which means off for the person who most
needs it. A second layer sits above it, at
`/Library/Application Support/drep/site.toml` on macOS and
`/etc/drep/site.toml` elsewhere. Deliberately not the `ProjectDirs` directory
holding `auth.toml` and the cache: a policy file the policed developer can edit
without privilege is not a policy file, and the same reasoning is why nothing
in it is `${VAR}`-expanded.

`DREP_SITE_CONFIG` names the file only when none is installed at that path,
which is what an installation keeping it elsewhere needs and what every test
needs. It cannot displace an installed one: an override that could would leave
the layer one `export` away from off, and `refuse_markers` — rejected in
`drep.toml` on the grounds that a refusal a developer can delete is not one —
would be deletable by exporting a path to an empty file. Presence is
`symlink_metadata`, matching the marker probe. Only `NotFound` means the
machine path is absent; every other metadata result keeps it authoritative. A
dangling symlink therefore does not hand the decision back to the environment,
and its later read failure is fatal rather than collapsed into no policy. The
precedence is visible rather than silent: `doctor` names the file in effect.

A missing file is no policy and is not an error, because most machines have
none; `site::load` returns an `Option` so a caller cannot confuse that with a
policy permitting everything. A file that exists and cannot be read or parsed
is **fatal, exit 2**. A policy that silently fails to load is worse than no
policy, because the unconstrained run that follows reports as compliance.
Unknown keys are rejected, which is also the whole of the "no providers, no
credentials in this file" rule — an `[[llm]]` or an `api_key` there is an
unknown key, so there is no separate rejection list to drift from the field
list. `SiteConfigError` is its own enum rather than variants on `ConfigError`,
so the error's type names which of the two files is at fault.

`max_concurrent_ceiling` lowers every enabled entry's `max_concurrent`: a
checkout may lower its concurrency but not raise it past what the site allows.
It applies to the effective value whether the repository wrote the field or
inherited the default, since skipping the defaulted ones would let a repository
raise itself by deleting a line. A ceiling of zero is rejected at site load,
because the clamp runs after `config::validate` and would otherwise rebuild the
no-permit hang that validation exists to prevent. A clamp is not an error;
`doctor` reports it, on the provider it changes. `refuse_markers` is parsed and
validated here — each entry must name one file — and is consumed by the marker
refusal.

The clamp is applied by the caller, after `config::load` returns, which is what
keeps `ConfigError` a statement about `drep.toml` alone: every one of its
messages numbers `[[llm]]` entries in that file's order, and a bare `#2` that
could mean either file is the ambiguity those messages exist to avoid.
`check::configured` is that caller — one named function rather than three steps
in the orchestrator, so a test can observe the ceiling reaching a config a real
run would use. The policy is read before the repository config, so a broken
policy cannot hide behind a broken `drep.toml`. Both paths are parameters
threaded from the entry point as one `cli::MachineFiles`, exactly as the auth
store already was, so no test reads real machine state and no caller can
transpose two same-typed positionals — a swap that silently leaves the fleet
policy unapplied while the run reports as compliance.

Every field declared by `SiteConfig` is site-only. `config::load` reads
`refuse_markers` and `max_concurrent_ceiling` off the raw tree and rejects
either in `drep.toml` with `ConfigError::SiteOnlyField`. Rejected rather than
ignored is the invariant: `Config` has no such fields and no
`deny_unknown_fields`, so serde would otherwise drop a key silently and a
developer would read their own config and believe a policy was active. A
repository can already lower an individual provider's `max_concurrent`, but a
silently ignored fleet ceiling is still a false claim of enforcement. An
exhaustive destructure beside `SITE_ONLY_FIELDS` makes a new site field fail to
compile until its repository-file treatment is decided.

### The marker refusal

`SiteConfig::refusal_among` returns the first configured marker present at any
repository containing bytes this run would send, and `cli/check/refusal.rs` is
the caller in the gate. Its ordering is the feature: the probe runs before the
credential store is opened, before any `api_key_command` subprocess, and before
`ProviderChain::new`, which for a `codex` entry spawns the CLI to read login
state. It also precedes every cache read, and cache construction itself is
side-effect-free, so `--cache-only` and `--push-gate` cannot serve a model's
verdict, create a cache directory or evict an entry for a repository whose
source was never allowed to reach one. `Source` has two arms and no arm holding
both a refusal and an analyzer, which makes "refused implies no chain"
structural rather than a convention two call sites keep.

An empty `refuse_markers` short-circuits before git is spawned, so a machine
that installed no marker policy gains neither the latency nor a new failure
mode. A machine that did installs a fail-closed one: a policy naming markers
outside a repository is `SiteConfigError::MarkerRootUnresolved`, because
"cannot be evaluated" must not become "evaluates to allowed". The marker probe
likewise treats only `NotFound` as absence; another metadata error is
`MarkerUnreadable`, not permission.

The repositories probed are those containing source the run would send, not the
process root alone: `files::expand_named` applies no confinement to `root`, so
`drep check <absolute path>` and a marked checkout nested inside an unmarked one
can otherwise review one repository's source while consulting another's policy.
Input resolution therefore runs before the probe — it reads local files and
contacts nothing, so the ordering above is untouched. Paths mode canonicalizes
each explicit target, reads from that same canonical path and records its target
directory; this makes the target repository decide when a source symlink
crosses the boundary in either direction. Diff modes record hunk parents
because a deleted path cannot be canonicalized. Each directory is resolved
through git and the marker checked once per distinct root; deciding from lexical
paths alone would reimplement git's discovery rules and reopen the symlink
bypass. Any marked repository in the set refuses the whole run, which is what
keeps `Source` two-armed.

The repository root comes from `diff::repository_root`, so the query goes
through the one place drep spawns git and inherits its
`GIT_DIR`/`GIT_WORK_TREE` scrubbing - a marker checked against the tree a hook's
environment named instead of the tree being checked is a policy bypass. The
marker has to be committed to be present in every checkout: git materialises
tracked content, so an untracked one is absent from a fresh clone and from a
linked worktree. Presence is `symlink_metadata`, not `metadata` and not
`is_file`: a directory, or a symlink whose target is gone, is still a name
someone deliberately placed, and either narrower reading is a way to disable
the policy while appearing to invoke it. Nothing opens the file.

`doctor` uses the parent directories of the source files it discovers, with the
process root only as the fallback diagnostic when there is no semantic payload.
It carries permitted, refused and unevaluable as three states. Only the first
may open the auth store, run `api_key_command` or probe Codex; the other two
report why setup was not attempted, matching the gate instead of spending a
credential to describe a run that cannot occur.

The refusal arrives as `FailureReason::SitePolicyRefused`, one entry per file
drep was asked about, which is what makes `gate`, the text failure block, the
JSON `unanalyzed` array and the clean-cycle reset guard all treat it correctly
with no second mechanism. `semantic::refused` claims no review round and leaves
`should_review_live` false, so a refused run is structurally unable to reach the
exit-3 push handshake. Deterministic tools still run and still gate;
`lint-docs` reads no config and is untouched.

## Distribution

`dist-workspace.toml` drives cargo-dist. Four targets are built on two
repository-scoped homelab runners: homelab-1 builds both Linux targets and owns
global plan, host and Homebrew publication work, while the arm64 Mac mini uses
the native macOS SDK to build both Apple targets. The generated
`.github/workflows/release.yml` is tag-only and creates the GitHub release and
Homebrew publication. crates.io remains a separate `cargo publish --locked`
operation because cargo-dist does not publish Rust crates. The arm64 Linux
runner mapping names homelab-1's x86_64 host explicitly; cargo-dist uses that host
fact to provision cargo-zigbuild and Zig instead of assuming native arm64.
`.github/build-setup.yml` installs pinned Zig 0.16.0 and cargo-zigbuild 0.23.4
for that matrix row before cargo-dist's generated dependency step. That avoids
the generated pip fallback, which homelab-1's PEP 668-managed Python rejects.
The same setup installs stable Rust plus the matrix-selected target on macOS
before cargo-dist is installed, so the Mac service never depends on an
interactive user's shell profile or a runner-global Cargo path.
Reqwest enables `native-tls-vendored` only for arm64 Linux, which compiles
OpenSSL for that target instead of requiring an arm64 OpenSSL sysroot on the
x86_64 host or adding the source build to native targets.

Cargo-dist's global jobs have two explicit homelab-1 host prerequisites that its
generated workflow assumes are present on a GitHub-hosted image: `gh` must be
on the service PATH, and Homebrew publication uses Linuxbrew's supported
`/home/linuxbrew/.linuxbrew` prefix. The hardened service keeps home directories
hidden with `ProtectHome=tmpfs` and bind-mounts only that prefix read-write;
private user homes remain unavailable. The service PATH also includes its
dedicated Cargo bin directory because global jobs download a cached `dist`
there without adding that directory to `GITHUB_PATH`.

`.github/workflows/rust.yml` runs format, clippy, a warning-denied rustdoc build of every item including private ones,
tests and the 1.88 MSRV check
in one homelab-1 allocation, plus the test suite on the native Mac mini. Both
stable toolchains include Clippy: the test suite runs a real Rust fixture to
verify compiler-grounded semantic suppression. Its jobs
accept pushes and same-repository pull requests but skip forked pull requests
before a LAN runner is selected. Both validation jobs disable rust-cache's
Cargo binary caching. The action's default save cleanup removes every binary
that existed when the job began, but these self-hosted runners keep pinned
publisher tools in that same Cargo bin directory. Registry, Git and target
caching remain enabled without allowing validation to delete host-owned tools.
After the Linux and macOS jobs pass a trusted push to `main` or a pull request from one of this repository's own
branches, `rust.yml` mutates only production code in that change's diff on the dedicated homelab-1 mutation runner;
forked pull requests are skipped, as they are for validation. A push diffs `github.event.before` against `github.sha`. A
pull request checks out its head commit rather than GitHub's merge commit and diffs it against its base SHA from their
merge base: cargo-mutants refuses a diff whose new side does not match the tree it mutates, and a two-dot diff against a
base branch that has moved on would include lines only the base changed. The job fetches full history so both ends of
either diff are present, and refuses an empty end, which git would read as `HEAD` and turn into an empty diff that
cargo-mutants passes. A new push to a pull request cancels that pull request's superseded run; every main push keeps its
own.
`.github/workflows/mutants.yml` owns the exhaustive sweep: it runs weekly or by explicit dispatch, refuses a
manual ref outside the default branch, and never triggers for a push or pull
request. Both mutation lanes pin `cargo-mutants` 27.1.0 and start from a clean
checkout, since it builds every mutant in a copy of the tree without `target/`.
`scripts/mutants-run.sh` remains the single definition of the verdict.

Developer offload through `scripts/mutants-remote.sh` mirrors each checkout
into its own directory under the role account's `~/.cache/drep-mutants/`, named
for the machine and the checkout's path, instead of the protected runner
checkout. The checkout lock makes that directory one run's at a time.
It defaults to `steve@192.168.68.73` and shares the host lock with
hosted mutation, so the two entrypoints cannot run concurrently. Mutation runs
on homelab-1. The local hook retains its explicit fallback when that host is
unreachable or `DREP_MUTANTS_REMOTE=0` is set. The ai-1 predecessors remain
fenced until migration acceptance. An attended rollback must drain and fence
the replacement before restoring predecessor routes; Legion remains retired.
The root-owned homelab-1 offload helper launches all commands and rsync as
`ci-drep-mutants` in the same bounded `ai-ci.slice` and sandbox as hosted jobs.
The role unit names the host lock, `/srv/ci/fleet/drep-mutants/home/host.lock`,
and the offloaded run inherits it from the session that took it; the account
home and all scratch/build output live on persistent `/srv`.
