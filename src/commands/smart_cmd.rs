//! Smart context selection command.
//!
//! Handles AI-powered intelligent file selection for context generation.

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cli::OutputFormat;
use crate::commands::format_token_count;
use ctx::analytics;
use ctx::embeddings::{self, Provider};
use ctx::error::Result;
use ctx::index;
use ctx::limits::{clamp_graph_depth, MAX_SEARCH_RESULTS};
use ctx::output;
use ctx::smart::excerpts::{pack, PackedFile};
use ctx::smart::{
    format_dry_run, format_explain, smart_context_filtered_with_options, SmartConfig,
};
use ctx::walker;

/// Run smart context selection.
#[allow(clippy::too_many_arguments)]
pub fn run_smart(
    task: &str,
    max_tokens: usize,
    include_oversized_top: bool,
    whole_files: bool,
    depth: i32,
    top: usize,
    explain: bool,
    dry_run: bool,
    provider: Provider,
    format: OutputFormat,
    show_sizes: bool,
    no_tree: bool,
    patterns: &[String],
    count_only: bool,
    encoding: &str,
    stats: bool,
    trust_project: bool,
) -> Result<()> {
    if max_tokens == 0 {
        return Err(ctx::error::CtxError::Other(
            "--max-tokens must be greater than zero".to_string(),
        ));
    }

    let start = Instant::now();
    let encoding = super::context::parse_encoding(encoding)?;
    let root = env::current_dir()?;
    let db = index::open_database(&root)?;
    let filter = walker::FilePatternFilter::new(&root, patterns)
        .map_err(|error| ctx::error::CtxError::Other(format!("Invalid file pattern: {error}")))?;

    // Check if we have embeddings
    let embedding_count = db.count_embeddings()?;
    if embedding_count == 0 {
        let message = "No embeddings found. Run 'ctx embed' first to generate embeddings.";
        if format == OutputFormat::Json {
            ctx::json::emit("smart", serde_json::json!({ "error": message }))?;
        }
        return Err(ctx::error::CtxError::embedding(message));
    }
    let symbol_count = db.get_stats()?.symbols;
    if embedding_count < symbol_count {
        let message = format!(
            "Embedding corpus is incomplete: {} of {} symbols have embeddings. Run 'ctx embed' first to generate the missing embeddings.",
            embedding_count, symbol_count
        );
        if format == OutputFormat::Json {
            ctx::json::emit("smart", serde_json::json!({ "error": message }))?;
        }
        return Err(ctx::error::CtxError::embedding(message));
    }

    if provider == Provider::Local {
        eprintln!("Initializing local embedding model (first run downloads ~90MB)...");
    }
    let provider = embeddings::build_provider_with_project_trust(
        provider,
        &ctx::config::CtxConfig::load(&root).embedding,
        trust_project,
    )?;

    // Do not query an embedding corpus from another provider or dimension.
    embeddings::ensure_index_compatible(&db, provider.as_ref())?;

    // Open analytics for call graph expansion
    let analytics = analytics::Analytics::open(&root)?;

    // Configure and run smart context selection
    // For dry-run, don't limit tokens - show all relevant files
    // Excerpts need the ranked files that do not fit, too; packing applies the limit.
    let excerpts = !(whole_files || include_oversized_top || count_only || dry_run);
    let effective_max_tokens = if excerpts || (dry_run && !count_only) {
        usize::MAX
    } else {
        max_tokens
    };
    let config = SmartConfig {
        max_tokens: effective_max_tokens,
        depth: clamp_graph_depth(depth),
        top: top.min(MAX_SEARCH_RESULTS as usize),
        encoding,
    };

    eprintln!("Analyzing task: \"{}\"...", task);

    // Count-only has always retained the highest-ranked file even when it is
    // larger than the requested content budget. Keep that compatibility while
    // normal smart output defaults to a strict budget.
    let mut result = smart_context_filtered_with_options(
        &db,
        &analytics,
        provider.as_ref(),
        task,
        config,
        &filter,
        include_oversized_top || count_only,
    )?;

    let lib_format = format.to_lib();
    let mut replacements: HashMap<PathBuf, String> = HashMap::new();
    if excerpts && !result.selected_files.is_empty() {
        let packed = pack(
            &db,
            task,
            &result.selected_files,
            max_tokens,
            encoding,
            &filter,
            |files| {
                let entries: Vec<_> = files.iter().filter_map(|f| entry(&root, &f.path)).collect();
                let texts = excerpt_texts(files);
                let rendered = output::render_stream_context_with(
                    &root,
                    &entries,
                    lib_format,
                    !no_tree,
                    show_sizes,
                    &|p| texts.get(p).cloned(),
                )?;
                Ok(rendered.content)
            },
        )?;
        let ranked = result.selected_files.len();
        result
            .selected_files
            .retain(|f| packed.iter().any(|p| p.path == f.path));
        result.omitted_count = ranked - packed.len();
        result.truncated = result.omitted_count > 0;
        replacements = excerpt_texts(&packed);
        result.total_tokens = 0;
        for f in &mut result.selected_files {
            if let Some(text) = replacements.get(Path::new(&f.path)) {
                f.token_count = ctx::tokens::count_tokens_with_encoding(text, encoding)
                    .map_err(ctx::error::CtxError::token_count)?;
            }
            result.total_tokens += f.token_count;
        }
    }

    if result.selected_files.is_empty() {
        if result.truncated {
            return Err(ctx::error::CtxError::Other(format!(
                "no selected file fits within --max-tokens {}; raise the budget or use --include-oversized-top",
                max_tokens
            )));
        }
        eprintln!("No relevant files found for: \"{}\"", task);
        std::process::exit(2);
    }

    eprintln!(
        "Selected {} files ({} tokens){}",
        result.selected_files.len(),
        result.total_tokens,
        if result.truncated {
            format!(", {} omitted", result.omitted_count)
        } else {
            String::new()
        }
    );
    if !replacements.is_empty() {
        eprintln!(
            "Showing excerpts of {} files too large to include whole (--whole-files leaves them out)",
            replacements.len()
        );
    }

    // Convert selected files to FileEntry format for context generation
    let entries: Vec<walker::FileEntry> = result
        .selected_files
        .iter()
        .filter_map(|f| entry(&root, &f.path))
        .collect();

    if count_only {
        return super::context::run_count_only(&root, &entries, encoding, stats, start);
    }

    // Handle dry-run mode
    if dry_run {
        println!("{}", format_dry_run(&result));
        return Ok(());
    }

    // Handle explain mode (show reasoning then context)
    if explain {
        eprintln!("{}", format_explain(&result));
    }

    // Render before writing so --max-tokens is a hard limit on the complete
    // stdout document, including wrappers and the optional project tree.
    let (output_result, rendered_omitted) = if entries.is_empty() {
        eprintln!("No files to include in context.");
        return Ok(());
    } else if excerpts {
        // Already fitted, wrappers included.
        let rendered = output::render_stream_context_with(
            &root,
            &entries,
            lib_format,
            !no_tree,
            show_sizes,
            &|p| replacements.get(p).cloned(),
        )?;
        (rendered, 0)
    } else {
        fit_rendered_budget(
            &root,
            &entries,
            lib_format,
            !no_tree,
            show_sizes,
            max_tokens,
            encoding,
            include_oversized_top,
        )?
    };

    if rendered_omitted > 0 {
        eprintln!(
            "Rendered token budget: {} file{} omitted to keep stdout within {} tokens",
            rendered_omitted,
            if rendered_omitted == 1 { "" } else { "s" },
            max_tokens
        );
    }
    print!("{}", output_result.content);

    eprintln!(
        "Generated context: {} files, ~{} tokens",
        output_result.file_count,
        format_token_count(output_result.output_bytes.div_ceil(4))
    );

    Ok(())
}

