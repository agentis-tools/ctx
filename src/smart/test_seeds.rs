//! Finding the code under test when a task names test functions.
//!
//! "Make TestPlugin pass" embeds close to the tests, not to the code that has to
//! change. So when a task names indexed test functions, `smart` ranks the files
//! they exercise first:
//!
//! 1. the test file's counterpart (`context_test.go` -> `context.go`,
//!    `tests/test_auth.py` -> `_auth.py`);
//! 2. files reached by following resolved calls out of the named tests, nearest
//!    first, then by how many functions are reached at that distance.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use super::SelectionReason;
use crate::db::Database;
use crate::error::Result;
use crate::walker::FilePatternFilter;

/// How far to follow calls out of a test.
const MAX_DEPTH: i32 = 6;
/// Bounds the walk on very large graphs.
const MAX_VISITED: usize = 20_000;

/// Whether `path` is a test file by naming convention.
pub(super) fn is_test_path(path: &str) -> bool {
    let (dirs, file) = path.rsplit_once('/').unwrap_or(("", path));
    let test_dir = dirs.split('/').any(|d| {
        matches!(
            d,
            "test" | "tests" | "__tests__" | "testdata" | "spec" | "testing"
        )
    });
    test_dir || file == "conftest.py" || source_stem(file).is_some()
}

/// For a test file name, the stem of the source file it tests:
/// `context_test.go`, `test_context.py`, `context.spec.ts` -> `context`.
fn source_stem(file: &str) -> Option<&str> {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    stem.strip_prefix("test_").or_else(|| {
        ["_test", ".test", "-test", ".spec", "-spec", "_spec"]
            .iter()
            .find_map(|suffix| stem.strip_suffix(suffix))
    })
}

/// Identifiers in the task that look like code rather than prose: `Run` or
/// `setup` is a word, `TestRun` and `test_run` are names.
fn code_identifiers(task: &str) -> BTreeSet<&str> {
    task.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| {
            let inner_upper = w.chars().skip(1).any(char::is_uppercase);
            let has_lower = w.chars().any(char::is_lowercase);
            w.trim_matches('_').contains('_') || (inner_upper && has_lower)
        })
        .collect()
}

/// The indexed source file a test file is named after, preferring the same
/// directory, then the shortest path.
fn counterpart(test_file: &str, indexed: &[String]) -> Option<String> {
    let (dir, file) = test_file.rsplit_once('/').unwrap_or(("", test_file));
    let stem = source_stem(file)?;
    let ext = file.rsplit_once('.')?.1;
    indexed
        .iter()
        .filter(|p| !is_test_path(p))
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            name.rsplit_once('.')
                .is_some_and(|(s, e)| e == ext && s.trim_matches('_') == stem)
        })
        .min_by_key(|p| {
            let same_dir = p.rsplit_once('/').map_or("", |(d, _)| d) == dir;
            (!same_dir, p.len(), (*p).clone())
        })
        .cloned()
}

/// Functions reached by calls from the tests a task names.
#[derive(Default)]
pub(super) struct Walk {
    /// Names of the test functions.
    pub tests: BTreeSet<String>,
    test_files: BTreeSet<String>,
    /// Symbol id -> number of calls from the nearest test. Non-test code only.
    pub depths: HashMap<String, i32>,
    /// The same functions in the order they were reached: (depth, name, file).
    order: Vec<(i32, String, String)>,
}

/// Follow resolved calls out of the test functions the task names.
pub(super) fn walk(db: &Database, task: &str, filter: &FilePatternFilter) -> Result<Walk> {
    let mut seeds: Vec<(String, String, String)> = Vec::new();
    for name in code_identifiers(task) {
        seeds.extend(
            db.callables_named(name)?
                .into_iter()
                .filter(|(_, _, file)| is_test_path(file)),
        );
    }
    // The same test name can exist in several files. If the task also names one
    // of those files, the others are not meant.
    if seeds
        .iter()
        .any(|(_, _, file)| task.contains(file.as_str()))
    {
        seeds.retain(|(_, _, file)| task.contains(file.as_str()));
    }
    let mut walk = Walk {
        tests: seeds.iter().map(|(_, name, _)| name.clone()).collect(),
        test_files: seeds.iter().map(|(_, _, file)| file.clone()).collect(),
        ..Default::default()
    };
    let mut seen: HashSet<String> = seeds.iter().map(|(id, _, _)| id.clone()).collect();
    let mut queue: VecDeque<(String, i32)> = seeds.into_iter().map(|(id, _, _)| (id, 0)).collect();
    while let Some((id, depth)) = queue.pop_front() {
        if depth == MAX_DEPTH || seen.len() >= MAX_VISITED {
            continue;
        }
        for (callee, name, file) in db.resolved_callees(&id)? {
            if !seen.insert(callee.clone()) {
                continue;
            }
            if !is_test_path(&file) && filter.matches(&file) {
                walk.depths.insert(callee.clone(), depth + 1);
                walk.order.push((depth + 1, name, file));
            }
            queue.push_back((callee, depth + 1));
        }
    }
    Ok(walk)
}

