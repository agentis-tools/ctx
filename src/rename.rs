//! `ctx rename`: plan a Go rename, and apply it only when every site is certain.
//!
//! A call graph is precise but incomplete, and plain text search is complete but
//! imprecise. A rename needs both, so the planner reads every Go file, finds
//! every identifier with the old name, and decides what each one refers to. The
//! result is one of three tiers:
//!
//! - **apply**: every site is known to refer to the target;
//! - **ask**: some sites could refer to something else, or the reverse. They are
//!   listed and nothing is written;
//! - **refuse**: the rename would break the build or a contract outside the
//!   module (an external interface, a name already in use).
//!
//! Go interfaces are satisfied structurally: a method belongs with every method
//! and interface entry of the same name and signature. Such a family is renamed
//! together or not at all.
//!
//! Calls answered by `ctx scip import` settle sites that syntax cannot.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use tree_sitter::{Node, Parser};

use crate::db::{Database, PROVENANCE_SCIP};
use crate::error::{CtxError, Result};
use crate::index::compute_hash;

/// Interface methods the standard library calls by name, for when the module's
/// dependencies cannot be listed.
const WELL_KNOWN: &[&str] = &[
    "Error",
    "String",
    "GoString",
    "Format",
    "Read",
    "Write",
    "Close",
    "Seek",
    "ReadAt",
    "WriteAt",
    "ReadFrom",
    "WriteTo",
    "ReadByte",
    "WriteByte",
    "ReadRune",
    "WriteString",
    "Len",
    "Less",
    "Swap",
    "Push",
    "Pop",
    "ServeHTTP",
    "Header",
    "WriteHeader",
    "Flush",
    "Hijack",
    "RoundTrip",
    "MarshalJSON",
    "UnmarshalJSON",
    "MarshalText",
    "UnmarshalText",
    "MarshalBinary",
    "UnmarshalBinary",
    "MarshalXML",
    "UnmarshalXML",
    "Scan",
    "Value",
    "Unwrap",
    "Is",
    "As",
    "Lock",
    "Unlock",
    "Set",
    "Get",
    "Done",
    "Err",
    "Deadline",
    "Timeout",
    "Temporary",
    "Addr",
    "Network",
    "Accept",
    "Open",
    "Stat",
    "Name",
    "Size",
    "Mode",
    "ModTime",
    "IsDir",
    "Sys",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Apply,
    Ask,
    Refuse,
}

/// One occurrence of the old name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Site {
    pub file: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based byte column.
    pub column: usize,
    /// What the site is, or why it is uncertain.
    pub note: String,
    #[serde(skip)]
    byte: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenamePlan {
    pub target: String,
    pub old_name: String,
    pub new_name: String,
    pub tier: Tier,
    /// Why the tier is not `apply`.
    pub reasons: Vec<String>,
    /// Sites that refer to the target.
    pub sites: Vec<Site>,
    /// Sites that might.
    pub uncertain: Vec<Site>,
    /// Things a compiler would not catch either.
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------- facts

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Signature {
    params: Vec<String>,
    results: Vec<String>,
    variadic: bool,
}

impl Signature {
    /// Could a call with `n` arguments fit? `None`: argument count unknown
    /// (`f(g())` can spread several results).
    fn accepts(&self, n: Option<usize>) -> bool {
        match n {
            None => true,
            Some(n) if self.variadic => n + 1 >= self.params.len(),
            Some(n) => n == self.params.len(),
        }
    }

    /// Same shape but spelled differently: possibly the same type through an
    /// alias or a type parameter.
    fn same_shape(&self, other: &Self) -> bool {
        self.params.len() == other.params.len() && self.results.len() == other.results.len()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// Package-level function.
    Func,
    Method {
        receiver: String,
        sig: Signature,
    },
    InterfaceMethod {
        interface: String,
        sig: Signature,
    },
    /// A struct field, by struct name.
    Field(String),
    /// Any other declaration: variable, constant, type, parameter, label.
    Other {
        package_level: bool,
    },
    /// Not qualified by anything: `N` or `N(..)`.
    Bare,
    /// `q.N` with `q` a plain identifier, or `expr.N` (`None`).
    Selector {
        qualifier: Option<String>,
        call: Option<Option<usize>>,
    },
    /// `N:` in a composite literal: a field name or a map key.
    LiteralKey,
}

#[derive(Debug, Clone)]
struct Occurrence {
    byte: usize,
    line: usize,
    column: usize,
    kind: Kind,
}

#[derive(Debug, Default)]
struct GoFile {
    path: String,
    dir: String,
    package: String,
    /// Import path -> local name (`None`: default).
    imports: Vec<(String, Option<String>)>,
    /// Occurrences of the old name.
    old: Vec<Occurrence>,
    /// Occurrences of the new name.
    new: Vec<Occurrence>,
    /// Names declared anywhere in the file other than as functions, methods or fields.
    locals: HashSet<String>,
    has_error: bool,
    hash: String,
    /// Mentions of the old name in strings and comments.
    mentions: usize,
    linkname: bool,
}

fn text<'a>(n: Node, src: &'a str) -> &'a str {
    &src[n.byte_range()]
}

