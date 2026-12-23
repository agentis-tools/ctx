---
id: json-output
title: JSON Output
sidebar_position: 8
---

# JSON output

Pass the global `--json` flag to a supported command to get one JSON document on stdout, for scripts and tools.

```bash
ctx query find parse --json | jq '.data.symbols[].file'
```

## Contract

### stdout and stderr

- In JSON mode, stdout contains exactly one JSON document and nothing else.
- Diagnostics (progress messages, warnings, hints) go to stderr.
- No results is not an error: the command still emits a full envelope with empty arrays.

### Exit codes

ctx commands use three exit codes, like `grep` and most linters:

| Code | Meaning |
|------|---------|
| 0    | Success, nothing to report |
| 1    | Command ran successfully but produced findings (used by quality commands) |
| 2    | Operational error (bad arguments, missing index, git failure, IO error, ...) |
| 3    | Version requirement not met (`ctx harness compat` only) |

Versions before 0.3.0 exited 1 on operational errors. Exit code 1 now means that the command ran and found issues. The exception is `ctx diff` and `ctx review`, which exit 1 when the directory is not a git repository or the revision is invalid, and exit 2 when there are no changes.

### The envelope

Every JSON document has this top-level shape:

```json
{
  "ctx_version": "0.4.0",
  "command": "query.find",
  "generated_at": "2026-07-09T13:30:46.623878Z",
  "data": { }
}
```

| Field | Description |
|-------|-------------|
| `ctx_version` | Version of the ctx binary that produced the output |
| `command` | Dotted command identifier (e.g. `search`, `query.callers`) |
| `generated_at` | RFC3339 UTC timestamp |
| `data` | Command-specific payload (documented below) |

All field names are `snake_case`.

### SymbolRef

A symbol in a payload is always a SymbolRef object, never a bare string:

```json
{
  "name": "parse_file",
  "qualified_name": "Indexer::parse_file",
  "kind": "function",
  "file": "src/index/mod.rs",
  "line_start": 120,
  "line_end": 158
}
```

`qualified_name` is `null` when unknown. Some commands add fields next to or inside a SymbolRef (for example `visibility` in `query.find`). Added fields are backward compatible; removed or renamed fields are not.

`query.graph` nodes come from a graph traversal that carries no source
locations, so their SymbolRefs have `line_start`/`line_end` of `0` and
`qualified_name` of `null`. `query.impact` nodes include the indexed qualified
name and source range; legacy or malformed indexes can still report `0` for a
missing bound.

## Commands

### `search`

`ctx search <QUERY> --json` (also `--output json`)

```json
{
  "query": "parse",
  "limit": 20,
  "results": [
    {
      "symbol": { "name": "parse_file", "qualified_name": null, "kind": "function", "file": "src/index/mod.rs", "line_start": 120, "line_end": 158 },
      "score": 1.0,
      "match_type": "exact",
      "signature": "fn parse_file(&mut self, path: &Path) -> Result<()>",
      "brief": "Parse a single file into symbols and edges."
    }
  ]
}
```

`match_type` is `"exact"`, `"semantic"`, or `"name"`. `score` is a relevance value in `0.0..=1.0`.

### `grep`

`ctx grep <PATTERN> [PATHS]... --json`

```json
{
  "pattern": "close",
  "index": "present",
  "tag_vocabulary_version": 1,
  "files_searched": 3,
  "files_matched": 3,
  "truncated": false,
  "by_tag": { "def": 2, "unresolved": 1, "unlinked": 2, "unindexed": 1 },
  "targets": [
    { "target": "Conn::close", "matches": 1 },
    { "target": "File::close", "matches": 1 }
  ],
  "matches": [
    {
      "file": "src/conn.rs",
      "line": 8,
      "text": "    fn close(&self) {}",
      "submatches": [{ "start": 7, "end": 12 }],
      "tags": [
        {
          "tag": "def",
          "identifier": "close",
          "target": { "name": "close", "qualified_name": "Conn::close", "kind": "method", "file": "src/conn.rs", "line_start": 8, "line_end": 8 },
          "family": "Closeable"
        }
      ]
    },
    {
      "file": "src/conn.rs",
      "line": 16,
      "text": "    conn.close();",
      "submatches": [{ "start": 9, "end": 14 }],
      "tags": [
        { "tag": "unresolved", "identifier": "close", "edge_kind": "calls", "candidates": 2 }
      ]
    },
    {
      "file": "NOTES.md",
      "line": 1,
      "text": "Remember to close everything.",
      "submatches": [{ "start": 12, "end": 17 }],
      "tags": [{ "tag": "unindexed" }]
    }
  ]
}
```

