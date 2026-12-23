//! `ctx rename`: plan and apply Go renames (see `ctx::rename`).

use ctx::error::Result;
use ctx::exit::Outcome;
use ctx::rename::{apply as write_plan, plan, RenamePlan, Site, Tier};

/// Sites printed per list in the human output; `--json` has them all.
const MAX_LISTED: usize = 40;

pub fn run_rename(target: &str, new_name: &str, apply: bool, json: bool) -> Result<Outcome> {
    let root = std::env::current_dir()?;
    // The index is optional: it only contributes answers from `ctx scip import`.
    let db = ctx::index::open_database(&root).ok();
    let plan = plan(&root, db.as_ref(), target, new_name)?;
    let written = if apply && plan.tier == Tier::Apply {
        Some(write_plan(&root, &plan)?)
    } else {
        None
    };
    if json {
        ctx::json::emit(
            "rename",
            serde_json::json!({ "plan": plan, "files_written": written.unwrap_or(0) }),
        )?;
    } else {
        print_plan(&plan, written);
    }
    Ok(match plan.tier {
        Tier::Apply => Outcome::Clean,
        Tier::Ask | Tier::Refuse => Outcome::Findings,
    })
}

fn print_sites(title: &str, sites: &[Site]) {
    if sites.is_empty() {
        return;
    }
    println!("\n{title} ({}):", sites.len());
    for s in sites.iter().take(MAX_LISTED) {
        println!("  {}:{}:{}  {}", s.file, s.line, s.column, s.note);
    }
    if sites.len() > MAX_LISTED {
        println!("  ... {} more (use --json)", sites.len() - MAX_LISTED);
    }
}

fn print_plan(p: &RenamePlan, written: Option<usize>) {
    let tier = match p.tier {
        Tier::Apply => "APPLY",
        Tier::Ask => "ASK",
        Tier::Refuse => "REFUSE",
    };
    println!("{tier}  {} -> {}", p.target, p.new_name);
    for r in &p.reasons {
        println!("  - {r}");
    }
    print_sites("Certain", &p.sites);
    print_sites("Uncertain", &p.uncertain);
    for n in &p.notes {
        println!("\nNote: {n}");
    }
    match written {
        Some(n) => println!("\nRenamed {} sites in {n} files.", p.sites.len()),
        None if p.tier == Tier::Apply => println!("\nNothing written. Rerun with --apply."),
        None => println!("\nNothing written."),
    }
}