fn parse(src: &str) -> Option<tree_sitter::Tree> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_go::LANGUAGE.into()).ok()?;
    parser.parse(src, None)
}

/// A type's text with packages, parameter names and spacing removed, and
/// built-in aliases unified, so that both sides of a contract compare equal.
fn normalize_type(n: Node, src: &str) -> String {
    match n.kind() {
        "qualified_type" => n
            .child_by_field_name("name")
            .map_or_else(String::new, |c| text(c, src).to_string()),
        "type_identifier" | "identifier" => match text(n, src) {
            "byte" => "uint8".into(),
            "rune" => "int32".into(),
            t => t.to_string(),
        },
        "interface_type" if n.named_child_count() == 0 => "any".into(),
        "parenthesized_type" => n
            .named_child(0)
            .map_or_else(String::new, |c| normalize_type(c, src)),
        "function_type" => {
            let s = signature(n, src);
            format!(
                "func({}{})({})",
                s.params.join(","),
                if s.variadic { "..." } else { "" },
                s.results.join(",")
            )
        }
        _ if n.child_count() == 0 => text(n, src).to_string(),
        _ => {
            let mut c = n.walk();
            let parts: Vec<_> = n.children(&mut c).map(|c| normalize_type(c, src)).collect();
            parts.join(" ")
        }
    }
}

fn parameter_types(list: Node, src: &str) -> (Vec<String>, bool) {
    let (mut out, mut variadic) = (Vec::new(), false);
    let mut cursor = list.walk();
    for p in list.named_children(&mut cursor) {
        let Some(ty) = p.child_by_field_name("type") else {
            continue;
        };
        let mut names = p.walk();
        let count = p.children_by_field_name("name", &mut names).count().max(1);
        variadic |= p.kind() == "variadic_parameter_declaration";
        for _ in 0..count {
            out.push(normalize_type(ty, src));
        }
    }
    (out, variadic)
}

fn signature(n: Node, src: &str) -> Signature {
    let (params, variadic) = n
        .child_by_field_name("parameters")
        .map_or_else(Default::default, |p| parameter_types(p, src));
    let results = match n.child_by_field_name("result") {
        Some(r) if r.kind() == "parameter_list" => parameter_types(r, src).0,
        Some(r) => vec![normalize_type(r, src)],
        None => Vec::new(),
    };
    Signature {
        params,
        results,
        variadic,
    }
}

/// The base type name of a method receiver: `(e *Engine[T])` -> `Engine`.
fn receiver_name(method: Node, src: &str) -> String {
    let mut n = match method
        .child_by_field_name("receiver")
        .and_then(|r| r.named_child(0))
        .and_then(|p| p.child_by_field_name("type"))
    {
        Some(n) => n,
        None => return String::new(),
    };
    loop {
        let next = match n.kind() {
            "pointer_type" | "parenthesized_type" => n.named_child(0),
            "generic_type" => n.child_by_field_name("type"),
            _ => None,
        };
        match next {
            Some(c) => n = c,
            None => return text(n, src).to_string(),
        }
    }
}

/// The name of the type declaration around `n`.
fn enclosing_type(n: Node, src: &str) -> String {
    let mut p = n.parent();
    while let Some(q) = p {
        if q.kind() == "type_spec" {
            return q
                .child_by_field_name("name")
                .map_or_else(String::new, |c| text(c, src).to_string());
        }
        p = q.parent();
    }
    String::new()
}

fn is_field(parent: Node, field: &str, n: Node) -> bool {
    let mut c = parent.walk();
    let found = parent
        .children_by_field_name(field, &mut c)
        .any(|x| x.id() == n.id());
    found
}

/// Number of arguments of a call, or `None` when one argument is itself a call
/// or a spread and may stand for several.
fn argument_count(call: Node) -> Option<usize> {
    let args = call.child_by_field_name("arguments")?;
    let mut c = args.walk();
    let list: Vec<_> = args
        .named_children(&mut c)
        .filter(|a| a.kind() != "comment")
        .collect();
    match list.as_slice() {
        [one] if one.kind() == "call_expression" => None,
        _ if list.iter().any(|a| a.kind() == "variadic_argument") => None,
        _ => Some(list.len()),
    }
}