`index` is `"present"`, `"missing"` (no index: every match is `unindexed`), or `"disabled"` (`--no-annotate`: `tags` is always empty). `tag` is one of `def`, `ref`, `unresolved`, `unlinked`, `stale`, `unindexed`; the vocabulary is versioned by `tag_vocabulary_version`. Optional tag fields (`identifier`, `edge_kind`, `target`, `family`, `candidates`) are omitted when they do not apply. `submatches` are byte offsets into `text`. `by_tag` counts matching lines per tag; `targets` lists the `def`/`ref` targets by frequency. Tag objects and the payload are extensible: new optional fields may be added.

### `semantic`

`ctx semantic <QUERY> --json` (also `--output json`)

```json
{
  "query": "token counting",
  "limit": 10,
  "results": [
    {
      "symbol": { "name": "count_tokens", "qualified_name": null, "kind": "function", "file": "src/tokens.rs", "line_start": 41, "line_end": 60 },
      "symbol_id": "src/tokens.rs::count_tokens",
      "score": 0.83
    }
  ]
}
```

If no embeddings exist yet, `results` is empty and a hint goes to stderr. If the stored embeddings come from another provider, model or dimension than the query, the command exits 2 and tells you to run `ctx embed --force --provider <provider>`.

### `similar`

`ctx similar <QUERY> [--limit N] [--keyword] [--provider P] --json`

Finds functions and methods that match a natural-language or signature-like description, so you can reuse an existing utility instead of writing a new one.

```json
{
  "query": "count tokens in a string",
  "mode": "semantic",
  "results": [
    {
      "symbol": { "name": "count_tokens", "qualified_name": null, "kind": "function", "file": "src/tokens.rs", "line_start": 41, "line_end": 60 },
      "score": 0.83,
      "fan_in": 12,
      "brief": "Count tokens using the configured encoding."
    }
  ]
}
```

- `mode` is `"semantic"` (embedding search, the default) or `"keyword"` (`--keyword`, FTS5-based, needs no embeddings or API key).
- `score` depends on the mode. In `semantic` mode it is the embedding similarity in `0.0..=1.0` (cosine similarity, or `1/(1+d)` for L2 distance when sqlite-vec is used). In `keyword` mode it is the hybrid-search relevance score: `1.0` for an exact name match, `0.9` for a prefix match, `0.7` for a contains match, or a normalized FTS5 bm25 relevance (`|rank| / (1 + |rank|)`) in `0.0..=1.0`.
- `fan_in` is the number of resolved incoming `calls` edges. A high value points to an established utility.
- `brief` is the symbol's one-line doc: the brief doc comment, falling back to the first sentence of the docstring, else `""`.
- Only `function` and `method` symbols are returned.

Exit codes: semantic mode without embeddings is an operational error (exit 2, with a hint to run `ctx embed` or use `--keyword`), and so is a corpus from another provider, model or dimension. Zero matches is a success (exit 0) with an empty `results` array.

### `smart`

`ctx smart <TASK> [--max-tokens N] --json`