/// Non-test files exercised by the test functions the task names, best first.
/// Empty when the task names no indexed test function.
pub(super) fn code_under_test(
    db: &Database,
    task: &str,
    filter: &FilePatternFilter,
) -> Result<Vec<(String, SelectionReason)>> {
    let walk = walk(db, task, filter)?;
    if walk.tests.is_empty() {
        return Ok(Vec::new());
    }

    let mut out: Vec<(String, SelectionReason)> = Vec::new();
    let mut listed: HashSet<String> = HashSet::new();

    let indexed = db.get_indexed_files()?;
    for test_file in walk.test_files {
        if let Some(path) = counterpart(&test_file, &indexed) {
            if filter.matches(&path) && listed.insert(path.clone()) {
                out.push((path, SelectionReason::SameModule { symbol: test_file }));
            }
        }
    }

    // file -> (depth, functions reached at that depth, functions reached in
    // total, the first function reached)
    let mut reached: BTreeMap<String, (i32, usize, usize, String)> = BTreeMap::new();
    for (depth, name, file) in walk.order {
        let entry = reached.entry(file).or_insert((depth, 0, 0, name));
        entry.1 += usize::from(entry.0 == depth);
        entry.2 += 1;
    }
    let mut reached: Vec<_> = reached.into_iter().collect();
    reached
        .sort_by(|(path_a, a), (path_b, b)| (a.0, b.1, b.2, path_a).cmp(&(b.0, a.1, a.2, path_b)));
    for (path, (depth, _, _, callee)) in reached {
        if listed.insert(path.clone()) {
            out.push((path, SelectionReason::Calls { callee, depth }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_and_stems() {
        for p in [
            "a/context_test.go",
            "tests/auth.py",
            "test_x.py",
            "src/a.spec.ts",
            "tests/conftest.py",
        ] {
            assert!(is_test_path(p), "{p}");
        }
        for p in ["src/context.go", "src/latest.rs", "src/contest.py"] {
            assert!(!is_test_path(p), "{p}");
        }
        assert_eq!(source_stem("context_test.go"), Some("context"));
        assert_eq!(source_stem("test_auth.py"), Some("auth"));
        assert_eq!(source_stem("context.go"), None);
    }

    #[test]
    fn only_code_like_words_are_identifiers() {
        let ids = code_identifiers("Fix the HTTP Run setup: TestRun, test_auth and __init__ fail");
        assert_eq!(
            ids.into_iter().collect::<Vec<_>>(),
            ["TestRun", "test_auth"]
        );
    }

    #[test]
    fn counterpart_prefers_the_same_directory() {
        let files: Vec<String> = ["auth.py", "pkg/_auth.py", "pkg/auth.go", "tests/auth.py"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            counterpart("pkg/test_auth.py", &files).unwrap(),
            "pkg/_auth.py"
        );
        assert_eq!(
            counterpart("tests/test_auth.py", &files).unwrap(),
            "auth.py"
        );
        assert_eq!(counterpart("tests/test_other.py", &files), None);
    }

    #[test]
    fn ranks_counterpart_then_nearest_calls() {
        let dir = tempfile::TempDir::new().unwrap();
        let write = |p: &str, s: &str| std::fs::write(dir.path().join(p), s).unwrap();
        write("go.mod", "module x\n");
        write(
            "plugin_test.go",
            "package x\nfunc TestPluginLoads() { openStore() }\n",
        );
        write("plugin.go", "package x\nfunc unusedHere() {}\n");
        write("store.go", "package x\nfunc openStore() { readDisk() }\n");
        write("disk.go", "package x\nfunc readDisk() {}\n");
        write("other.go", "package x\nfunc unrelatedThing() {}\n");
        let mut ix = crate::index::Indexer::with_config(
            dir.path(),
            false,
            crate::walker::WalkerConfig::default(),
        )
        .unwrap();
        ix.index().unwrap();
        let filter = FilePatternFilter::all(dir.path());
        let ranked = |task: &str| -> Vec<String> {
            code_under_test(ix.database(), task, &filter)
                .unwrap()
                .into_iter()
                .map(|(p, _)| p)
                .collect()
        };
        assert_eq!(
            ranked("make TestPluginLoads pass"),
            ["plugin.go", "store.go", "disk.go"]
        );
        assert!(ranked("improve how openStore reads").is_empty());
        assert!(ranked("add caching").is_empty());
    }
}