/// Whether an identifier introduces a new non-function name.
fn declares(n: Node, p: Node) -> bool {
    match p.kind() {
        "parameter_declaration"
        | "variadic_parameter_declaration"
        | "type_parameter_declaration"
        | "var_spec"
        | "const_spec"
        | "type_spec"
        | "type_alias" => is_field(p, "name", n),
        "labeled_statement" => true,
        "type_switch_statement" => is_field(p, "alias", n),
        "expression_list" => p.parent().is_some_and(|g| {
            let decl = match g.kind() {
                "short_var_declaration" | "range_clause" | "receive_statement" => {
                    is_field(g, "left", p)
                }
                "type_switch_statement" => is_field(g, "alias", p),
                _ => false,
            };
            decl
        }),
        _ => false,
    }
}

fn classify(n: Node, src: &str) -> Kind {
    let Some(p) = n.parent() else {
        return Kind::Bare;
    };
    match p.kind() {
        "function_declaration" if is_field(p, "name", n) => return Kind::Func,
        "method_declaration" if is_field(p, "name", n) => {
            return Kind::Method {
                receiver: receiver_name(p, src),
                sig: signature(p, src),
            }
        }
        "method_elem" | "method_spec" if is_field(p, "name", n) => {
            return Kind::InterfaceMethod {
                interface: enclosing_type(p, src),
                sig: signature(p, src),
            }
        }
        "field_declaration" if is_field(p, "name", n) => {
            return Kind::Field(enclosing_type(p, src))
        }
        // An embedded type is also a field with the type's name.
        "field_declaration"
            if n.kind() == "type_identifier" && p.child_by_field_name("name").is_none() =>
        {
            return Kind::Field(enclosing_type(p, src))
        }
        "selector_expression" if is_field(p, "field", n) => {
            let operand = p.child_by_field_name("operand");
            let qualifier = operand
                .filter(|o| o.kind() == "identifier")
                .map(|o| text(o, src).to_string());
            // look through parentheses and explicit type arguments
            let (mut callee, mut outer) = (p, p.parent());
            while let Some(o) = outer.filter(|o| {
                matches!(
                    o.kind(),
                    "parenthesized_expression" | "type_instantiation_expression"
                )
            }) {
                callee = o;
                outer = o.parent();
            }
            let call = outer
                .filter(|o| o.kind() == "call_expression" && is_field(*o, "function", callee))
                .map(argument_count);
            return Kind::Selector { qualifier, call };
        }
        "qualified_type" if is_field(p, "name", n) => {
            return Kind::Selector {
                qualifier: p
                    .child_by_field_name("package")
                    .map(|q| text(q, src).to_string()),
                call: None,
            }
        }
        // keyed_element: (literal_element (identifier)) ":" (literal_element ..)
        "literal_element" => {
            if let Some(k) = p.parent().filter(|k| k.kind() == "keyed_element") {
                if k.named_child(0).is_some_and(|f| f.id() == p.id()) {
                    return Kind::LiteralKey;
                }
            }
        }
        _ => {}
    }
    if declares(n, p) {
        let mut a = p.parent();
        let mut package_level = matches!(
            p.kind(),
            "var_spec" | "const_spec" | "type_spec" | "type_alias"
        );
        while let Some(x) = a {
            package_level &= !matches!(x.kind(), "block" | "func_literal");
            a = x.parent();
        }
        return Kind::Other { package_level };
    }
    Kind::Bare
}