`--json` selects the JSON context format (`-f json`): on success stdout is the context document described in [Context generation](context-generation.md#json), not this envelope. `--max-tokens` (default 8000) is a hard limit on that complete rendered document.

When the index has no embeddings, or fewer embeddings than symbols, `ctx smart` emits an envelope with the reason and exits 2:

```json
{
  "ctx_version": "0.4.0",
  "command": "smart",
  "generated_at": "2026-10-30T12:00:00Z",
  "data": { "error": "No embeddings found. Run 'ctx embed' first to generate embeddings." }
}
```

A corpus from another provider, model or dimension also exits 2, with the message on stderr and no envelope. In v0.4.0 and earlier, missing embeddings exited 0 with empty output.

### `query.find`

`ctx query find <PATTERN> [--kind K] [--file F] --json`

```json
{
  "pattern": "parse",
  "filters": { "kind": "function", "file": null },
  "symbols": [
    {
      "name": "parse_file",
      "qualified_name": "Indexer::parse_file",
      "kind": "function",
      "file": "src/index/mod.rs",
      "line_start": 120,
      "line_end": 158,
      "visibility": "public"
    }
  ]
}
```

### `query.callers`

`ctx query callers <FUNCTION> [--depth N] [--file F] --json`

```json
{
  "target": { "name": "open_database", "qualified_name": null, "kind": "function", "file": "src/index/mod.rs", "line_start": 637, "line_end": 652 },
  "callers": [
    {
      "symbol": { "name": "run_search", "qualified_name": null, "kind": "function", "file": "src/commands/search.rs", "line_start": 14, "line_end": 41 },
      "line": 16,
      "context": "index::open_database(&root)?",
      "distance": 1
    }
  ],
  "unresolved_callers": [
    {
      "symbol": { "name": "retry_open", "qualified_name": null, "kind": "function", "file": "src/retry.rs", "line_start": 20, "line_end": 27 },
      "line": 22,
      "context": "open_database(path)?",
      "distance": 1
    }
  ],
  "ambiguous": []
}
```

`callers` traverses only resolved `calls` edges whose target ID matches the symbol at the preceding
distance. Results are deduplicated by symbol ID at their shortest distance, exclude the root, and
are ordered by distance, file, line, name, and ID. The `--file` filter disambiguates only the root;
it does not hide callers in other files. `unresolved_callers` preserves conservative name-based
evidence from the root at distance 1 only: the source must use the target's language, and qualified
symbols require matching qualified call context. Unresolved evidence is never recursively
traversed. Treat these entries as leads to verify in source, not as resolved relationships.

Disambiguation: when several symbols match the name and no `--file` filter is given, `target` is
`null`, `callers` and `unresolved_callers` are empty, and `ambiguous` lists the candidate
SymbolRefs. When the symbol is not found at all, all three arrays are empty and `target` is `null`.

### `query.deps`

`ctx query deps <SYMBOL> [--depth N] [--file F] [--kind K] --json`

```json
{
  "target": { "name": "run_search", "qualified_name": null, "kind": "function", "file": "src/commands/search.rs", "line_start": 14, "line_end": 41 },
  "dependencies": [
    {
      "kind": "calls",
      "target_name": "open_database",
      "line": 16,
      "resolved": { "name": "open_database", "qualified_name": null, "kind": "function", "file": "src/index/mod.rs", "line_start": 637, "line_end": 652 },
      "distance": 1
    }
  ],
  "ambiguous": []
}
```

Resolved targets are traversed breadth-first through every outgoing relationship kind. Results are
deduplicated by symbol ID at their shortest distance, exclude the root, and retain the relationship
kind that reached each target. `resolved` is `null` for unresolved (for example, external)
references; those entries remain visible leaves and are never traversed. The `--file` and `--kind`
filters disambiguate only the root. Ambiguity is reported like `query.callers`.

### `query.graph`

`ctx query graph <START> [--depth N] --json` (also `--output json`; `--output dot` and text are unchanged)

```json
{
  "root": "main",
  "depth": 3,
  "nodes": [
    {
      "symbol": { "name": "run", "qualified_name": null, "kind": "function", "file": "src/main.rs", "line_start": 0, "line_end": 0 },
      "depth": 1
    }
  ]
}
```

### `query.impact`

`ctx query impact <SYMBOL> [--depth N] --json`

```json
{
  "target": "open_database",
  "depth": 5,
  "impacted": [
    {
      "symbol": { "name": "run_search", "qualified_name": "commands::search::run_search", "kind": "function", "file": "src/commands/search.rs", "line_start": 14, "line_end": 41 },
      "distance": 1
    }
  ],
  "total": 1
}
```

### `query.stats`

`ctx query stats --json`

```json
{
  "files": 42,
  "symbols": 815,
  "functions": 500,
  "structs": 90,
  "enums": 12,
  "traits": 8,
  "edges": 2300,
  "per_file": [
    { "file": "src/index/mod.rs", "symbols": 60, "functions": 41, "public": 18, "types": 6 }
  ],
  "most_connected": [
    { "name": "open_database", "file": "src/index/mod.rs", "calls_out": 3, "called_by": 12 }
  ]
}
```

`per_file` and `most_connected` are empty when the analytics engine is unavailable (e.g. builds without the `duckdb` feature).

### `query.files`

`ctx query files --json`

```json
{
  "files": ["src/cli.rs", "src/main.rs"]
}
```

### `judge.edges`

`ctx judge edges [--offline] [--dry-run] [--limit N] [--min-confidence P] [--concurrency N] --json`

```json
{
  "dry_run": false,
  "report": {
    "considered": 412,
    "cached": 380,
    "asked": 32,
    "failed": 0,
    "skipped_uncached": 0,
    "low_confidence": 3,
    "bound": 21,
    "rebound": 4,
    "unbound_external": 6,
    "unchanged": 378,
    "input_tokens": 51200,
    "seconds": 9.4
  }
}
```

`considered` counts the ambiguous call edges examined. `cached` answers came from the local `judgments` table, `asked` went to the model, and `skipped_uncached` were not asked (because of `--offline` or `--limit`). Of the answers, `bound` newly bound an edge, `rebound` moved it to another in-repo function, `unbound_external` marked it as a call outside the repository, `unchanged` matched the current binding, and `low_confidence` fell below `--min-confidence`. With `--dry-run`, the counts describe what would change and no edge is rewritten. The command exits 0 on success. See [ctx judge](commands/judge.md).

### `scip.import`

`ctx scip import <index.scip> [--dry-run] --json`

`data` holds `dry_run` and `report`. In `report`, `answered` of the `call_edges` were settled by the index: `bound` newly bound, `rebound` moved to another in-repo function, `unbound_external` marked as leaving the repository, `unchanged` confirmed. The rest keep ctx's answer: `file_not_indexed`, `no_reference`, `unmapped_definition`, and `shadowed_package_calls` (with `shadowed_package` when there are any). `documents`, `unknown_documents` and `seconds` describe the import itself.

### `scip.status`

`ctx scip status --json`

`data.call_edges` maps each resolver (`name`, `scip`, `jev`) to its number of call edges. See [ctx scip](commands/scip.md).

### `rename`

`ctx rename <target> <new-name> [--apply] --json`

`data.files_written` is 0 unless `--apply` wrote the change. `data.plan` holds `target`, `old_name`, `new_name`, `tier` (`apply`, `ask` or `refuse`), `reasons`, `notes`, and two site lists: `sites` refer to the target, `uncertain` might. A site has `file`, `line`, `column` (1-based, in bytes) and `note`. Exits 0 for `apply` and 1 for `ask` and `refuse`. See [ctx rename](commands/rename.md).

### `explain`

`ctx explain <SYMBOL> [--file F] [--kind K] --json`

```json
{
  "symbol": { "name": "run", "qualified_name": "App::run", "kind": "method", "file": "src/app.rs", "line_start": 7, "line_end": 30 },
  "visibility": "public",
  "signature": "fn run(&self) -> Result<()>",
  "brief": "Run the app",
  "docstring": null,
  "callers_count": 3,
  "deps_count": 5,
  "ambiguous": []
}
```

When the symbol is not found, `symbol` is `null` and the counts are `0`; when several symbols match without filters, `ambiguous` lists the candidates.

### `map`

`ctx map [--budget N] [--focus F] --json` (also `--format json`; the global `--json` flag forces JSON regardless of `--format`)

```json
{
  "budget": 2000,
  "token_estimate": 1043,
  "focus": null,
  "tree": "project/\nsrc/\n├── main.rs\n└── db/\n    └── … (3 files)\n",
  "entries": [
    {
      "file": "src/index/mod.rs",
      "line": 637,
      "kind": "function",
      "signature": "pub fn open_database(root: &Path) -> crate::error::Result<Database>",
      "rank": 0.0192
    }
  ]
}
```

| Field | Description |
|-------|-------------|
| `budget` | The requested token budget |
| `token_estimate` | Estimated tokens of the equivalent text rendering, `ceil(chars / 4)` |
| `focus` | The `--focus` argument as given, or `null` |
| `tree` | The compact project tree (possibly truncated to ~10% of the budget) |
| `entries` | Selected symbols in emit order (PageRank descending) |

Entry selection and `token_estimate` are computed from the text rendering, so JSON output selects exactly the same entries as `--format text` at the same budget (the JSON envelope itself is not counted against the budget). `rank` is the symbol's PageRank score (all ranks sum to 1 across the index). Output is deterministic for identical index state, except for the envelope's `generated_at` timestamp.

### `duplicates`

`ctx duplicates [--threshold F] [--min-tokens N] [--against REF] [--limit N] [--fail-on-found] --json`

```json
{
  "threshold": 0.85,
  "min_tokens": 50,
  "against": null,
  "limit": 1000,
  "truncated": false,
  "skipped_languages": [],
  "pairs": [
    {
      "a": { "name": "process_orders", "qualified_name": null, "kind": "function", "file": "src/orders.rs", "line_start": 12, "line_end": 30 },
      "b": { "name": "sum_invoices", "qualified_name": null, "kind": "function", "file": "src/invoices.rs", "line_start": 4, "line_end": 22 },
      "similarity": 0.97,
      "token_count_a": 64,
      "token_count_b": 64
    }
  ]
}
```

`similarity` is the exact Jaccard similarity (0.0-1.0) of the two functions' normalized 5-token shingle sets. Pairs are sorted by similarity (descending), then by symbol id. `skipped_languages` lists languages that are never fingerprinted. Every supported language is fingerprinted (Solidity through the solang-parser lexer), so it is empty. `limit` is the `--limit` value; `truncated` is true when a candidate, result-count, or retained-source cap stopped the search early. With `--fail-on-found`, a non-empty `pairs` array or `truncated: true` exits with code 1, so an incomplete search fails closed.

### `hotspots`

`ctx hotspots [--since S] [--limit N] [--by file|symbol] [--signal lines|complexity] [--min-churn N] [--against REF] --json`

Ranks indexed files or symbols by `score = normalized_churn * normalized_signal`. The signal is size in lines by default (`--signal lines`: a symbol's span, or the sum of a file's symbol spans) or index complexity (`--signal complexity`). Both factors are min-max normalized to `0.0..=1.0` over the analyzed set: the indexed files with at least `min_churn` commits since `since`, intersected with the files changed against `--against REF` when given. If all values in the set are equal, they all normalize to `1.0`. The payload reports raw commits, lines and complexity next to the score. The command is informational: it exits 0 on success whatever it finds.

v0.4.0 and earlier ranked by churn x complexity only and had no `signal` or `lines` fields.

`complexity` is the index's coupling measure, `2 x fan_out + fan_in`, where `fan_out` counts every outgoing `calls` edge and `fan_in` counts resolved incoming ones. It does not count branches.

With `--by file` (the default), each entry lists the file's 3 symbols with the highest complexity:

```json
{
  "since": "6 months ago",
  "min_churn": 2,
  "by": "file",
  "against": null,
  "signal": "lines",
  "entries": [
    {
      "file": "src/index/mod.rs",
      "commits": 24,
      "complexity": 310,
      "fan_out": 88,
      "score": 1.0,
      "lines": 1840,
      "symbols": [
        {
          "symbol": { "name": "parse_file", "qualified_name": "Indexer::parse_file", "kind": "function", "file": "src/index/mod.rs", "line_start": 120, "line_end": 158 },
          "complexity": 42
        }
      ]
    }
  ]
}
```

With `--by symbol`, each entry is a function or method and carries a `symbol` SymbolRef instead of `symbols`:

```json
{
  "since": "6 months ago",
  "min_churn": 2,
  "by": "symbol",
  "against": null,
  "signal": "lines",
  "entries": [
    {
      "symbol": { "name": "parse_file", "qualified_name": "Indexer::parse_file", "kind": "function", "file": "src/index/mod.rs", "line_start": 120, "line_end": 158 },
      "file": "src/index/mod.rs",
      "commits": 24,
      "complexity": 42,
      "fan_out": 15,
      "score": 1.0,
      "lines": 39
    }
  ]
}
```

Entries are ordered by score (descending), raw commits (descending), the ranking signal (descending), then file path (ascending), with symbol id as the final `--by symbol` tiebreak.

Known v1 approximations:

- With `--by symbol`, a symbol's churn is its file's commit count; ctx does not track per-symbol git history yet.
- Churn is collected with `git log --no-renames`, so renaming a file resets its commit count.
- Only indexed files are reported. Churned files that are not indexed (for example, unsupported languages) never appear.

### `check`

`ctx check [--rules PATH] [--against REF] --json`

```json
{
  "rules_path": ".ctx/rules.toml",
  "against": "main",
  "summary": { "violations": 2, "rules_violated": 2 },
  "violations": [
    {
      "rule": "forbidden",
      "rule_id": "forbidden: domain -> infrastructure",
      "reason": "Domain layer must stay persistence-agnostic",
      "message": "src/domain/order.ts:2 -> src/infra/db.ts [calls query]",
      "file": "src/domain/order.ts",
      "line": 2,
      "from": { "name": "order", "qualified_name": null, "kind": "function", "file": "src/domain/order.ts", "line_start": 2, "line_end": 2 },
      "to": { "name": "query", "qualified_name": null, "kind": "function", "file": "src/infra/db.ts", "line_start": 1, "line_end": 1 }
    },
    {
      "rule": "limit",
      "rule_id": "limit: fan_in <= 25 (symbol)",
      "reason": "fan_in 30 exceeds max 25",
      "message": "src/app/hub.ts:10 (handle): fan_in 30 exceeds max 25",
      "file": "src/app/hub.ts",
      "line": 10,
      "subject": { "name": "handle", "qualified_name": null, "kind": "function", "file": "src/app/hub.ts", "line_start": 10, "line_end": 42 },
      "metric": "fan_in",
      "scope": "symbol",
      "value": 30,
      "max": 25
    }
  ]
}
```

One entry per violation. `rule` is one of `forbidden`, `allowed_dependents`, `limit`, or `no_new_dependents`; `rule_id` identifies the specific rule instance (violations with the same `rule_id` belong to the same rule).

Dependency violations (`forbidden`, `allowed_dependents`, `no_new_dependents`) carry `from`/`to` endpoints. Symbol-level endpoints (resolved call/implements/extends/uses edges) are full SymbolRefs; file-level endpoints (resolved imports) are `{"file": ...}` objects. `limit` violations carry a `subject` endpoint plus `metric`, `scope`, `value`, and `max`. Absent optional fields (`line`, `from`, `to`, `subject`, the metric fields) are omitted rather than `null`. `against` is `null` when `--against` was not given.

Exit codes follow the suite convention: 0 = no violations, 1 = at least one violation, 2 = operational error (missing/invalid rules file, unknown or overlapping layers, missing index, bad git ref).

### `check.list`

`ctx check --list --json`

```json
{
  "rules_path": ".ctx/rules.toml",
  "version": 1,
  "layers": [
    { "name": "domain", "patterns": ["src/domain/**"], "files": 12 }
  ],
  "rules": {
    "forbidden": [ { "from": "domain", "to": "infrastructure", "reason": "Domain layer must stay persistence-agnostic" } ],
    "allowed_dependents": [ { "layer": "infrastructure", "only": ["application"], "reason": null } ],
    "limit": [ { "metric": "fan_in", "scope": "symbol", "max": 25, "exclude": ["src/core/**"] } ],
    "no_new_dependents": [ { "paths": ["src/legacy/**"], "reason": "Legacy module is frozen; do not add new callers" } ]
  }
}
```

`files` is the number of indexed files matching the layer's globs. `--list` always exits 0.

### `score`

`ctx score [--against REF] [--fail-on EXPR] --json`

```json
{
  "against": "main",
  "baseline": "0123456789abcdef0123456789abcdef01234567",
  "files_changed": 1,
  "metrics": {
    "complexity_delta": 3,
    "fan_out_delta": 1,
    "new_duplication": 0,
    "check_violations": 0,
    "symbols_added": 1,
    "symbols_removed": 0,
    "files_changed": 1
  },
  "check_violations_note": "no rules file",
  "per_file": [
    {
      "path": "src/a.rs",
      "complexity_baseline": 3,
      "complexity_current": 6,
      "fan_out_baseline": 1,
      "fan_out_current": 2,
      "symbols_added": 1,
      "symbols_removed": 0
    }
  ],
  "failed_conditions": [],
  "notes": ["fan_in approximated as same-file callers for baseline comparability"]
}
```

`metrics` is flat and its keys are exactly the metric names accepted by `--fail-on` (`complexity_delta`, `fan_out_delta`, `new_duplication`, `check_violations`, `symbols_added`, `symbols_removed`, `files_changed`). `per_file` breaks the delta metrics down per changed file with both sides (`*_baseline` from parsing the file's content at the reference in memory, `*_current` from the index). `failed_conditions` lists every satisfied `--fail-on` condition in canonical `metric OP value` form (non-empty means exit code 1). `check_violations_note` is `"no rules file"` (and `check_violations` is `0`) when `.ctx/rules.toml` does not exist, `null` otherwise. `notes` carries caveats, always including the fan-in approximation note: baselines are parsed in isolation, so fan-in counts same-file callers on both sides.

Exit codes follow the suite convention: 0 = clean or informational, 1 = at least one `--fail-on` condition met, 2 = operational error (not a git repo, bad reference, malformed `--fail-on`, invalid rules file).

Separately from `--json`, the `CTX_GATE_LOG` environment variable makes every `ctx score` run append one JSONL record (a bare JSON object per line, not this envelope) describing the gate evaluation to a local log, by default `.ctx/gate-log.jsonl`. See [ctx score: gate logging](commands/score.md#gate-logging).

### `sql`

`ctx sql <QUERY> --json` (alias for `--output json`)

```json
{
  "columns": [
    { "name": "kind", "type": "VARCHAR" },
    { "name": "n", "type": "BIGINT" }
  ],
  "rows": [
    ["function", 500],
    ["struct", 90]
  ],
  "row_count": 2,
  "truncated": false,
  "elapsed_ms": 12
}
```

`columns` carries the name and DuckDB type of each result column; each entry in `rows` is one row in column order. `truncated` is `true` when the result hit `--max-rows`. DECIMAL values are rendered as exact strings (`"0.5"`). Any error (SQL error, timeout, missing index, build without the `duckdb` feature) exits 2. See [ctx sql](https://docs.agentis.tools/docs/commands/sql) and the [SQL schema](https://docs.agentis.tools/docs/sql-schema).

### `snapshot.capture`

`ctx snapshot [--force] [--churn-window SPEC] --json`

```json
{
  "commit_sha": "86258796aa7f19c06d310f6abce6c5f56465e316",
  "committed_at": "2026-07-10T21:25:27+02:00",
  "partition_dir": ".ctx/snapshots/sha=86258796aa7f19c06d310f6abce6c5f56465e316",
  "files": 2,
  "symbols": 3,
  "dup_pairs": 0,
  "violations": 0,
  "skipped_existing": false
}
```

One report per captured partition. `commit_sha` and `committed_at` (the committer date, strict ISO 8601) identify the snapshotted commit; `partition_dir` is where the four Parquet files were written. `files`, `symbols`, and `dup_pairs` are the row counts of the corresponding Parquet tables; `violations` is the total architecture-rule violation count (0 when `.ctx/rules.toml` is absent). When a partition for the commit already exists and `--force` was not given, `skipped_existing` is `true` and the counts are zero; ctx does not re-read them from the existing files.

Exit codes: 0 = snapshot written or partition already existed, 2 = operational error (not a git repo, build without the `duckdb` feature, IO failure).

### `snapshot.backfill`

`ctx snapshot backfill --since REF [--every N] [--churn-window SPEC] --json`

```json
{
  "since": "3019df548fc417c7b6b06bef7defb74a0c01ba78",
  "captured": 1,
  "skipped_existing": 1,
  "snapshots": [
    {
      "commit_sha": "3019df548fc417c7b6b06bef7defb74a0c01ba78",
      "committed_at": "2026-07-10T21:25:27+02:00",
      "partition_dir": ".ctx/snapshots/sha=3019df548fc417c7b6b06bef7defb74a0c01ba78",
      "files": 1,
      "symbols": 2,
      "dup_pairs": 0,
      "violations": 0,
      "skipped_existing": false
    },
    {
      "commit_sha": "86258796aa7f19c06d310f6abce6c5f56465e316",
      "committed_at": "2026-07-10T21:25:27+02:00",
      "partition_dir": ".ctx/snapshots/sha=86258796aa7f19c06d310f6abce6c5f56465e316",
      "files": 0,
      "symbols": 0,
      "dup_pairs": 0,
      "violations": 0,
      "skipped_existing": true
    }
  ]
}
```

`since` is the `--since` argument as given. `snapshots` carries one `snapshot.capture`-shaped report per partition, oldest first; `captured` and `skipped_existing` are the counts of new vs. already-existing partitions among them. Commits that fail to capture are logged to stderr and do not appear in `snapshots`. The walk continues past them and the exit code stays 0.

### `harness.init`

`ctx harness init [--target claude|codex] [--mode local|plugin] [--force] --json`

Codex local mode uses `"target": "codex"` and returns `agents_md_block` in place
of the Claude-specific `settings_snippet` and `claude_md_block` fields.

```json
{
  "mode": "local",
  "target": "claude",
  "force": false,
  "files": [
    { "path": ".claude/hooks/ctx/session-start.sh", "action": "created" },
    { "path": ".claude/hooks/ctx/post-tool-use.sh", "action": "regenerated" },
    { "path": ".claude/hooks/ctx/stop.sh", "action": "skipped_modified" },
    { "path": ".ctx/rules.toml", "action": "skipped_policy" },
    { "path": ".ctx/harness.lock", "action": "regenerated" }
  ],
  "settings_snippet": "{ ... }",
  "claude_md_block": "## Code intelligence (ctx) ..."
}
```

One `files` entry per planned file. `action` is one of `created` (did not exist), `regenerated` (owned by ctx and unmodified), `overwritten` (`--force` replaced a modified or foreign file), `skipped_modified` (checksum no longer matches; use `--force`), `skipped_foreign` (exists but was not generated by ctx), or `skipped_policy` (`.ctx/rules.toml`, never overwritten). `settings_snippet` and `claude_md_block` are only present in local mode; they carry the exact text that non-JSON mode prints to stdout for manual inclusion.

### `harness.doctor`

`ctx harness doctor --json`

```json
{
  "healthy": false,
  "binary_version": "0.4.0",
  "mcp_compiled": false,
  "templates_version": "0.4.0",
  "summary": { "errors": 1, "warnings": 1, "info": 1 },
  "checks": [
    { "severity": "info", "code": "binary_version", "message": "ctx v0.4.0 (mcp feature: not compiled in)" },
    { "severity": "warning", "code": "index_missing", "message": "no code intelligence index (.ctx/codebase.sqlite)", "hint": "run 'ctx index' to build it" },
    { "severity": "error", "code": "rules_invalid", "message": ".ctx/rules.toml is invalid: ...", "hint": "fix the rules file; 'ctx check --help' documents the format" }
  ]
}
```

`severity` is `error`, `warning`, or `info`; `hint` is omitted when there is none. `code` is a stable machine-readable identifier: `binary_version`, `harness_not_initialized`, `templates_stale`, `index_missing`, `index_schema`, `index_stale`, `rules_missing`, `rules_invalid`, `hooks_missing`, `hooks_modified`, `settings_not_wired`, `codex_hooks_not_wired`, `blocking_duplication_gate`, `mcp_unavailable`, `mcp_not_wired`. Checks are independent (a missing index and an invalid rules file are both reported in one run). `healthy` is `true` when no check is an error or a warning; exit codes: 0 = healthy, 1 = problems, 2 = operational error.

### `lsp.add`

`ctx lsp add <LANGUAGE> [--server <NAME>] --yes --json`

JSON mode never prompts, so `--yes` is required (exit 2 otherwise).

```json
{
  "language": "python",
  "server": "pyright",
  "command": "pyright-langserver",
  "args": ["--stdio"],
  "backend": "hybrid",
  "source": "registry",
  "registry_url": "https://raw.githubusercontent.com/agentis-tools/ctx-lsp-registry/v1/registry/python.toml",
  "install_hint": "npm install -g pyright",
  "homepage": "https://github.com/microsoft/pyright",
  "binary_found": true,
  "status": "added"
}
```

`install_hint` and `homepage` are `null` when the registry entry does not provide them. `binary_found` reports whether the server command already resolves to an executable (a `false` is accompanied by a stderr install warning). When the entry is already configured and matches the registry, `data` is just `{"language", "server", "status": "already_configured"}`.

### `lsp.list`

`ctx lsp list [--available] --json`

```json
{
  "available": false,
  "servers": [
    {
      "language": "python",
      "command": "pyright-langserver",
      "args": ["--stdio"],
      "backend": "hybrid",
      "source": "registry",
      "source_server": "pyright"
    }
  ]
}
```

`source` is `"registry"` for entries installed by `ctx lsp add`, `"manual"` otherwise. With `--available` the payload is instead `{"available": true, "registry": "<base url>", "languages": [{"language", "recommended", "servers", "configured"}]}`, with one row per registry language; `configured` marks languages already present in `.ctx/config.toml`.

### `lsp.update`

`ctx lsp update [LANGUAGE] --yes --json`

```json
{
  "registry": "https://raw.githubusercontent.com/agentis-tools/ctx-lsp-registry/v1",
  "languages": [
    { "language": "go", "server": "gopls", "status": "up_to_date" },
    {
      "language": "python",
      "server": "pyright",
      "status": "updated",
      "changes": {
        "args": { "from": "[\"--stdio\", \"--verbose\"]", "to": "[\"--stdio\"]" }
      }
    }
  ]
}
```

`changes` is present only for `"status": "updated"`, keyed by config key with display-string `from`/`to` values. When nothing in the config is registry-managed the payload is `{"languages": []}`.

### `lsp.doctor`

`ctx lsp doctor --json`

```json
{
  "healthy": true,
  "summary": { "pass": 1, "warn": 0, "fail": 0 },
  "servers": [
    {
      "language": "python",
      "command": "pyright-langserver",
      "backend": "hybrid",
      "binary_found": true,
      "binary_path": "/usr/local/bin/pyright-langserver",
      "root_markers_found": ["pyproject.toml"],
      "handshake_ok": true,
      "server_name": "pyright",
      "server_version": "1.1.400",
      "negotiated_capabilities": ["documentSymbolProvider", "definitionProvider"],
      "missing_capabilities": [],
      "stderr": [],
      "status": "pass"
    }
  ]
}
```

`status` per server is `fail` (binary missing or handshake failed), `warn` (requested capabilities not advertised), or `pass`. `binary_path`, `server_name`, `server_version`, and `error` are omitted when unknown. `healthy` is `true` when no server fails; exit codes: 0 = no failures (warnings allowed), 1 = at least one failure, 2 = operational error.

### `self_update`

`ctx self-update [--version X.Y.Z] --json`

```json
{
  "old_version": "0.3.5",
  "new_version": "0.4.0",
  "outcome": "updated"
}
```

`outcome` is `updated` (the binary was replaced) or `up_to_date` (nothing to do). Failures
(package-manager-owned installation, network error, checksum mismatch, install location not
writable, or unsupported platform) exit 2 without emitting an envelope. `--json` also
suppresses the passive update notice: in JSON mode stdout carries only the envelope, and update
notices go to stderr.

### `version.check`

`ctx --version --check --json`

```json
{
  "current_version": "0.3.5",
  "latest_version": "0.4.0",
  "update_available": true
}
```

Explicit release comparison (never installs anything). Exits 0 whether or not an update exists; network failures exit 2.

## Legacy shapes

`ctx complexity --output json`, `ctx graph --output json` and `ctx audit --output json` still emit their own JSON shapes without the envelope. `search --output json` and `semantic --output json` now emit the envelope described above.
