# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- `ctx scip import <index.scip>` (opt-in) applies a SCIP index (scip-go,
  scip-python, scip-typescript, `rust-analyzer scip`, scip-clang) to the call
  graph. Calls are bound to the definition the compiler-backed indexer
  resolved, and calls that leave the repository are unbound. Answered edges get
  provenance `scip`: `ctx judge edges` skips them, and every re-index
  (`ctx index`, `--watch`, `ctx score`) re-applies them while the calling and
  target files are unchanged. `ctx scip status` counts call edges by resolver.
  The SCIP reader is built in: no new dependency and no index schema bump.
- `ctx rename <TARGET> <NEW_NAME> [--apply]` plans a Go function or method
  rename in one of three tiers. `apply`: every occurrence is known to refer to
  the target. `ask`: some are not, and are listed. `refuse`: the rename would
  break the build or an interface outside the project. Methods sharing an
  interface contract are renamed together. `--apply` writes only `apply`-tier
  plans; `ask` and `refuse` exit 1 and write nothing.

### Changed
- `ctx smart` and the MCP `smart_context` tool show a file that does not fit the
  token budget as an excerpt: the functions the task points at, with line
  ranges. Such files were left out before; `--whole-files` restores that.
- The default budget of `ctx smart` and `smart_context` is 12,000 tokens (was
  8,000). `ctx diff` and `ctx review` keep their defaults.
- `ctx smart` and the MCP `smart_context` tool rank the code under test first
  when the task names indexed test functions: the source file the test file is
  named after, then files reached through the tests' resolved calls, nearest
  first. Embeddings alone matched the tests and returned those. Tasks that name
  no test function are ranked as before.

### Security
- serde_json is updated for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
  RUSTSEC-2026-0659 (missing validation, a stack overflow on nested input, and
  a non-UTF-8 error message). Yanked serde and pin-project-lite releases are
  replaced in the lockfile.

## [0.5.0] - 2026-11-24

### Added
- `duckdb-prebuilt` Cargo feature: DuckDB analytics linked against a prebuilt
  `libduckdb` (`DUCKDB_DOWNLOAD_LIB=1` or `DUCKDB_LIB_DIR`) instead of
  compiling DuckDB from source, for development builds. The `duckdb` feature
  (the default) is unchanged and still bundles DuckDB.