/// Read one file's facts about `old` and `new`.
fn scan(path: &str, src: &str, old: &str, new: &str) -> Option<GoFile> {
    let tree = parse(src)?;
    let mut f = GoFile {
        path: path.to_string(),
        dir: path.rsplit_once('/').map_or("", |(d, _)| d).to_string(),
        has_error: tree.root_node().has_error(),
        hash: compute_hash(src),
        ..Default::default()
    };
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "package_clause" => {
                if let Some(c) = n.named_child(0) {
                    f.package = text(c, src).to_string();
                }
                continue;
            }
            "import_spec" => {
                let path = n
                    .child_by_field_name("path")
                    .map(|p| text(p, src).trim_matches(['"', '`']).to_string());
                let name = n
                    .child_by_field_name("name")
                    .map(|a| text(a, src).to_string());
                if let Some(path) = path {
                    f.imports.push((path, name));
                }
                continue;
            }
            "comment" => {
                let t = text(n, src);
                if has_word(t, old) {
                    f.mentions += 1;
                    f.linkname |= t.starts_with("//go:linkname") || t.starts_with("//export");
                }
                continue;
            }
            "interpreted_string_literal" | "raw_string_literal" => {
                f.mentions += usize::from(has_word(text(n, src), old));
                continue;
            }
            "identifier" | "field_identifier" | "type_identifier" | "label_name" => {
                let t = text(n, src);
                let parent = n.parent();
                if parent.is_some_and(|p| declares(n, p)) {
                    f.locals.insert(t.to_string());
                }
                if t == old || t == new {
                    let occurrence = Occurrence {
                        byte: n.start_byte(),
                        line: n.start_position().row + 1,
                        column: n.start_position().column + 1,
                        kind: classify(n, src),
                    };
                    if t == old {
                        f.old.push(occurrence);
                    } else {
                        f.new.push(occurrence);
                    }
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        stack.extend(n.children(&mut c));
    }
    f.old.sort_by_key(|o| o.byte);
    Some(f)
}

fn has_word(haystack: &str, word: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    haystack.match_indices(word).any(|(i, _)| {
        !haystack[..i].chars().next_back().is_some_and(is_word)
            && !haystack[i + word.len()..]
                .chars()
                .next()
                .is_some_and(is_word)
    })
}

// ---------------------------------------------------------------- repository

/// Go files under `root`, skipping vendored code and what the go tool ignores.
fn go_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // file_type() does not follow links, so a link cannot lead outside
            let Ok(ty) = e.file_type() else { continue };
            if ty.is_dir() {
                if !name.starts_with(['.', '_']) && name != "vendor" && name != "testdata" {
                    stack.push(e.path());
                }
            } else if ty.is_file() && name.ends_with(".go") {
                out.push(e.path());
            }
        }
    }
    out.sort();
    out
}

