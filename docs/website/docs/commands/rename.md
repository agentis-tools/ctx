---
id: rename
title: ctx rename
sidebar_position: 18
---

# ctx rename

Plan a Go rename, and apply it only when every site is certain.

`ctx rename` is not in v0.5.0. It is on `main` and ships in the next release.

```bash
ctx rename parseHeader readHeader              # plan only
ctx rename Engine.Use Attach --apply           # write, if every site is certain
ctx rename store/disk.go:Open OpenDisk --json  # full site lists
```

The target is `Name`, `Type.Name`, or either prefixed with `path/file.go:`. If several
declarations match, the command lists them and exits 2.

## Tiers

| Tier | Meaning | With `--apply` | Exit |
|---|---|---|---|
| `apply` | Every site refers to the target | Written | 0 |
| `ask` | Some sites could refer to something else. They are listed | Nothing written | 1 |
| `refuse` | The rename would break the build or an outside contract | Nothing written | 1 |

Operational errors, such as an unknown target or an invalid name, exit 2.

## How it decides

ctx parses every `.go` file in the project, whatever its build tags, and classifies each
occurrence of the name. `vendor`, `testdata` and directories starting with `.` or `_` are
skipped, as the go tool skips them.

- **Functions** are certain as `Name` inside their package and as `pkg.Name` where the package
  is imported. If a file also declares the name as a variable, its uses are uncertain.
- **Methods** that share a name and signature with an interface in the project are renamed
  together with that interface and its other implementations. A call is certain when its
  argument count fits no other method or field of that name, in the project or its dependencies.
- **Interfaces outside the project** (`error`, `sort.Interface`, a dependency's) make the
  rename `refuse` when a method has the same name and signature.
- **SCIP:** after [`ctx scip import`](scip.md), compiler-resolved calls settle sites that would
  otherwise be uncertain. No index is needed otherwise.

To see the dependencies' methods, ctx runs `go list` with downloads turned off. If that fails,
because `go` is not installed or modules are missing, exported methods are at best `ask`.
Run `go mod download` first.

## What it does not do

- Change comments, strings, struct tags or templates. It reports how many comments and strings
  mention the name. Reflection and `text/template` call exported methods by name.
- See code outside the repository that uses an exported name.
- Rename types, fields, variables or packages, or languages other than Go.

Build and test after applying, as after any edit.