- `ctx grep <PATTERN> [PATHS]...`: ripgrep-style text search (built on
  ripgrep's own `grep-searcher`/`grep-regex`/`ignore` crates) that tags every
  match with what the index knows about it: `def`, `ref` (with the resolved
  target and edge kind), `unresolved` (with the number of same-named
  candidates), `unlinked`, `stale`, or `unindexed`, plus the trait/interface
  `family` a target belongs to. No match is ever dropped: the set of matching
  lines is identical to `rg -n`, and `--no-annotate` prints exactly that. A
  summary line counts tags and lists the symbols the pattern resolved to.
  `--json` emits the matches, tags, and counts (`command: "grep"`). Supports
  `-F`, `-w`, `-S`, `--ignore-case`, `-g`, `-t`, `--hidden`, and
  `--max-results`; `-i` remains ctx's global `--ignore` and excludes files.
  Exits 0 with or without matches.
- `ctx judge edges` (opt-in): re-resolves ambiguous call edges with a decision
  model (TypeSafe Jev). For each call whose name matches in-repo functions, the
  model picks the real callee among the same-named candidates or `external`
  (standard library / dependency). Answers are cached in a new `judgments`
  table keyed by a hash of exactly what was sent, so re-indexing re-applies
  them without network calls (`--offline`). `[judge] edges = true` in
  `.ctx/config.toml` runs it after every `ctx index`. Against rust-analyzer on
  ctx's own 4 082 call edges, call-graph accuracy goes from 0.83 to 0.99 and
  links wrongly bound to in-repo functions from 390 to 7. The API key is read
  only from `JEV_API_KEY`.
- `[lsp.<language>] ready_timeout_ms`: how long cross-file resolution waits
  for a language server to finish loading (default 300 s).

### Changed
- BREAKING: `ctx hotspots` now ranks by churn × size by default
  (`--signal lines`); `--signal complexity` restores the old ranking. In a
  time-split backtest on 10 repositories (Rust, Python, TypeScript, Go, C,
  C++), size beat complexity at predicting which functions later got bug
  fixes in 10/10 repositories (mean ΔAUC +0.031, 95 % CI [+0.012, +0.046]),
  and churn × size beat churn × complexity in 9/10 (+0.017 [+0.006, +0.028]).
- BREAKING: `ctx smart --max-tokens` is now a hard limit on the complete rendered
  context, including tree and format wrappers. A top-ranked file larger than the
  budget is no longer included by default; `--include-oversized-top` restores
  the previous behavior. The MCP `smart_context` tool applies the same limit,
  and the global `--max-tokens` flag is now rejected with an error on commands that do
  not take a token budget instead of being ignored (#102).
- BREAKING: `ctx smart` now exits with operational-error code 2 (was 0 with empty output) when embeddings are missing, including a structured JSON error, and semantic commands reject mismatched provider/model/dimension corpora instead of ranking against incompatible vectors. `ctx embed --force` clears the complete stored corpus and stale vector cache before rebuilding for the requested provider; it also applies to watch-mode startup (#98, #106).
- Parsing uses tree-sitter 0.27 (was 0.26). Query-match captures are read
  through the new accessor; extraction output is unchanged.
- Platform directories come from dirs 7 (was 6); cache and config locations are unchanged.
- SQLite bindings: rusqlite 0.40 (bundled SQLite updated with it). No index format change.
- The MCP server (`mcp` feature) is built on rmcp 3. The advertised MCP
  protocol version (2025-11-25) and the eight tools are unchanged; library
  users who implement against `ctx::mcp` see rmcp 3 types.
- Cold `ctx index` no longer builds a new parser (and recompiles every
  language's queries) for each file in the parallel path; parsers are reused
  per worker. On the 2,000-file perf fixture a cold index drops from 38 s to
  11 s on a 2-core machine with identical symbols and edges (#96).
- `ctx score --against` enumerates duplicate candidates only for pairs with an
  endpoint in a changed file instead of building every candidate pair in the
  repository and filtering afterwards. `score_3_changed` on the perf fixture
  drops from 5.5 s to 1.2 s with identical output (#23).

### Fixed
- `ctx index` no longer panics on a Python docstring whose indentation contains
  a non-ASCII space such as U+00A0. The docstring dedent counted indentation in
  bytes and could slice inside a character, which aborted the whole index (for
  example on astral-sh/ruff). Indentation is now counted in characters; ASCII
  docstrings clean up exactly as before.
- Claude Code hooks now deliver their findings to the model. Claude Code
  only writes a PostToolUse hook's plain stdout to its debug log, so the
  `ctx check` report never reached the agent (measured in ctx-bench: 111
  PostToolUse runs, 0 delivered). The `post-tool-use.sh` template now emits
  violations as `hookSpecificOutput.additionalContext` JSON, which Claude
  Code shows next to the tool result, and prints nothing for a clean check.
  The report is `ctx check --format plain`, cut at whole lines below Claude
  Code's 10,000-character context limit with a count of the lines left out.
  In blocking mode (`CTX_GATE_BLOCKING=1`) `stop.sh` now puts the scorecard
  on stderr with the failure line, since an exit-2 Stop hook shows the model
  stderr only (before, it was told to fix "the scorecard above" without
  seeing it). The Claude Code reference wiring in the quality-gates docs now
  points at the generated hooks. Rerun `ctx harness init` to regenerate local
  hooks; the committed Claude plugin is regenerated.
- The Claude Code `stop.sh` hook no longer blocks a second time when the
  Stop payload has `stop_hook_active: true`. In blocking mode a gate the model
  could not clear made every Stop exit 2, so the session never ended; it now
  reports the still-failing gate on stderr and lets the session stop.
- Analytics engines opened in the same process (the MCP server, parallel
  tests) no longer share one temporary DuckDB copy of the index when the
  `sqlite` extension is not installed. The copy was named after the pid and the
  clock, which collided within the clock's resolution (microseconds on macOS),
  so DuckDB aborted with `FetchStringFromDict` or answered from another
  index. Each copy now lives in its own private, randomly named directory.
- `ctx sql` renders DECIMAL values as their exact text (`"0.5"`). With the
  DuckDB update the previous debug fallback would have printed the new
  decimal type's internals.
- C/C++: calls that name a function declared in a header and defined in one
  `.c`/`.cc` file are now bound to the definition during indexing (previously
  they stayed unresolved: 3 368 edges on jq, 446 on fmt). `ctx judge edges`
  no longer offers a header prototype next to its own definition, which split
  the model's confidence between two equivalent answers.
- Go files with an `import` were never stored: import edges used the file
  path as `edges.source_id`, violating its foreign key, and the failure was
  hidden behind an already-written content hash. Go imports now live in module
  metadata like every other language; Go methods include their receiver in
  their id and qualified name (`A.String` vs `B.String`), and Go symbols keep
  their source (duplicates, `ctx symbol`, embeddings).
- Symbols with the same name on the same line (C `typedef struct jv {..} jv;`,
  a struct and its typedef) no longer fail the whole file on `symbols.id`'s
  UNIQUE constraint (ids get a `#kind` suffix); edges from same-named symbols
  (two `impl`s defining `fmt`) are attributed by span. jq and fmt: 21 files
  that failed to store now index.
- JavaScript/TypeScript: `var f = function () {}`, `const f = function () {}`
  and property assignments (`res.send = function send() {}`,
  `exports.parse = () => ...`, `X.prototype.use = function () {}`) are now
  extracted. Express went from 123 to 228 symbols.
- Storing a file is now all-or-nothing (one SAVEPOINT): a failure part-way no
  longer leaves a "fresh" file record with partial data that later runs skip.
- Rust method-call syntax (`x.find(..)`) is no longer bound to a same-named
  free function. On ctx's own index this unbinds 154 links (92 of them
  checked against rust-analyzer, all wrong); `harness::doctor::find` goes
  from a fan-in of 141 to 24 (5 with `ctx judge edges`).
- LSP hybrid mode now waits for the server to finish loading before asking
  for definitions (`experimental/serverStatus` or `$/progress`). With
  rust-analyzer it previously resolved nothing; on ctx it now resolves 367
  edges.
- DuckDB-backed commands no longer download the `sqlite_scanner` extension
  from extensions.duckdb.org at runtime. If the extension is installed
  locally the index is attached directly; otherwise it is copied into a
  private read-only DuckDB file. `ctx sql`, `query`, `snapshot`, `smart`
  and `diff` now work offline and behind egress allowlists.
- MCP `get_callers`, `get_callees`, `find_references` and `get_definition`
  now answer for the definition that was asked about. They took the first row
  of a substring search, and the call-graph tools searched functions only, so
  `get_callers getValue` on a Go method answered for `TestContextSetGetValues`
  and `get_definition greet` also offered the struct `Greeter`. Exact name
  matches now win, methods are included, and several same-named definitions
  are listed (up to five) instead of silently picking one.
- MCP `get_callers` and `find_references` follow resolved edges (`target_id`),
  as `ctx callers` does, instead of every call with the same bare name, so
  edges bound by the resolver, the LSP or `ctx judge edges` are no longer
  mixed with calls to other same-named definitions. Unbound same-name calls
  are listed separately as possible callers. `get_callers` honours `depth`
  (default 3, max 5) and `get_callees` shows the definition each call
  resolved to.
- Hardened project path handling across discovery, context selection, MCP file
  tools, and harness/config writers: symlinks, special files, parent escapes,
  and absolute paths outside the project are rejected, while generated files
  and persistent `.ctx` state are replaced through collision-resistant
  project-local staging files.
- Fixed `ctx audit` reporting zero indexed symbols by using a dedicated all-symbol
  query with count consistency checks; recursive call and impact graphs now
  deduplicate edge/state expansion and clamp traversal depth, and search limits
  are bounded.
- Bounded repository discovery, index/MCP file reads, graph results, and MCP
  responses to prevent unbounded file and result allocations. MCP caller/callee
  depth is now applied instead of ignored. Markdown output now chooses
  content-safe fences and sanitizes repository-controlled path labels.
- Reused Solidity newline indexes during symbol and call-edge extraction to
  avoid rebuilding or rescanning the full source prefix for every location.
- Indexing now skips unresolved-edge scans for no-op serial and parallel
  refreshes even when legacy unresolved edges remain, while still resolving
  after file changes or deletions. The resolver also has the qualified-name
  lookup index identified by profiling of its hot path (#96).
- `ctx duplicates` now bounds candidate and result memory, adds `--limit`,
  and reports truncation in both human and JSON output (#104).
- Hardened self-update staging and writability probes with exclusive randomized
  temporary files, bounded release/archive/member reads, and bounded
  decompression. Snapshot backfill now uses a randomized private RAII tempdir
  for historical worktrees.
- Release checksum generation no longer includes `SHA256SUMS` in its own
  manifest, and release validation rejects self-referential entries (#103).
- `ctx score` now resolves its merge base once and uses that commit for every
  baseline input, avoiding inconsistent results when the target branch moved
  after a feature branch diverged (#99).
- Generated Claude Code and Codex Stop hooks now block only on architecture
  check violations by default; duplication remains visible for calibration,
  and `ctx harness init`/`doctor` warn before a customized blocking hook uses
  `new_duplication` (#105).
- Project embedding defaults are untrusted unless `--trust-project` is passed;
  this prevents a committed `.ctx/config.toml` from silently selecting a
  network-backed provider or routing `OLLAMA_API_KEY` to its host. Authenticated
  non-loopback Ollama endpoints now require HTTPS, while strict loopback HTTP
  remains supported.
- Local FastEmbed artifacts now use an absolute per-user ctx cache outside the
  checkout, so a tracked `.fastembed_cache` cannot substitute a model. Model
  initialization fails rather than falling back to a project-relative cache
  when no safe absolute cache directory is available.
- `ctx check` no longer reports `forbidden` dependency violations between crates
  that have no dependency relationship, which made `[[rules.forbidden]]`
  unusable in a Cargo workspace (#92). Three independent resolution defects
  produced the false edges:
  - `use crate::…` in a workspace member resolved against the repository root's
    `src/`, so every member importing from its own crate root was recorded as
    importing from the root package's `src/lib.rs`. `crate::` now resolves
    against the importing file's own crate root.
  - A candidate's `qualified_name` was matched as a bare substring of the call
    context, so `BTreeMap::new()` and `serde_json::Map::new()` both bound to a
    local `Map::new`. The match is now anchored at an identifier boundary.
  - Global name uniqueness was accepted as evidence for calls that carry a
    receiver or path qualifier (`out.push(v)`, `Type::from(x)`), and for bare
    calls whose only candidate is an `impl` method. For Rust callers,
    uniqueness now applies to bare calls resolving to a free function, to a
    module path naming the function's file (`doctor::find(..)`), and to a
    receiver call whose only same-named method is in the caller's own file.
    Go, Python and other languages keep the previous behavior, where
    `pkg.Func(..)` is the normal call to a free function.

  A bare call shadowed by a local closure binding can still resolve to an
  unrelated same-named free function; that case needs the Cargo dependency
  graph or closure-scope awareness and is not addressed here.

  Re-running `ctx index` on an existing index is not sufficient to clear
  previously stored false edges, because resolution only fills targets that are
  still unset. Delete `.ctx/codebase.sqlite` and reindex to pick up the fix.

### Security
- Dependency security updates (RustSec): rustls 0.23.46 and rustls-webpki
  0.103.16 (TLS secret exposure in `Debug`, ECH buffering, Brotli certificate
  decompression, ServerHello downgrade, distrusted intermediates),
  webpki-roots / webpki-root-certs 1.0.11 (distrusted emSign roots), tokio
  1.54.1 (`AsyncFd` I/O safety), zip 9 (symlink and SUID extraction
  advisories; ctx never calls `ZipArchive::extract`) for the Windows
  self-updater and for DuckDB's build, which moves to 1.10506.1 (engine
  v1.5.4 -> v1.5.6), and the yanked clipboard-win 5.4.1. The ring and rmcp
  advisory exceptions are removed: the locked versions are no longer
  affected. Both lockfiles (root and `perf/`) are updated.
- Dependency security updates (RustSec): rusqlite 0.41 with libsqlite3-sys
  0.39.1 (RUSTSEC-2026-0459, CVE-2026-119375 in the bundled SQLite, reachable
  by opening a database whose `-wal` file a less trusted party wrote; ctx's
  index lives in the repository's `.ctx/` directory) and rmcp 3.9.0 (RUSTSEC-2026-0462,
  unbounded response buffering in the Streamable HTTP clients; ctx uses only
  the stdio server transport, so it was not affected). Both lockfiles are
  updated.
- Dependency security update (RustSec): url 2.5.9 (RUSTSEC-2026-0592,
  unbounded recursion in `Url::origin()` on nested `blob:` URLs; ctx does not
  call `Url::origin()`, it is reached only through reqwest). Both lockfiles are
  updated.
- Dependency policy: a dated `cargo deny` exception for RUSTSEC-2026-0543
  (chrono unmaintained; no vulnerability, no patched version). chrono reaches
  ctx only through DuckDB's Arrow dependency and cannot be replaced from
  here; the exception is reassessed no later than 2027-03-31.

### Documentation
- Refreshed README measurements, token-budget wording, LSP guidance, and
  library version examples; governance now checks README version references
  against the manifest (#101).
- Synchronized the `docs/` pages with their documentation-site copies and
  checked both against the current CLI: hotspots' churn × size default,
  `ctx smart`'s hard rendered budget and exit 2 without compatible embeddings,
  the `check_violations>0` Stop-hook default, `ctx judge edges` (now on the
  site), `ctx sql` (now in `docs/commands/`), offline DuckDB analytics,
  `[lsp.<language>] ready_timeout_ms`, and the `mcp` feature requirement.
  Removed a nonexistent `ctx index --quiet` flag and stale version examples,
  rewrote the `docs/README.md` command reference to link per-command pages
  instead of copying outdated `--help` text, and edited prose for plain,
  direct wording.
- Added an offline operation guide: staging the fastembed model cache, and an
  optional staged `sqlite_scanner` extension (`CTX_DUCKDB_EXTENSION_DIRECTORY`)
  for a zero-copy index attach. `CTX_OFFLINE=1` suppresses the passive update
  check, and no-DuckDB builds fail clearly instead of returning empty
  analytics (#100).

## [0.4.0] - 2026-07-24

### Added
- `ctx lsp` command group for community-registry LSP management: `ctx lsp add
  <language>` installs a curated `[lsp.<language>]` entry into
  `.ctx/config.toml` after confirmation (`--yes`/`-y` for non-interactive use,
  `--server <NAME>` to override the recommended server), `ctx lsp list`
  shows configured servers (`--available` lists the registry), `ctx lsp
  update` refreshes entries carrying `source = "registry"` provenance with a
  per-key diff while preserving user-added keys (`timeout_ms`, `env`, ...),
  and `ctx lsp doctor` health-checks every configured server (PATH lookup,
  initialize handshake, capability diff; a malformed config file or invalid
  `[lsp.*]` blocks are reported as failures; exit 1 on failures). All four
  support the global `--json` flag.
- Pluggable LSP extraction backend: any stdio language server can be registered
  declaratively under `[lsp.<language>]` in `.ctx/config.toml`, with per-language
  backend selection (`tree-sitter` (default) / `lsp` / `hybrid`), lazy server
  startup, cross-file reference resolution via `textDocument/definition`, a
  `.ctx/lsp_status.json` run sidecar, and graceful fallback to tree-sitter —
  server failures never fail an indexing run.
- Rust indexing now records statically resolvable bare or module-qualified free functions passed as
  callback values (such as `spawn(worker::run_main)` and `.map(transform)`) as `uses` relationships
  without treating them as calls (#62). A reference resolves only when exactly one Rust free
  function matches; references that stay unresolved are discarded rather than kept as unverified
  evidence, because nothing in the syntax distinguishes a function value from a constant or unit
  variant in the same position.
- Added full Zig `.zig` indexing across symbols, calls, literal imports, architecture checks,
  watch mode, context selection, and normalized duplicate detection. `.zon` remains unparsed
  context content.
- Added full C and C++ indexing across conventional source/header extensions, dual-grammar
  `.h` classification, symbols, calls, includes, architecture checks, watch mode, context
  selection, source retrieval, and normalized duplicate detection.

### Fixed
- Made `ctx diff` and `ctx review` token-budget selection deterministic by ordering equally ranked
  files by repository-relative path before greedy packing (#60).
- Global `--count-only`, `--encoding`, and `--stats` now apply to `ctx smart` and `ctx diff`;
  counts cover only the files selected by the requested token budget, and summaries remain on stderr (#59).
- BREAKING: Caller lookup now reports only resolved `calls` edges to the selected symbol, while
  preserving conservative same-language unresolved evidence in a separate section instead of mixing
  in cross-language or same-name false positives (#61). The documented `callers` JSON array narrows
  in meaning: entries that previously appeared through bare name matching now surface under
  `unresolved_callers` or not at all, so consumers reading `callers` see fewer, higher-confidence
  entries than before.
- BREAKING: `ctx query callers` and `ctx query deps` now honor `--depth` with cycle-safe
  breadth-first traversal, shortest-distance identity deduplication, explicit JSON distances, and
  distance-grouped human output while keeping unresolved relationships as non-recursive evidence
  leaves (#58). `--depth` was previously parsed and discarded, so both commands returned direct
  relationships only. The documented default of 3 now takes effect: existing invocations that pass
  no flags return transitive results grouped under new `Distance N:` headings, where they
  previously returned direct relationships. Pass `--depth 1` to retain the old output.
- BREAKING: `ctx query impact --json` now reports indexed qualified names and source line ranges
  while keeping same-named symbols distinct by identity (#63). `line_start` and `line_end` were
  previously always `0` and `qualified_name` always `null`; both now carry real indexed values.
  Consumers that treated `0` as "no location" must read the value rather than the sentinel.
- BREAKING: `ctx index` now honors positional file patterns and paths (`ctx index src`,
  `ctx index src/**`), scoping the index exactly like `-p/--pattern` (AGE-13). Previously the
  positional arguments were accepted but silently ignored, so the whole repository was
  indexed at full cost. The indexing banner now echoes the effective scope
  (`Indexing codebase (scoped to: src)...`) and file discovery warns when include
  patterns match no files. `ctx index` now also refuses to update the index when an
  explicit scope matches nothing: a mistyped `-p` pattern previously exited 0 and silently
  emptied an existing index, and now exits non-zero leaving the index untouched. Scripts
  that relied on an empty scope succeeding must handle the new failure.
- Positional file, directory, and glob patterns now scope `ctx smart`, `ctx similar`, and `ctx diff`
  as advertised, including semantic seeds, graph expansion, and renamed or deleted diff paths (#57).
  A scope that matches no changed files reports an empty result and warns, rather than failing as an
  operational error.
- BREAKING: `ctx explain` now separates calls from other relationships for every language, not only
  Rust (#62). `Calls (N)` previously counted and listed every outgoing edge, so an import or a trait
  implementation was reported under a heading that said "Calls"; `extends`, `implements`, `imports`,
  and `uses` edges now appear under a new `Relationships (N)` section and `Calls (N)` counts calls
  alone. The documented `callers_count` JSON field narrows in the same way as `ctx query callers`
  (#61): it now counts only callers resolved by symbol identity, not bare name matches.
- BREAKING: The index schema version is now 3 (#62). No table changed, but the Rust parser emits
  `uses` edges an older index does not contain, and content hashing would otherwise let unchanged
  files keep a stale edge set indefinitely. Existing indexes report the usual schema mismatch and
  are rebuilt with `ctx index --force`.
- BREAKING: The public `Language` enum (re-exported in the crate prelude) is now
  `#[non_exhaustive]` so future language additions stay backward compatible for library
  consumers (#72). Code that uses `ctx` as a library and matches on `Language` exhaustively
  must add a wildcard arm. This is a Rust library-API change only: the CLI, its `--help`
  contract, and all JSON output are unchanged.

### Documentation
- Documented the pluggable LSP support: a `ctx lsp` command reference
  (`docs/commands/lsp.md`), an "Add a Language via LSP" guide covering manual
  `[lsp.<language>]` authoring, backend modes, fallback behavior, and
  troubleshooting (`docs/lsp-languages.md`), the full `[lsp.<language>]` key
  reference in `docs/configuration.md`, and the LSP path in
  `docs/language-support.md` — all mirrored to the documentation site.
- Updated verified cookbook guidance for snapshot backfill coverage, semantic context completeness,
  harness regeneration after binary upgrades, and unresolved map focus behavior (#64).
- Added symptom-first cookbook routing, per-recipe quick paths, canonical cross-cutting concepts,
  pinned worked-example provenance, and an authoring contract that preserves verified limitations.
- Added verified recipes for fork-safe ctx analysis and recovery from disputed findings,
  operational gate failures, and stale indexes without weakening policy.
- Expanded the downloadable ctx skill and `llms.txt` so agents can route directly from engineering
  symptoms to the complete cookbook workflow.
- Started Cookbook v2 with a source-verified unfamiliar-codebase orientation workflow that distinguishes ranked structural leads from real entry points and documents static-analysis uncertainty.
- Added a verified smallest-useful-context recipe that tests smart selection at multiple budgets, audits omitted consumers and contracts, and separates compact symbol investigation from complete implementation context.
- Added a reuse-discovery recipe that compares semantic, signature-like, and keyword retrieval, traces matching primitives into their composed workflow, and verifies ownership semantics from tests before recommending reuse.
- Added a blast-radius recipe that bounds graph traversal, verifies transitive relationships from source, supplements incomplete edges with exact contract search, and turns persisted, generated, public, and behavioral impact into a validation plan.
- Added an evidence-backed implementation recipe that baselines the owning boundary, tests the compiled interface, refreshes contracts and code intelligence after editing, audits context omissions, and interprets structural deltas before completion.
- Added a focused failing-test debugging recipe that reproduces the symptom, traces test dependencies into production code, compares neighboring behavior, and proves one causal correction with widening validation.
- Added a large-branch review recipe that inventories the complete change, separates review streams, routes attention with scoped metrics, rejects false graph expansion, and verifies policy intent against enforcement and CI wiring.
- Added an outcome-driven cookbook with a real ctx-on-ctx case study for capturing codebase-health snapshots in CI, normalizing longitudinal metrics, and investigating trends without treating high complexity or duplication as automatic defects.
- Added a delta-focused pull-request governance recipe that separates informational metrics, human-review signals, explicit blocking policy, and safe analysis of fork contributions.
- Added an architectural-drift recipe that combines reviewed dependency rules, pull-request scoping, longitudinal coupling signals, and policy-history interpretation.
- Added a chronic-hotspots recipe that combines current churn-complexity rankings, normalized historical evidence, change history, and ownership-focused investigation.
- Added an intentional-complexity recipe that separates fan-in from fan-out, tests responsibility coherence, and records why complex shared primitives, parsers, and dispatchers may remain intact.
- Added a duplication-trajectory recipe that distinguishes current, changed-file, and newly introduced pairs while normalizing history and requiring ownership analysis before reuse.
- Completed the first cookbook set with a release-health reporting workflow that combines immutable comparisons, provenance, normalized metrics, focused investigations, uncertainty, and owned actions.

### Internal
- Updated both Cargo lockfiles through Cargo tooling to move `h2` and `rustls`
  past their current security advisories.
- Refreshed the root and performance-harness dependency locks together, including
  the bundled SQLite runtime, so both independently locked Cargo packages resolve
  the same reviewed dependency set.
- Made the `breaking-change` policy gate reachable and enforced it by label.
  `check-contracts.py pr-policy` required a `breaking-change` label for removed CLI
  contracts, but no such label existed in the repository, so the requirement could
  never be satisfied. The `BREAKING:` changelog requirement now fires on the label
  itself rather than only on contract removal, since an exit-code or JSON-meaning
  change removes nothing yet still breaks. The matching version increase moved from
  the pull request to the release cut, where `governance/releasing.md` places it:
  acknowledged breaks accumulate under Unreleased, and `version.py` refuses to
  release them under an insufficient bump.
- Exempted `release-preparation` pull requests from that gate's "add a `- BREAKING:`
  entry" requirement. A release relocates already-acknowledged BREAKING entries from
  Unreleased into the dated section rather than introducing new ones, so it adds no new
  marker line; the release side stays enforced by `version.py`'s bump check. Without this,
  every release carrying accumulated breaks failed its own contract gate.
- Made CI report its checks on every pull request so branch protection can require them. The
  workflow-level `paths-ignore` meant a docs-only pull request never ran CI, and a check that never
  runs never reports -- so any required check would have stayed pending forever and blocked the
  merge. Docs-only runs now skip the expensive jobs individually via a `changes` filter, which
  reports a skipped status that branch protection accepts.
- Added an internal LSP registry client (`lsp_registry`) and a format-preserving
  `.ctx/config.toml` writer (`config_edit`) as groundwork for the future `ctx lsp`
  commands. Internal only: no CLI surface, config contract, or documented behavior
  changes yet.
- Made the local CI and canonical plugin lockstep checks honor Cargo's configured target directory while validating the standalone downloadable ctx skill against its harness template.
- Constrained fastembed to the last ONNX Runtime dependency line that still publishes Intel macOS
  binaries, and told Dependabot to leave it alone. The exact pin was there to hold ort-sys at
  2.0.0-rc.10, but a grouped dependency update rewrote the pin itself to fastembed 5.17.3, pulling
  ort-sys 2.0.0-rc.12 and breaking two release targets: no prebuilt ONNX Runtime exists for
  x86_64-apple-darwin, and the Linux prebuilt needs glibc >= 2.38 symbols the pinned ubuntu-22.04
  builder cannot link. `--no-default-features` does not avoid this, because fastembed is a required
  dependency.
- Supplied the Debian source stanza required for release-package dependency discovery.

## [0.3.5] - 2026-07-13

### Added
- Homebrew, Scoop, and AUR package definitions, plus Debian and RPM artifacts in the release workflow with native-package validation and upgrade guidance (#38)
- Canonical Claude Code and Codex plugin trees that are regenerated and checked against the harness templates, then shipped as versioned release ZIPs (#40)
- Pull-request analysis workflows that install a checksum-verified ctx binary, run repository checks in an unprivileged workflow, and publish a single updatable report comment from the trusted default branch (#39)

### Changed
- Standardized release archive construction, checksums, metadata generation, and package-manager-safe self-update behavior so package-owned installations defer upgrades to their package manager (#38)
- Updated GitHub Actions JavaScript runtimes to Node 24 (#39)

### Fixed
- Removed unusable `-f` aliases from `--file` filters that collided with the global `-f`/`--format` option and caused affected command help to abort (#41)
- Restored Intel macOS release builds by pinning the last compatible fastembed/ONNX Runtime dependency line

### Security
- Refreshed compatible locked dependencies to remediate actionable RustSec advisories and documented narrowly scoped, time-bounded transitive exceptions (#41)

### Documentation
- Expanded installation, package upgrade, project configuration, and canonical plugin setup guidance (#38, #40)

### Internal
- Added deterministic versioning, release governance, compatibility checks, supply-chain policy, and artifact provenance guardrails (#41)

## [0.3.4] - 2026-07-12

### Added
- Codex harness support: `ctx harness init --target codex` installs trusted project hooks under `.codex/`, prints durable `AGENTS.md` guidance, and supports the same session map, post-edit architecture checks, and opt-in blocking stop-time quality gate as the Claude integration (#36)
- Distributable Codex plugin scaffolding via `ctx harness init --target codex --mode plugin`, including lifecycle hooks, the ctx skill, local marketplace metadata, optional MCP wiring, release packaging, JSON output, doctor diagnostics, and integration documentation (#36)

### Fixed
- Removed a generated ctx index accidentally committed beneath the documentation site and ignored nested `.ctx` directories (#34)

### Documentation
- Refreshed the whole-repository token estimate after the recent feature and documentation growth (#35)

## [0.3.3] - 2026-07-11

### Added
- Ollama embedding provider: `--provider ollama` on `ctx embed`/`semantic`/`smart`/`similar` (and the MCP `smart_context` tool) talks to a local or remote Ollama server via `/api/embed` -- host from `OLLAMA_HOST` (default `http://localhost:11434`, bare `host:port` normalized), model from `OLLAMA_EMBED_MODEL` (default `nomic-embed-text`), optional `OLLAMA_API_KEY` bearer for remote hosts -- with the embedding dimension probed from the model rather than hardcoded. Provider selection is unified behind a single `--provider <local|openai|ollama>` flag and factory (the old `--openai` stays as a deprecated alias), and a provider/dimension mismatch against the existing index is detected and warned. Fully offline and free (#28)
- Project configuration `.ctx/config.toml`: an optional, committed file that sets per-project defaults under `[embedding]` (`provider`, `model`, `host`); resolution is always CLI flag > environment variable > this file > built-in default, so it never overrides an explicit request. `.ctx/` stays git-ignored while `config.toml` is kept tracked so the default is shared with the team (#28)

### Changed
- `ctx index` and `ctx embed` now run in parallel by default; pass `--serial` for single-threaded execution. `ctx embed` parallelizes embedding computation across rayon threads (chunked provider calls, preserving order and the provider's retry/backoff) while storing serially. The `-j`/`--parallel` flag on `ctx index` is now a no-op (kept for backward compatibility) (#31)
- `ctx smart` file ranking: a lexical path boost promotes candidates whose path contains the task's own tokens (surfacing on-topic files the embedding ranked low, e.g. `embeddings/openai.rs` for "...openai"), and the single most-relevant file is always included even when it alone exceeds the `--max-tokens` budget rather than being dropped in favour of smaller, less-relevant files. Selection stays deterministic (#25)

### Fixed
- Solidity modifier invocations (`function f() onlyOwner`) now emit `calls` edges, so `ctx query callers`/`impact` and `v1.edges` can answer access-control questions; also covers constructor base-contract invocations (#29)
- Solidity qualified library calls `Lib.fn()` now resolve to the library function instead of remaining unresolved in the call graph (#32)
- `ctx duplicates` no longer silently skips Solidity: functions are tokenized via the solang-parser lexer (identifiers -> ID, string/hex/address/number literals -> LIT, keywords/punctuation verbatim) and participate in MinHash near-duplicate detection, matching the normalization used for tree-sitter languages (#30)
- MCP `smart_context` failed to compile under `--all-features` because a `.ctx/config.toml` variable shadowed the `SmartConfig`; renamed so the `mcp`/`--all-features` build works (#25)

## [0.3.2] - 2026-07-11

### Added
- `ctx snapshot`: per-commit Parquet metric snapshots for longitudinal quality analysis -- exports HEAD's per-symbol metrics, per-file metrics (complexity, churn within `--churn-window`, default "90 days ago", and rule violations), near-duplicate pairs, and capture metadata as one partition `.ctx/snapshots/sha=<sha>/{symbols,files,dup_pairs,meta}.parquet`, every row denormalized with `commit_sha`/`committed_at` so partitions union with a single `read_parquet` glob; partitions are staged and atomically renamed into place, existing partitions are skipped unless `--force`, a dirty working tree warns on stderr, and `--json` emits a `snapshot.capture` envelope. `ctx snapshot backfill --since <REF> [--every N]` walks the first-parent range `REF..HEAD` (REF inclusive) oldest-first through temporary git worktrees to build the history -- newest commit always sampled, per-commit failures logged to stderr and skipped, `--json` emits `snapshot.backfill`. Requires the `duckdb` feature (exit 2 otherwise); see `docs/commands/snapshot.md`
- `ctx sql --snapshots[=DIR]` (default `.ctx/snapshots`): materializes the snapshot partitions as `snap.files`, `snap.symbols`, `snap.dup_pairs`, and `snap.meta` tables (loaded before the sandbox hardening, so the query connection stays read-only) for trend queries across commits; the `snap.*` column reference and canned duplication/violation/hotspot-mass trend queries are in the SQL schema reference (`ctx sql --schema`)
- Gate-evaluation logging via `CTX_GATE_LOG`: when set, `ctx score` appends one JSONL record per gate evaluation to a local log (`1`/`true` = `.ctx/gate-log.jsonl` under the repo root, any other value = custom path, unset/empty/`0` = off) with `schema_version`, `ts`, `ctx_version`, `source`, `against`, `fail_on`, the seven scorecard `metrics`, `failed_conditions`, `outcome` (`pass`/`fail`), `blocking`, and `session_id`; best-effort (IO failures warn on stderr) and never changes the command's exit code. Opt-in and local-only -- ctx ships no telemetry
- Opt-in blocking quality gate in the Claude Code Stop hook: `CTX_GATE_BLOCKING=1` makes the generated `stop.sh` exit 2 (Claude Code's blocking-stop mechanism, so the session keeps working until the failed conditions are addressed) when `ctx score --fail-on` gates fail; the default stays non-blocking, and operational errors (compat mismatch, score errors) always fail open with a stderr note
- Study scripts for longitudinal gate experiments: `scripts/rework-rate.sh` (fraction of each commit's added lines modified or deleted again within a window, via `git blame` survival at the window boundary) and `scripts/revert-rate.sh` (revert and fix-commit rates per 100 first-parent commits), plus a versioned benchmark run-record schema (`docs/benchmark/run-record.schema.json`, JSON Schema draft 2020-12, documented in `docs/benchmark/run-record.md`) for recording agent benchmark runs as JSONL
- Operational performance harness (`perf/`, a non-published companion crate): spawns a prebuilt `ctx` binary against deterministic synthetic fixtures and enforces latency budgets on the hook-path commands (incremental index 300 ms, score 2 s, check 1 s, map 500 ms, sql 500 ms on a 2,000-file fixture; cold index of a ~150k-LOC fixture 60 s; 300 MB RSS ceiling) plus a 1.20x regression gate against committed per-runner-class baselines (`perf/baselines/`; `CTX_PERF_BUDGET_SCALE` relaxes budgets to 1.5x in CI), with criterion microbenches for library hot paths; wired into CI as an advisory `perf` job and a new `[profile.perf]` build profile
- Snapshot CI workflow (`.github/workflows/snapshot.yml`): every push to `main` captures a `ctx snapshot` partition and appends it to the `ctx-snapshots` orphan data branch (serialized via a concurrency group, idempotent per sha), keeping the metric history out of the main branch while staying queryable with `ctx sql --snapshots`
- Deterministic seeded fixture generator (`ctx::fixture`, `#[doc(hidden)]`): fully parameterized synthetic repos (`FixtureSpec { seed, files, avg_loc, modules, fan_in_skew, history_commits }`) shared by the perf harness and reusable by external benchmark suites; any change to the generated bytes bumps `FIXTURE_FORMAT_VERSION`, invalidating committed perf baselines automatically

- Run-record schema v1: additive optional fields for the ctx-bench pilot runner -- `agent` (session id, cost, tokens, turns), `acceptance` (the ctx-independent functional endpoint), `normalization` (changed-line denominators), plus `study_id`, `task_seed`, `generator_version`, `scorer_ctx_version`, `retry_attempt`, and `metrics.gate_blocks`/`gate_block_recovered`
- First committed `perf/baselines/ubuntu-latest.json` (captured from CI run 29126075011); the perf job's regression gate is now active against it

### Changed
- The `stop.sh` harness template was revised for `CTX_GATE_BLOCKING` and the gate log; re-run `ctx harness init` after updating ctx to regenerate the hook scripts (`ctx harness doctor`'s `templates_stale` check reports when this is due)

### Fixed
- Exact-name symbol lookup silently failed on snake_case names (underscores were treated as `LIKE` wildcards); `ctx query find`/`explain` now escape the pattern
- `ctx smart` is deterministic and semantic-first: stable ordering for equal-relevance results and semantic ranking applied before structural fallbacks

## [0.3.1] - 2026-07-10

### Changed
- `ctx harness init` (local mode) now **automatically wires the hooks into `.claude/settings.json`** instead of only printing a snippet for you to paste. The merge is additive and idempotent: a missing settings file is created; an existing one is deep-merged (`permissions.allow`/`deny` are unioned with de-duplication, and a ctx hook group is appended to each `SessionStart`/`PostToolUse`/`Stop` event only when none already references `.claude/hooks/ctx/`), leaving unrelated keys untouched and re-running `init` a no-op. A settings file that is present but not valid JSON is never modified -- ctx falls back to printing the snippet with a warning. `--json` output gains a `settings_action` field (`created`/`merged`/`already_wired`/`skipped_invalid`)

### Internal
- Parser refactors with no behavior change: extracted a `push_symbol` helper in the Solidity parser and symbol-construction/import helpers in the Go and TypeScript parsers, reducing per-function fan-out complexity in the hottest parser functions

## [0.3.0] - 2026-07-10

### Added
- `ctx self-update [--version X.Y.Z]`: update the binary from GitHub releases -- picks the artifact for the current platform (mirroring the release build matrix), verifies its sha256 against the release's aggregated `SHA256SUMS` file (mismatch aborts with exit 2, binary untouched), and atomically replaces the running executable (on Windows the previous binary is renamed aside as `ctx.exe.old` and cleaned up on the next run); `--version` pins an exact release (downgrades allowed), unwritable install locations are refused with guidance before any network work, and `--json` emits a `self_update` envelope (`old_version`, `new_version`, `outcome`)
- Passive update notice: interactive invocations check GitHub for a newer release at most once per 24h (timestamp cache under the user cache dir, 1-second timeout, silent failure) and print a single stderr line pointing at `ctx self-update`. **ctx never updates itself automatically** -- the check only prints a notice. It is skipped entirely (no network call) with `CTX_NO_UPDATE_CHECK=1`, when stderr is not a terminal, in `--json` mode, and inside Claude Code hooks/sessions (`CLAUDECODE`, `CLAUDE_PROJECT_DIR`, `CLAUDE_PLUGIN_ROOT`)
- `ctx --version --check`: explicit release comparison on stdout (always allowed -- exempt from the suppression rules and the 24h cache; exits 0 whether or not an update exists; `--json` emits a `version.check` envelope). Plain `ctx --version` / `-V` output is byte-identical to before
- Release workflow: releases now attach an aggregated `SHA256SUMS` file over all artifacts (consumed by `ctx self-update`; per-artifact `.sha256` files remain) and a `ctx-claude-plugin-<version>.zip` plugin scaffold; a new lockstep gate (`scripts/release-plugin-check.sh`) fails the release when the generated `plugin.json` version does not match the tag. The plugin updates through Claude Code via `/plugin update ctx`; sha-pin the marketplace entry for frozen installs
- `ctx harness init|compat|doctor`: package ctx as a Claude Code integration -- `init` scaffolds version-guarded hook scripts (`SessionStart` codebase map, `PostToolUse` architecture check, `Stop` quality scorecard), a commented starter `.ctx/rules.toml`, and prints the `.claude/settings.json` snippet (allow `Bash(ctx *)`, deny self-update and policy-file edits) plus a `CLAUDE.md` guidance block; `--mode plugin` generates a full Claude Code plugin (`.claude-plugin/plugin.json` with the crate version, `hooks/`, `skills/ctx/SKILL.md`, `marketplace.json`, permissions `settings.json`, and `.mcp.json` when the binary has the `mcp` feature). All files come from templates embedded in the binary and carry a `generated by ctx` header plus checksum (JSON files are tracked in the new `.ctx/harness.lock` manifest); re-running `init` regenerates unmodified files in place but never overwrites user-modified or foreign files without `--force`, and `.ctx/rules.toml` is never overwritten at all. `compat --require <SEMVER>` is the fail-open version guard baked into every generated hook (one stderr line + exit 3 on mismatch); `doctor` diagnoses the integration (binary/template versions, index existence/schema/freshness, rules validity, hook wiring and checksums, MCP availability) and exits 1 on problems. `init` and `doctor` support the global `--json` envelope (`harness.init`, `harness.doctor`; see `docs/json-output.md`)
- `ctx score`: quality scorecard for the changes between a git reference and the working tree -- reports `complexity_delta` and `fan_out_delta` (baseline parsed in memory at the reference with the same parser; fan-in approximated as same-file callers on both sides), `new_duplication` (near-duplicate pairs at Jaccard >= 0.85 / >= 50 tokens with at least one endpoint in a changed file that did not exist at the baseline), `check_violations` (via the `ctx check` engine, scoped to the same reference; 0 with a note when `.ctx/rules.toml` is missing), `symbols_added` / `symbols_removed`, and `files_changed`; `--against <REF>` (default `HEAD` scores uncommitted changes, use `main`/`master` to score a branch or PR), `--fail-on "metric OP value,..."` CI gates (`>=`, `<=`, `>`, `<`) that exit 1 when any condition is met, and the global `--json` envelope with flat `metrics` plus a `per_file` breakdown; refreshes the index incrementally before scoring
- `ctx map`: token-budgeted repository map for priming AI assistants (e.g. from SessionStart hooks). Ranks symbols with PageRank over the resolved symbol graph (calls, imports, extends, implements), spends ~10% of the budget on a compact project tree, and emits symbols grouped by file until the budget (tokens estimated as `ceil(chars / 4)`) is exhausted. Supports `--budget`, `--focus <path-glob|symbol>` (10x rank boost for the focused symbols and their direct neighbors), and `--format text|markdown|json` (the global `--json` flag forces JSON); output is byte-identical for identical index state. Ranks are cached in a new `symbol_rank` table that is invalidated on reindex and recomputed lazily, so existing indexes self-heal without a rebuild
- `ctx similar <description>`: find existing functions/methods similar to a natural-language description before writing a new one; reports similarity score, fan-in, and a one-line doc per hit, supports `--keyword` (FTS5 fallback that needs no embeddings), `--openai`, and `--json`, and exits with code 2 when embeddings are missing
- `ctx hotspots`: rank files (or symbols with `--by symbol`) by combined git churn and code complexity (`score = normalized_churn * normalized_complexity`), with `--since`, `--limit`, `--min-churn`, and `--against REF` filters and `--json` output including each file's top 3 most complex symbols; see `docs/json-output.md`
- `ctx check`: architecture rules engine driven by `.ctx/rules.toml` -- declare layers as glob patterns over indexed files, then enforce `forbidden` layer dependencies, `allowed_dependents` whitelists, `limit` metric thresholds (fan-in / fan-out / complexity / file symbols), and `no_new_dependents` frozen paths; supports `--against REF` to scope violations to changed files, `--list` to inspect parsed rules, and `--json`; exits 1 when violations are found (see `ctx check --help` for a full example)
- Global `--json` flag: `search`, `semantic`, `query find/callers/deps/graph/impact/stats/files`, and `explain` emit a single machine-readable JSON document wrapped in a stable envelope (`ctx_version`, `command`, `generated_at`, `data`); see `docs/json-output.md`
- Index schema versioning via SQLite `PRAGMA user_version`; opening an index built with an incompatible schema now fails with a clear "run `ctx index --force`" message
- Shared complexity metrics (fan-in / fan-out / complexity) available directly from the SQLite index, mirroring the DuckDB formula
- `ctx index --force` now also removes stale SQLite `-wal`/`-shm` sidecar files
- MinHash structural fingerprints: `ctx index` now fingerprints every function/method (normalized token shingles: identifiers -> `ID`, string/number literals -> `LIT`, comments dropped) into the new `symbol_fingerprints` table, incrementally per changed file
- `ctx duplicates --against <REF>` limits results to pairs where at least one function is in a file changed relative to a git reference
- `ctx duplicates --fail-on-found` exits with code 1 when any near-duplicate pair is reported (default remains informational, exit 0)
- `ctx duplicates` supports the global `--json` envelope (`data.pairs` with SymbolRefs, similarity, token counts, plus `skipped_languages`)
- Library API documentation: crate-level rustdoc with integration examples, module docs, and a "Using ctx as a Library" README section
- docs.rs builds with all features enabled

### Changed
- Repository moved to [agentis-tools/ctx](https://github.com/agentis-tools/ctx); documentation now lives at [docs.agentis.tools](https://docs.agentis.tools) (the old saldestechnology.github.io Pages URL no longer works, GitHub repo URLs redirect)
- Exit code 3 is now reserved exclusively for `ctx harness compat` (version requirement not met); all other commands keep the 0 = clean / 1 = findings / 2 = error convention
- **Breaking:** exit codes now follow a three-way convention: 0 = clean, 1 = findings, 2 = operational error (errors previously exited with code 1)
- **Breaking:** `search --output json` and `semantic --output json` now emit the new envelope instead of the old ad-hoc JSON arrays; `query graph --output json` is an alias for `--json` (`complexity`/`graph`/`audit` keep their legacy shapes for now)
- **Breaking:** `ctx duplicates` is now a MinHash-based structural near-duplicate detector. The old line-based `--similarity <PERCENT>`, `--min-lines <N>`, and `--output` flags are removed. The new `--threshold <F>` (default 0.85) is a Jaccard similarity from 0.0 to 1.0 over normalized 5-token shingles -- 0.85 means 85% of shingles are shared, not that 85% of lines match -- and `--min-tokens <N>` (default 50) filters short functions. Renamed variables and changed literals no longer hide duplicates; idiomatic boilerplate may appear (raise `--min-tokens` to filter it). Solidity functions are skipped (no tree-sitter grammar). Existing indexes lack fingerprints and must be rebuilt: run `ctx index --force` (index schema is now v2)

### Fixed
- `mcp` feature failed to compile the binary (`use crate::mcp` resolved against the binary crate instead of the library); CI now builds `--all-features` on Linux to prevent regressions
- Stack overflow in the compiled binary on Windows (`~1 MiB` default thread stack) under normal parsing/graph-walking call depth; `main()` and rayon's global pool now run with an explicit 16 MiB stack
- CI's `test` job matrix silently collapsed to a single `windows-latest --no-default-features` job instead of the intended 3 (ubuntu `--all-features`, macos default, windows `--no-default-features`), because the redundant, unused `rust: [stable]` matrix axis caused later `include` entries to overwrite earlier ones; `ubuntu-latest`/`macos-latest` had never actually run in CI
- Added `.gitattributes` (`* text=auto eol=lf`); without it, Windows checkouts (git `core.autocrlf=true` by default) rewrote `include_str!`'d harness templates from LF to CRLF, breaking `ctx harness init`'s generated file content on Windows

## [0.2.1] - 2026-06-17

### Added
- Token count estimate in `--stats` output: `Generated context: N files, X KB, ~Yk tokens in Zms`
- Token count shown automatically by `ctx smart` and `ctx diff`/`ctx review` after context generation

### Changed
- Published on crates.io as `agentis-ctx` (the `ctx` name is taken); the installed binary is still `ctx`

## [0.2.0] - 2026-06-06

### Added
- **Code Intelligence Foundation** -- SQLite-based symbol database with FTS5 full-text search
- **Multi-language Parsing** -- Rust, TypeScript, JavaScript, Python, Go, Solidity, YAML via Tree-sitter
- **Symbol Extraction** -- Functions, structs, enums, traits, classes, interfaces, contracts, and more
- **Relationship Tracking** -- Call graphs, inheritance, implementations, and import edges
- **Semantic Search** -- Embedding-based search via local fastembed (`all-MiniLM-L6-v2`) or OpenAI (`text-embedding-3-small`)
- **Vector Search** -- Fast similarity search powered by sqlite-vec
- **Call Graph Analysis** -- Query callers, callees, and visualize dependency graphs
- **Impact Analysis** -- See what would be affected by changing a symbol
- **Smart Context Selection** -- AI-powered file relevance scoring based on task descriptions
- **Diff-Aware Context** -- Generate context focused on git changes with dependency expansion
- **PR Review Context** -- GitHub CLI integration for pull request analysis
- **Code Quality Audit** -- Automated complexity, duplication, coverage, and modularity analysis
- **Duplicate Detection** -- Find similar or identical code blocks across the codebase
- **Complexity Analysis** -- Fan-out/fan-in analysis with configurable thresholds
- **Interactive Shell** -- REPL powered by rustyline for live codebase exploration
- **MCP Server Mode** -- Model Context Protocol integration for Claude Desktop
- **Parallel Indexing** -- Multi-core build support via rayon (~1.7x speedup)
- **File Watching** -- Automatic reindexing on file changes (notify)
- **Source Compression** -- Gzip-compressed source storage in SQLite (~70% reduction)
- **Incremental Updates** -- Only reindex changed files on subsequent runs
- **ASCII Project Tree** -- Visual file structure in context output
- **Streaming Output** -- Real-time context generation, pipeable to clipboard
- **Token Counting** -- tiktoken-rs integration for LLM context window management
- **Multiple Output Formats** -- XML (default), Markdown, JSON, and plain text
- **Built-in Ignore System** -- 170+ patterns plus `.gitignore` and `.contextignore` support
- **Pre-commit Hooks** -- Incremental audit integration for quality gates
- **Comprehensive Documentation** -- Per-command docs and integration guides

### Changed
- Restructured project from single-file CLI to modular library + binary architecture
- README rewritten with full feature overview and quick-start guide

## [0.1.0] - 2025-01-25

### Added
- Initial release
- XML, Markdown, and plain text output formats
- Glob pattern support for file selection
- `.gitignore` integration (enabled by default)
- `.contextignore` support for project-specific ignores
- Built-in ignore patterns for 170+ common non-source files
- ASCII project tree visualization
- File size display option (`--show-sizes`)
- Binary file detection and exclusion

[Unreleased]: https://github.com/agentis-tools/ctx/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/agentis-tools/ctx/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/agentis-tools/ctx/compare/v0.3.5...v0.4.0
[0.3.5]: https://github.com/agentis-tools/ctx/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/agentis-tools/ctx/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/agentis-tools/ctx/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/agentis-tools/ctx/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/agentis-tools/ctx/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/agentis-tools/ctx/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/agentis-tools/ctx/releases/tag/v0.2.1