/// Import path of a package directory, from the nearest `go.mod`.
fn import_path(root: &Path, dir: &str) -> Option<String> {
    let mut at = root.join(dir);
    let mut below: Vec<String> = Vec::new();
    loop {
        if let Ok(m) = std::fs::read_to_string(at.join("go.mod")) {
            let module = m
                .lines()
                .find_map(|l| l.trim().strip_prefix("module "))?
                .split("//")
                .next()?
                .trim()
                .trim_matches('"')
                .to_string();
            below.reverse();
            return Some(
                std::iter::once(module)
                    .chain(below)
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
        if at == root {
            return None;
        }
        below.push(at.file_name()?.to_string_lossy().into_owned());
        at = at.parent()?.to_path_buf();
    }
}

/// Method-like declarations of `name` in the module's dependencies and the
/// standard library. `None`: the dependencies could not be listed.
fn external_declarations(root: &Path, name: &str) -> Option<Vec<(String, Kind)>> {
    let mut modules: Vec<PathBuf> = vec![root.to_path_buf()];
    modules.extend(
        walk_modules(root)
            .into_iter()
            .filter(|m| m.as_path() != root),
    );
    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut listed = false;
    for m in modules {
        if !m.join("go.mod").exists() {
            continue;
        }
        // Lists packages; builds nothing. GOPROXY=off also rules out downloads.
        let out = Command::new("go")
            .args(["list", "-e", "-deps", "-test", "-f", "{{.Dir}}", "./..."])
            .current_dir(&m)
            .env("GOPROXY", "off")
            .env("GOFLAGS", "")
            .output()
            .ok()?;
        // Unresolved imports mean the list has holes.
        if !out.status.success() || !out.stderr.is_empty() {
            return None;
        }
        listed = true;
        dirs.extend(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| !l.is_empty())
                .map(PathBuf::from),
        );
    }
    if !listed {
        return None;
    }
    let canonical = root.canonicalize().ok()?;
    let mut found = Vec::new();
    for dir in dirs {
        let vendored = dir.components().any(|c| c.as_os_str() == "vendor");
        if (dir.starts_with(&canonical) || dir.starts_with(root)) && !vendored {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".go") || file.ends_with("_test.go") {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            if !has_word(&src, name) {
                continue;
            }
            let Some(facts) = scan(&file, &src, name, "") else {
                continue;
            };
            let package = facts.package;
            found.extend(
                facts
                    .old
                    .into_iter()
                    .filter(|o| {
                        matches!(
                            o.kind,
                            Kind::Method { .. } | Kind::InterfaceMethod { .. } | Kind::Field(_)
                        )
                    })
                    .map(|o| (package.clone(), o.kind)),
            );
        }
    }
    Some(found)
}

fn walk_modules(root: &Path) -> Vec<PathBuf> {
    let dirs: BTreeSet<PathBuf> = go_files(root)
        .iter()
        .filter_map(|f| f.parent().map(Path::to_path_buf))
        .collect();
    let mut out = BTreeSet::new();
    for d in dirs {
        let mut at = Some(d.as_path());
        while let Some(p) = at {
            if p.join("go.mod").exists() {
                out.insert(p.to_path_buf());
                break;
            }
            if p == root {
                break;
            }
            at = p.parent();
        }
    }
    out.into_iter().collect()
}

// ---------------------------------------------------------------- planning

/// What an imported SCIP index says a call on a given line refers to.
/// `None` value: outside the repository.
type ScipAnswers = HashMap<(String, usize), BTreeSet<Option<(String, usize)>>>;

fn scip_answers(db: &Database, name: &str, files: &[GoFile]) -> Result<ScipAnswers> {
    let precise = db.edges_with_provenance(PROVENANCE_SCIP)?;
    let mut out = ScipAnswers::new();
    if precise.is_empty() {
        return Ok(out);
    }
    let hashes = db.file_hashes()?;
    let fresh: HashSet<&str> = files
        .iter()
        .filter(|f| hashes.get(&f.path) == Some(&f.hash))
        .map(|f| f.path.as_str())
        .collect();
    let spans: HashMap<_, _> = db
        .callable_spans()?
        .into_iter()
        .map(|s| (s.id, (s.file_path, s.line_start as usize)))
        .collect();
    let mut open: HashSet<(String, usize)> = HashSet::new();
    for e in db.call_edges_for_judging()? {
        if e.target_name.rsplit('.').next() != Some(name) || !fresh.contains(e.source_file.as_str())
        {
            continue;
        }
        let key = (e.source_file, e.line as usize);
        let target = match e.target_id {
            None => None,
            Some(id) => match spans.get(&id) {
                Some(s) if fresh.contains(s.0.as_str()) => Some(s.clone()),
                _ => {
                    open.insert(key);
                    continue;
                }
            },
        };
        if precise.contains(&e.edge_id) {
            out.entry(key).or_default().insert(target);
        } else {
            open.insert(key);
        }
    }
    // One unanswered call on the line leaves the line open.
    out.retain(|k, _| !open.contains(k));
    Ok(out)
}

/// The declaration being renamed.
struct Target {
    file: usize,
    occurrence: usize,
}

fn describe(f: &GoFile, o: &Occurrence, name: &str) -> String {
    let what = match &o.kind {
        Kind::Method { receiver, .. } => format!("{receiver}.{name}"),
        Kind::InterfaceMethod { interface, .. } => format!("{interface}.{name}"),
        _ => name.to_string(),
    };
    format!("{}:{}: {what}", f.path, o.line)
}

/// `Name`, `Type.Name`, or either prefixed with `path/file.go:`.
fn find_target(files: &[GoFile], spec: &str, name: &str) -> Result<Target> {
    let (file, symbol) = match spec.rsplit_once(':') {
        Some((f, s)) => (Some(f), s),
        None => (None, spec),
    };
    let receiver = symbol.rsplit_once('.').map(|(r, _)| r);
    let mut hits = Vec::new();
    for (i, f) in files.iter().enumerate() {
        if file.is_some_and(|want| want != f.path) {
            continue;
        }
        for (j, o) in f.old.iter().enumerate() {
            let matches = match (&o.kind, receiver) {
                (Kind::Func, None) => true,
                (Kind::Method { receiver: r, .. }, Some(want)) => r == want,
                (Kind::InterfaceMethod { interface, .. }, Some(want)) => interface == want,
                (Kind::Method { .. } | Kind::InterfaceMethod { .. }, None) => true,
                _ => false,
            };
            if matches {
                hits.push(Target {
                    file: i,
                    occurrence: j,
                });
            }
        }
    }
    match hits.len() {
        1 => Ok(hits.remove(0)),
        0 => Err(CtxError::Other(format!(
            "no Go function or method matches '{spec}'"
        ))),
        _ => {
            let list: Vec<_> = hits
                .iter()
                .map(|t| {
                    format!(
                        "  {}",
                        describe(&files[t.file], &files[t.file].old[t.occurrence], name)
                    )
                })
                .collect();
            Err(CtxError::Other(format!(
                "'{spec}' is ambiguous; use Type.{name} or path/file.go:{name}:\n{}",
                list.join("\n")
            )))
        }
    }
}

fn valid_identifier(s: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "type",
        "var",
        "_",
    ];
    s.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&s)
}

fn exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

struct Planner<'a> {
    files: &'a [GoFile],
    sites: BTreeSet<Site>,
    uncertain: BTreeSet<Site>,
    ask: BTreeSet<String>,
    refuse: BTreeSet<String>,
}

