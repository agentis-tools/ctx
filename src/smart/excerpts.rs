//! Fitting ranked files into a token budget.
//!
//! The best-ranked file is often larger than the whole budget. Leaving it out
//! spends the budget on less relevant files; cutting it at an arbitrary byte
//! keeps the wrong part. So a file that does not fit is reduced to the functions
//! the task points at, in this order:
//!
//! 1. functions reached by calls from test functions the task names, nearest
//!    first, and functions that matched the task by meaning;
//! 2. functions whose name overlaps the name of such a test
//!    (`TestContextNegotiate` -> `negotiateFormat`).
//!
//! A file with no such function is left out, as before.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use super::{test_seeds, FileSelection, SelectionReason};
use crate::db::{Database, SymbolKind};
use crate::error::{CtxError, Result};
use crate::index::compute_hash;
use crate::output::read_file_content;
use crate::tokens::{count_tokens_with_encoding, Encoding};
use crate::utils::lexical_tokens;
use crate::walker::{secure_file_path, FilePatternFilter};

/// Not worth starting an excerpt in less space than this.
const MIN_EXCERPT_TOKENS: usize = 120;
/// Room kept for the excerpt's header and the output's per-file wrapper.
const EXCERPT_OVERHEAD: usize = 80;
/// Tokens for one `[lines a-b]` marker.
const MARKER_TOKENS: usize = 10;

/// A file chosen for the output.
#[derive(Debug, Clone)]
pub struct PackedFile {
    /// Path relative to the project root.
    pub path: String,
    /// The text to show, or `None` for the whole file.
    pub excerpt: Option<String>,
}

/// Fit `files`, best first, into `max_tokens` of rendered output.
///
/// `render` produces the complete output for a candidate list, so wrappers and
/// headers count towards the limit.
pub fn pack(
    db: &Database,
    task: &str,
    files: &[FileSelection],
    max_tokens: usize,
    encoding: Encoding,
    filter: &FilePatternFilter,
    render: impl Fn(&[PackedFile]) -> Result<String>,
) -> Result<Vec<PackedFile>> {
    let tokens = |s: &str| count_tokens_with_encoding(s, encoding).map_err(CtxError::token_count);
    let focus = Focus::new(db, task, filter)?;
    let mut packed: Vec<PackedFile> = Vec::new();
    let mut used = tokens(&render(&[])?)?;
    for file in files {
        let left = max_tokens.saturating_sub(used);
        let mut attempt = |excerpt: Option<String>| -> Result<bool> {
            packed.push(PackedFile {
                path: file.path.clone(),
                excerpt,
            });
            let total = tokens(&render(&packed)?)?;
            if total <= max_tokens {
                used = total;
                return Ok(true);
            }
            packed.pop();
            Ok(false)
        };
        // The content alone is a lower bound, so most misfits need no render.
        if file.token_count <= left && attempt(None)? {
            continue;
        }
        let mut room = left.saturating_sub(EXCERPT_OVERHEAD);
        // The parts are counted one by one, which can be a little off for the
        // rendered whole (escaping, joins). Retry with less room.
        while room >= MIN_EXCERPT_TOKENS {
            match focus.excerpt(db, filter.root(), file, room, &tokens)? {
                Some(text) if attempt(Some(text.clone()))? => break,
                Some(_) => room = room * 4 / 5,
                None => break,
            }
        }
    }
    Ok(packed)
}

/// What the task points at.
struct Focus {
    /// Symbol id -> calls between it and the nearest named test.
    reached: HashMap<String, i32>,
    /// Words of each named test.
    test_words: Vec<BTreeSet<String>>,
    hashes: HashMap<String, String>,
}

impl Focus {
    fn new(db: &Database, task: &str, filter: &FilePatternFilter) -> Result<Self> {
        let walk = test_seeds::walk(db, task, filter)?;
        Ok(Self {
            reached: walk.depths,
            test_words: walk.tests.iter().map(|t| name_words(t)).collect(),
            hashes: db.file_hashes()?,
        })
    }

