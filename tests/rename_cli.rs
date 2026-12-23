//! End-to-end tests for `ctx rename` on small Go modules.
//!
//! Without `go` on PATH the planner cannot list dependencies and moves methods
//! to a more careful tier, so method tests use unexported names, which no other
//! package can reach.

use std::path::Path;
use std::process::{Command, Output};

fn write(dir: &Path, path: &str, body: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn module(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    write(dir.path(), "go.mod", "module example.com/m\n\ngo 1.20\n");
    for (p, body) in files {
        write(dir.path(), p, body);
    }
    dir
}

fn rename(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ctx"))
        .arg("rename")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Exit code and the plan.
fn plan(dir: &Path, args: &[&str]) -> (i32, serde_json::Value) {
    let args: Vec<&str> = args.iter().copied().chain(["--json"]).collect();
    let out = rename(dir, &args);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code().unwrap(), v["data"]["plan"].clone())
}

#[test]
fn renames_a_function_across_packages_and_nothing_else() {
    let dir = module(&[
        ("store/a.go", "package store\n\n// Open opens.\nfunc Open(p string) {}\n\ntype T struct{ Open int }\n"),
        ("store/b.go", "package store\n\nfunc reopen() { Open(\"x\"); f := Open; f(\"y\") }\n"),
        ("other/o.go", "package other\n\nfunc Open() {}\n\nfunc use() { Open() }\n"),
        ("main.go", "package main\n\nimport s \"example.com/m/store\"\nimport \"example.com/m/other\"\n\nfunc main() { s.Open(\"z\"); _ = other.X; var t s.T; t.Open = 1 }\n"),
    ]);
    let d = dir.path();
    let (code, p) = plan(d, &["store/a.go:Open", "OpenDisk"]);
    assert_eq!((code, p["tier"].as_str()), (0, Some("apply")), "{p}");
    assert_eq!(p["sites"].as_array().unwrap().len(), 4, "{p}");
    assert!(
        !read(d, "store/a.go").contains("OpenDisk"),
        "a plan writes nothing"
    );

    let out = rename(d, &["store/a.go:Open", "OpenDisk", "--apply"]);
    assert_eq!(out.status.code(), Some(0));
    let a = read(d, "store/a.go");
    assert!(
        a.contains("func OpenDisk(p string)") && a.contains("struct{ Open int }"),
        "{a}"
    );
    assert!(a.contains("// Open opens."), "comments stay: {a}");
    assert!(read(d, "store/b.go").contains("OpenDisk(\"x\"); f := OpenDisk;"));
    let m = read(d, "main.go");
    assert!(
        m.contains("s.OpenDisk(\"z\")") && m.contains("t.Open = 1"),
        "{m}"
    );
    assert!(!read(d, "other/o.go").contains("OpenDisk"));
}

#[test]
fn methods_sharing_an_interface_are_renamed_together() {
    let dir = module(&[(
        "a.go",
        "package m\n\ntype runner interface{ run(n int) error }\ntype a struct{}\ntype b struct{}\n\nfunc (a) run(n int) error { return nil }\nfunc (*b) run(count int) error { return nil }\nfunc go1(r runner) { r.run(1) }\n",
    )]);
    let (code, p) = plan(dir.path(), &["a.run", "start"]);
    assert_eq!((code, p["tier"].as_str()), (0, Some("apply")), "{p}");
    assert_eq!(p["sites"].as_array().unwrap().len(), 4, "{p}");
}

#[test]
fn unattributable_calls_are_listed_and_never_written() {
    let dir = module(&[(
        "a.go",
        "package m\n\ntype a struct{}\ntype b struct{}\n\nfunc (a) run() {}\nfunc (b) run() {}\nfunc use(x a, y b) { x.run(); y.run() }\n",
    )]);
    let before = read(dir.path(), "a.go");
    let (code, p) = plan(dir.path(), &["a.run", "start", "--apply"]);
    assert_eq!((code, p["tier"].as_str()), (1, Some("ask")), "{p}");
    assert_eq!(p["uncertain"].as_array().unwrap().len(), 2, "{p}");
    assert_eq!(read(dir.path(), "a.go"), before);
}

#[test]
fn argument_count_separates_same_named_methods() {
    let dir = module(&[(
        "a.go",
        "package m\n\ntype a struct{}\ntype b struct{}\n\nfunc (a) run() {}\nfunc (b) run(n int) {}\nfunc use(x a, y b) { x.run(); y.run(1) }\n",
    )]);
    let (_, p) = plan(dir.path(), &["a.run", "start"]);
    assert_eq!(p["tier"], "apply", "{p}");
    assert_eq!(p["sites"].as_array().unwrap().len(), 2, "{p}");
}

#[test]
fn refuses_names_in_use_and_lost_exports() {
    let dir = module(&[
        ("s/a.go", "package s\n\nfunc Open() {}\nfunc Close() {}\n"),
        (
            "main.go",
            "package main\n\nimport \"example.com/m/s\"\n\nfunc main() { s.Open() }\n",
        ),
    ]);
    for new in ["Close", "open"] {
        let (code, p) = plan(dir.path(), &["Open", new]);
        assert_eq!(
            (code, p["tier"].as_str()),
            (1, Some("refuse")),
            "{new}: {p}"
        );
    }
}

#[test]
fn local_shadowing_is_not_guessed_at() {
    let dir = module(&[(
        "a.go",
        "package m\n\nfunc size() int { return 1 }\nfunc f() int { size := size(); return size }\n",
    )]);
    let (_, p) = plan(dir.path(), &["size", "length"]);
    assert_eq!(p["tier"], "ask", "{p}");
}

#[test]
fn bad_targets_and_names_are_operational_errors() {
    let dir = module(&[(
        "a.go",
        "package m\n\ntype a struct{}\ntype b struct{}\n\nfunc (a) run() {}\nfunc (b) run() {}\n",
    )]);
    for (args, message) in [
        (["run", "start"], "ambiguous"),
        (["missing", "start"], "no Go function"),
        (["a.run", "func"], "not a valid Go identifier"),
    ] {
        let out = rename(dir.path(), &args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(message),
            "{args:?}"
        );
    }
}