impl Planner<'_> {
    fn site(f: &GoFile, o: &Occurrence, note: &str) -> Site {
        Site {
            file: f.path.clone(),
            line: o.line,
            column: o.column,
            note: note.to_string(),
            byte: o.byte,
        }
    }
    fn certain(&mut self, f: &GoFile, o: &Occurrence, note: &str) {
        self.sites.insert(Self::site(f, o, note));
    }
    fn unsure(&mut self, f: &GoFile, o: &Occurrence, note: &str) {
        self.uncertain.insert(Self::site(f, o, note));
    }

    /// A package-level function: callable only as `N` inside its package or as
    /// `pkg.N` where the package is imported.
    fn plan_function(&mut self, root: &Path, target: &Target, name: &str, new: &str) {
        let files = self.files;
        let home = &files[target.file];
        let import = import_path(root, &home.dir);
        if import.is_none() {
            self.ask
                .insert("no go.mod found, so uses from other packages cannot be told apart".into());
        }
        for (i, f) in files.iter().enumerate() {
            let same_package = f.dir == home.dir && f.package == home.package;
            let mut names: HashSet<&str> = HashSet::new();
            let mut dot = false;
            for (path, alias) in &f.imports {
                if Some(path) == import.as_ref() {
                    match alias.as_deref() {
                        Some(".") => dot = true,
                        Some(a) => {
                            names.insert(a);
                        }
                        None => {
                            names.insert(home.package.as_str());
                        }
                    }
                }
            }
            for (j, o) in f.old.iter().enumerate() {
                match &o.kind {
                    Kind::Func if i == target.file && j == target.occurrence => {
                        self.certain(f, o, "definition")
                    }
                    // Same function under another build tag.
                    Kind::Func if same_package => self.unsure(f, o, "second definition"),
                    Kind::Bare | Kind::LiteralKey if same_package || dot => {
                        if matches!(o.kind, Kind::LiteralKey) {
                            self.unsure(f, o, "field name or map key")
                        } else if f.locals.contains(name) {
                            self.unsure(f, o, "the file also declares this name locally")
                        } else {
                            self.certain(f, o, "use")
                        }
                    }
                    Kind::Selector {
                        qualifier: Some(q), ..
                    } if names.contains(q.as_str()) => {
                        if f.locals.contains(q) {
                            self.unsure(f, o, "the package name is also a local variable here")
                        } else {
                            self.certain(f, o, "use")
                        }
                    }
                    _ => {}
                }
            }
            // Anything that already has the new name where the function is visible.
            let clash = f.new.iter().find(|o| match &o.kind {
                Kind::Func | Kind::Bare | Kind::Other { .. } => same_package || dot,
                _ => false,
            });
            if let Some(o) = clash {
                self.refuse
                    .insert(format!("'{new}' is already used at {}:{}", f.path, o.line));
            }
            if (same_package || dot)
                && f.imports.iter().any(|(p, a)| {
                    a.as_deref()
                        .unwrap_or_else(|| p.rsplit('/').next().unwrap_or(p))
                        == new
                })
            {
                self.refuse
                    .insert(format!("'{new}' is an imported package in {}", f.path));
            }
        }
        let outside = self.sites.iter().any(|s| {
            files
                .iter()
                .find(|f| f.path == s.file)
                .is_some_and(|f| f.dir != home.dir || f.package != home.package)
        });
        if outside && !exported(new) {
            self.refuse.insert(format!(
                "other packages use it, and '{new}' would not be exported"
            ));
        }
    }

    fn plan_method(
        &mut self,
        target: &Target,
        name: &str,
        new: &str,
        external: Option<&[(String, Kind)]>,
        scip: &ScipAnswers,
    ) {
        let files = self.files;
        let home = &files[target.file];
        let decl = &home.old[target.occurrence];
        let (Kind::Method { sig, .. } | Kind::InterfaceMethod { sig, .. }) = &decl.kind else {
            return;
        };
        // An unexported method can only satisfy interfaces of its own package.
        let reachable = |f: &GoFile| exported(name) || f.dir == home.dir;
        let all = || {
            files
                .iter()
                .enumerate()
                .filter(|(_, f)| reachable(f))
                .flat_map(|(i, f)| f.old.iter().enumerate().map(move |(j, o)| (i, j, f, o)))
        };

        // 1. The family: coupled through an in-repo interface, or the target alone.
        let coupled = all().any(
            |(_, _, _, o)| matches!(&o.kind, Kind::InterfaceMethod { sig: s, .. } if s == sig),
        );
        let mut family: HashSet<(usize, usize)> = HashSet::new();
        let mut others: Vec<Option<&Signature>> = Vec::new();
        let mut receivers: BTreeSet<(&str, &str)> = BTreeSet::new();
        for (i, j, f, o) in all() {
            let is_target = i == target.file && j == target.occurrence;
            match &o.kind {
                Kind::Method { sig: s, .. } | Kind::InterfaceMethod { sig: s, .. } => {
                    if is_target || (coupled && s == sig) {
                        family.insert((i, j));
                        self.certain(
                            f,
                            o,
                            if is_target {
                                "definition"
                            } else {
                                "same contract"
                            },
                        );
                        if let Kind::Method { receiver: r, .. }
                        | Kind::InterfaceMethod { interface: r, .. } = &o.kind
                        {
                            receivers.insert((f.dir.as_str(), r.as_str()));
                        }
                    } else {
                        if s != sig
                            && s.same_shape(sig)
                            && (matches!(o.kind, Kind::InterfaceMethod { .. }) || coupled)
                        {
                            self.ask.insert(format!(
                                "{} has the same shape but differently spelled types; if they are the same types, it must be renamed too",
                                describe(f, o, name)
                            ));
                        }
                        others.push(Some(s));
                    }
                }
                Kind::Field(_) => others.push(None),
                _ => {}
            }
        }

        // 2. Contracts outside the repository.
        match external {
            None if exported(name) => {
                self.ask.insert(
                    "dependencies could not be listed (needs `go` and downloaded modules), so calls on external types cannot be ruled out".into(),
                );
                if WELL_KNOWN.contains(&name) {
                    self.refuse.insert(format!(
                        "'{name}' is a method name standard library interfaces use"
                    ));
                }
                others.push(None);
            }
            None => {}
            Some(list) => {
                for (package, kind) in list.iter().filter(|_| exported(name)) {
                    match kind {
                        Kind::InterfaceMethod { interface, sig: s } if s == sig => {
                            self.refuse.insert(format!(
                                "{package}.{interface} requires a method with this name and signature"
                            ));
                        }
                        Kind::Method { receiver, sig: s } if s == sig && coupled => {
                            self.refuse.insert(format!(
                                "{package}.{receiver} may satisfy the same interface and cannot be renamed"
                            ));
                        }
                        Kind::Method { sig: s, .. } | Kind::InterfaceMethod { sig: s, .. } => {
                            others.push(Some(s))
                        }
                        _ => others.push(None),
                    }
                }
            }
        }

        // 3. Uses.
        for (_, _, f, o) in all() {
            let Kind::Selector { qualifier, call } = &o.kind else {
                continue;
            };
            let is_package = qualifier.as_ref().is_some_and(|q| {
                !f.locals.contains(q)
                    && f.imports.iter().any(|(p, a)| match a {
                        Some(a) => a == q,
                        None => default_package_name(p, files) == *q,
                    })
            });
            if is_package {
                continue;
            }
            if let Some(answers) = call.and(scip.get(&(f.path.clone(), o.line))) {
                let hits = answers
                    .iter()
                    .filter(|a| {
                        a.as_ref().is_some_and(|(file, line)| {
                            family.iter().any(|&(i, j)| {
                                files[i].path == *file && files[i].old[j].line == *line
                            })
                        })
                    })
                    .count();
                if hits == answers.len() {
                    self.certain(f, o, "use (compiler-resolved)");
                    continue;
                } else if hits == 0 {
                    continue;
                }
            }
            let args = call.flatten();
            if call.is_some() && !sig.accepts(args) {
                continue;
            }
            let rival = others.iter().any(|s| match (s, call) {
                (Some(s), Some(_)) => s.accepts(args),
                _ => true,
            });
            if rival {
                self.unsure(f, o, "could be another type's method or field");
            } else {
                self.certain(f, o, "use");
            }
        }

        // 4. The new name.
        for f in files.iter().filter(|f| reachable(f)) {
            for o in &f.new {
                let taken = match &o.kind {
                    Kind::Method { receiver: r, .. }
                    | Kind::InterfaceMethod { interface: r, .. }
                    | Kind::Field(r) => receivers.contains(&(f.dir.as_str(), r.as_str())),
                    _ => false,
                };
                if taken {
                    self.refuse.insert(format!(
                        "'{new}' already exists on the same type at {}:{}",
                        f.path, o.line
                    ));
                }
            }
        }
        if exported(name) && !exported(new) {
            let elsewhere = self
                .sites
                .iter()
                .any(|s| s.file.rsplit_once('/').map_or("", |(d, _)| d) != home.dir);
            if elsewhere {
                self.refuse.insert(format!(
                    "other packages use it, and '{new}' would not be exported"
                ));
            }
        }
    }
}