    /// Share of the function name's words that occur in one test's name.
    fn overlap(&self, name: &str) -> f64 {
        let words = name_words(name);
        if words.is_empty() {
            return 0.0;
        }
        self.test_words
            .iter()
            .map(|t| words.intersection(t).count() as f64 / words.len() as f64)
            .fold(0.0, f64::max)
    }

    /// The relevant functions of `file` that fit in `room` tokens.
    fn excerpt(
        &self,
        db: &Database,
        root: &Path,
        file: &FileSelection,
        room: usize,
        tokens: &dyn Fn(&str) -> Result<usize>,
    ) -> Result<Option<String>> {
        let Ok(content) =
            secure_file_path(root, Path::new(&file.path)).and_then(|p| read_file_content(&p))
        else {
            return Ok(None);
        };
        // Line numbers from an older version of the file would cut it wrongly.
        if self.hashes.get(&file.path) != Some(&compute_hash(&content)) {
            return Ok(None);
        }
        let lines: Vec<&str> = content.lines().collect();
        let symbols = db.get_file_symbols(&file.path)?;
        let matched: BTreeSet<&str> = file
            .reasons
            .iter()
            .filter_map(|r| match r {
                SelectionReason::SemanticMatch { symbol, .. } => Some(symbol.as_str()),
                _ => None,
            })
            .collect();

        let callable = |k: &SymbolKind| matches!(k, SymbolKind::Function | SymbolKind::Method);
        let total = symbols.iter().filter(|s| callable(&s.kind)).count();
        let mut wanted: Vec<_> = symbols
            .iter()
            .filter(|s| callable(&s.kind))
            .filter_map(|s| {
                let overlap = self.overlap(&s.name);
                let distance = match self.reached.get(&s.id) {
                    Some(depth) => *depth,
                    None if matched.contains(s.name.as_str()) => 1,
                    None if overlap >= 0.5 => i32::MAX,
                    None => return None,
                };
                let (start, end) = (s.line_start.max(1) as usize, s.line_end as usize);
                (start <= end && end <= lines.len()).then_some((distance, overlap, start, end))
            })
            .collect();
        wanted.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));

        let mut chosen: Vec<(usize, usize)> = Vec::new();
        let mut functions = 0;
        let mut spent = 0;
        for (_, _, start, end) in wanted {
            if chosen.iter().any(|&(a, b)| a <= start && end <= b) {
                functions += 1; // nested in one already shown
                continue;
            }
            // The first line of an enclosing class or impl tells whose method it is.
            let header = symbols
                .iter()
                .filter(|s| !callable(&s.kind))
                .filter(|s| (s.line_start as usize) < start && end <= s.line_end as usize)
                .map(|s| s.line_start.max(1) as usize)
                .max()
                .filter(|h| !chosen.iter().any(|&(a, b)| a <= *h && *h <= b));
            let mut cost = tokens(&lines[start - 1..end].join("\n"))? + MARKER_TOKENS;
            if let Some(h) = header {
                cost += tokens(lines[h - 1])? + MARKER_TOKENS;
            }
            if spent + cost > room {
                continue;
            }
            spent += cost;
            functions += 1;
            chosen.push((start, end));
            chosen.extend(header.map(|h| (h, h)));
        }
        if chosen.is_empty() {
            return Ok(None);
        }

        chosen.sort_unstable();
        // Join spans that touch or overlap.
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for (a, b) in chosen {
            match spans.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => spans.push((a, b)),
            }
        }
        let mut out = format!(
            "[Excerpt: {functions} of {total} functions. The whole file is {} tokens, {} lines.]",
            file.token_count,
            lines.len()
        );
        for (a, b) in spans {
            out.push_str(&format!(
                "\n[lines {a}-{b}]\n{}",
                lines[a - 1..b].join("\n")
            ));
        }
        Ok(Some(out))
    }
}