/// The file at an indexed path, or `None` with a warning if it is unsafe.
fn entry(root: &Path, path: &str) -> Option<walker::FileEntry> {
    let requested = PathBuf::from(path);
    let absolute_path = match walker::secure_file_path(root, &requested) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Warning: refusing unsafe indexed path {path}: {error}");
            return None;
        }
    };
    let relative_path = absolute_path
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or(requested);
    let size = std::fs::metadata(&absolute_path)
        .map(|m| m.len())
        .unwrap_or(0);
    Some(walker::FileEntry {
        absolute_path,
        relative_path,
        size,
    })
}

fn excerpt_texts(files: &[PackedFile]) -> HashMap<PathBuf, String> {
    files
        .iter()
        .filter_map(|f| Some((PathBuf::from(&f.path), f.excerpt.clone()?)))
        .collect()
}

/// Render candidates incrementally and keep only packs whose complete output
/// fits the requested tokenizer budget. Streaming cannot know whether a later
/// tree or closing block would cross the hard limit before bytes are written.
#[allow(clippy::too_many_arguments)]
fn fit_rendered_budget(
    root: &std::path::Path,
    entries: &[walker::FileEntry],
    format: ctx::formatter::OutputFormat,
    include_tree: bool,
    show_sizes: bool,
    max_tokens: usize,
    encoding: ctx::tokens::Encoding,
    include_oversized_top: bool,
) -> Result<(ctx::output::ContextResult, usize)> {
    if include_oversized_top {
        let rendered =
            output::render_stream_context(root, entries, format, include_tree, show_sizes)?;
        return Ok((rendered, 0));
    }

    let mut selected = Vec::new();
    let mut omitted = 0;
    for entry in entries {
        let mut candidate = selected.clone();
        candidate.push(entry.clone());
        let rendered =
            output::render_stream_context(root, &candidate, format, include_tree, show_sizes)?;
        let tokens = ctx::tokens::count_tokens_with_encoding(&rendered.content, encoding)
            .map_err(ctx::error::CtxError::token_count)?;
        if tokens <= max_tokens {
            selected.push(entry.clone());
        } else {
            omitted += 1;
        }
    }

    if selected.is_empty() {
        return Err(ctx::error::CtxError::token_count(format!(
            "rendered context framing exceeds --max-tokens {}; raise the budget or use --include-oversized-top",
            max_tokens
        )));
    }

    let rendered =
        output::render_stream_context(root, &selected, format, include_tree, show_sizes)?;
    Ok((rendered, omitted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn entry(root: &std::path::Path, path: &str) -> walker::FileEntry {
        let absolute_path = root.join(path);
        walker::FileEntry {
            size: std::fs::metadata(&absolute_path).unwrap().len(),
            absolute_path,
            relative_path: PathBuf::from(path),
        }
    }

    #[test]
    fn rendered_budget_drops_files_to_fit_wrappers() {
        let temp = TempDir::new().unwrap();
        std::fs::write(temp.path().join("a.rs"), "fn a() { let value = 1; }\n").unwrap();
        std::fs::write(temp.path().join("b.rs"), "fn b() { let value = 2; }\n").unwrap();
        let entries = vec![entry(temp.path(), "a.rs"), entry(temp.path(), "b.rs")];
        let one = output::render_stream_context(
            temp.path(),
            &entries[..1],
            ctx::formatter::OutputFormat::Plain,
            true,
            false,
        )
        .unwrap();
        let one_tokens =
            ctx::tokens::count_tokens_with_encoding(&one.content, ctx::tokens::Encoding::default())
                .unwrap();
        let all = output::render_stream_context(
            temp.path(),
            &entries,
            ctx::formatter::OutputFormat::Plain,
            true,
            false,
        )
        .unwrap();
        let all_tokens =
            ctx::tokens::count_tokens_with_encoding(&all.content, ctx::tokens::Encoding::default())
                .unwrap();

        let (rendered, omitted) = fit_rendered_budget(
            temp.path(),
            &entries,
            ctx::formatter::OutputFormat::Plain,
            true,
            false,
            one_tokens,
            ctx::tokens::Encoding::default(),
            false,
        )
        .unwrap();
        assert_eq!(omitted, 1);
        assert!(!rendered.content.contains("b.rs"));
        assert!(all_tokens > one_tokens);
        assert!(
            ctx::tokens::count_tokens_with_encoding(
                &rendered.content,
                ctx::tokens::Encoding::default()
            )
            .unwrap()
                <= one_tokens
        );
    }
}