/// The name a package is used under when imported without an alias.
fn default_package_name(path: &str, files: &[GoFile]) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    // an in-repo package may be named differently from its directory
    files
        .iter()
        .find(|f| !f.dir.is_empty() && path.ends_with(&f.dir) && !f.package.ends_with("_test"))
        .map(|f| f.package.clone())
        .unwrap_or_else(|| {
            let major = last
                .strip_prefix('v')
                .is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()));
            let base = if major {
                path.rsplit('/').nth(1).unwrap_or(last)
            } else {
                last
            };
            // gopkg.in/yaml.v3, go-isatty
            let base = base.split(".v").next().unwrap_or(base);
            base.strip_prefix("go-").unwrap_or(base).to_string()
        })
}

/// Plan renaming `target` to `new_name` in the Go code under `root`.
pub fn plan(
    root: &Path,
    db: Option<&Database>,
    target: &str,
    new_name: &str,
) -> Result<RenamePlan> {
    let symbol = target.rsplit_once(':').map_or(target, |(_, s)| s);
    let old_name = symbol.rsplit('.').next().unwrap_or(symbol).to_string();
    if !valid_identifier(new_name) {
        return Err(CtxError::Other(format!(
            "'{new_name}' is not a valid Go identifier"
        )));
    }
    if old_name == new_name {
        return Err(CtxError::Other("the new name is the old name".into()));
    }
    let mut files = Vec::new();
    for path in go_files(root) {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let src = std::fs::read_to_string(&path)?;
        files.extend(scan(&rel, &src, &old_name, new_name));
    }
    let t = find_target(&files, target, &old_name)?;
    let is_function = files[t.file].old[t.occurrence].kind == Kind::Func;
    let mut p = Planner {
        files: &files,
        sites: BTreeSet::new(),
        uncertain: BTreeSet::new(),
        ask: BTreeSet::new(),
        refuse: BTreeSet::new(),
    };
    if is_function {
        if matches!(old_name.as_str(), "main" | "init") {
            p.refuse
                .insert(format!("the Go runtime calls '{old_name}' by name"));
        }
        p.plan_function(root, &t, &old_name, new_name);
    } else {
        let external = exported(&old_name)
            .then(|| external_declarations(root, &old_name))
            .flatten();
        let scip = match db {
            Some(db) => scip_answers(db, &old_name, &files)?,
            None => ScipAnswers::new(),
        };
        p.plan_method(&t, &old_name, new_name, external.as_deref(), &scip);
    }
    for f in &files {
        if f.has_error && !f.old.is_empty() {
            p.ask.insert(format!("{} does not parse cleanly", f.path));
        }
        if f.linkname {
            p.ask.insert(format!(
                "{} names it in a linkname or export directive",
                f.path
            ));
        }
    }
    let mut notes = Vec::new();
    let mentions: usize = files.iter().map(|f| f.mentions).sum();
    if mentions > 0 {
        notes.push(format!(
            "{mentions} comments or strings mention '{old_name}'; they are not changed"
        ));
    }
    if exported(&old_name) {
        notes.push("the name is exported: code outside this repository may use it".into());
    }
    if !p.uncertain.is_empty() {
        p.ask.insert(format!(
            "{} sites could not be attributed",
            p.uncertain.len()
        ));
    }
    let tier = if !p.refuse.is_empty() {
        Tier::Refuse
    } else if !p.ask.is_empty() {
        Tier::Ask
    } else {
        Tier::Apply
    };
    let target = describe(&files[t.file], &files[t.file].old[t.occurrence], &old_name);
    Ok(RenamePlan {
        target,
        old_name,
        new_name: new_name.to_string(),
        tier,
        reasons: p.refuse.into_iter().chain(p.ask).collect(),
        sites: p.sites.into_iter().collect(),
        uncertain: p.uncertain.into_iter().collect(),
        notes,
    })
}

/// Write an `apply`-tier plan. Every edit is checked against the file before
/// anything is written. Returns the number of files changed.
pub fn apply(root: &Path, plan: &RenamePlan) -> Result<usize> {
    if plan.tier != Tier::Apply {
        return Err(CtxError::Other(
            "only a plan in the apply tier can be written".into(),
        ));
    }
    let mut by_file: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for s in &plan.sites {
        by_file.entry(&s.file).or_default().push(s.byte);
    }
    let mut edited = Vec::new();
    for (file, mut bytes) in by_file {
        let path = crate::walker::secure_file_path(root, Path::new(file))?;
        let mut src = std::fs::read_to_string(&path)?;
        bytes.sort_unstable();
        for b in bytes.into_iter().rev() {
            let end = b + plan.old_name.len();
            if src.get(b..end) != Some(plan.old_name.as_str()) {
                return Err(CtxError::Other(format!(
                    "{file} changed while planning; nothing was written"
                )));
            }
            src.replace_range(b..end, &plan.new_name);
        }
        edited.push((path, src));
    }
    for (path, src) in &edited {
        std::fs::write(path, src)?;
    }
    Ok(edited.len())
}