/// Words of an identifier, without the ones every test name has.
fn name_words(name: &str) -> BTreeSet<String> {
    lexical_tokens(name)
        .into_iter()
        .filter(|w| w.len() > 2 && w != "test" && w != "tests")
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module where `TestStoreOpens` calls `openStore` in a large file.
    fn fixture() -> (tempfile::TempDir, crate::index::Indexer) {
        let dir = tempfile::TempDir::new().unwrap();
        let write = |p: &str, s: &str| std::fs::write(dir.path().join(p), s).unwrap();
        let filler: String = (0..120)
            .map(|i| format!("func filler{i}() int {{\n\treturn {i} + {i} + {i}\n}}\n\n"))
            .collect();
        write("go.mod", "module x\n");
        write(
            "store_test.go",
            "package x\n\nfunc TestStoreOpens() { openStore() }\n",
        );
        write(
            "store.go",
            &format!("package x\n\n{filler}func openStore() int {{\n\treturn 42 // needle\n}}\n"),
        );
        write("small.go", "package x\n\nfunc tiny() {}\n");
        let mut ix = crate::index::Indexer::with_config(
            dir.path(),
            false,
            crate::walker::WalkerConfig::default(),
        )
        .unwrap();
        ix.index().unwrap();
        (dir, ix)
    }

    fn file(path: &str, tokens: usize) -> FileSelection {
        let mut f = FileSelection::new(
            path.into(),
            SelectionReason::SameModule { symbol: "t".into() },
        );
        f.token_count = tokens;
        f
    }

    fn run(dir: &Path, db: &Database, task: &str, max: usize) -> Vec<PackedFile> {
        let filter = FilePatternFilter::all(dir);
        let render = |files: &[PackedFile]| {
            let mut out = String::from("header\n");
            for f in files {
                out.push_str(&match &f.excerpt {
                    Some(t) => t.clone(),
                    None => std::fs::read_to_string(dir.join(&f.path))?,
                });
            }
            assert!(files.len() < 10);
            Ok(out)
        };
        let files = [file("store.go", 3000), file("small.go", 10)];
        let packed = pack(db, task, &files, max, Encoding::default(), &filter, render).unwrap();
        let total = count_tokens_with_encoding(&render(&packed).unwrap(), Encoding::default());
        assert!(total.unwrap() <= max);
        packed
    }

    #[test]
    fn a_file_that_does_not_fit_is_cut_to_the_function_under_test() {
        let (dir, ix) = fixture();
        let packed = run(dir.path(), ix.database(), "make TestStoreOpens pass", 400);
        assert_eq!(packed.len(), 2, "the small file still fits after it");
        let text = packed[0].excerpt.as_ref().unwrap();
        assert!(
            text.contains("needle") && !text.contains("filler7("),
            "{text}"
        );
        assert!(text.starts_with("[Excerpt: 1 of 121 functions."), "{text}");
        assert!(text.contains("[lines 483-485]"), "{text}");
        assert!(packed[1].excerpt.is_none());
    }

    #[test]
    fn whole_files_stay_whole_when_they_fit() {
        let (dir, ix) = fixture();
        let packed = run(
            dir.path(),
            ix.database(),
            "make TestStoreOpens pass",
            20_000,
        );
        assert!(packed.iter().all(|f| f.excerpt.is_none()) && packed.len() == 2);
    }

    #[test]
    fn nothing_relevant_or_a_stale_index_means_no_excerpt() {
        let (dir, ix) = fixture();
        let packed = run(dir.path(), ix.database(), "tidy up", 400);
        assert_eq!(packed.len(), 1);
        assert_eq!(packed[0].path, "small.go");

        let p = dir.path().join("store.go");
        let edited = std::fs::read_to_string(&p)
            .unwrap()
            .replace("package x\n", "package x\n\n\n");
        std::fs::write(&p, edited).unwrap();
        let packed = run(dir.path(), ix.database(), "make TestStoreOpens pass", 400);
        assert_eq!(packed.len(), 1, "line numbers no longer match the file");
    }

    #[test]
    fn names_overlap_without_the_word_test() {
        assert_eq!(
            name_words("TestContextNegotiate")
                .into_iter()
                .collect::<Vec<_>>(),
            ["context", "negotiate"]
        );
        assert!(name_words("test").is_empty());
    }
}
