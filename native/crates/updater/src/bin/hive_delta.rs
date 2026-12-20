// SPDX-License-Identifier: MPL-2.0
//! Release tooling for delta updates: writes a patch between two app folders, applies one, or prints a patch's
//! manifest. `create` prints a JSON summary on stdout for `port/tools/release/delta-update`.
//!
//!   hive-delta create --from <dir> --to <dir> --out <file> [--level <n>]
//!   hive-delta apply --patch <file> --install-dir <dir> [--sha256 <hex>]
//!   hive-delta info <file>

use std::path::PathBuf;

use anyhow::{Context as _, bail};

const USAGE: &str = "usage: hive-delta create --from <dir> --to <dir> --out <file> [--level <n>]\n       hive-delta apply --patch <file> --install-dir <dir> [--sha256 <hex>]\n       hive-delta info <file>";

fn main() {
    if let Err(error) = run() {
        eprintln!("hive-delta: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        bail!("{USAGE}");
    };
    let rest = &args[1..];
    match command.as_str() {
        "create" => create(rest),
        "apply" => apply(rest),
        "info" => info(rest),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command {other:?}\n{USAGE}"),
    }
}

fn option<'a>(args: &'a [String], name: &str) -> anyhow::Result<Option<&'a str>> {
    match args.iter().position(|arg| arg == name) {
        None => Ok(None),
        Some(index) => Ok(Some(args.get(index + 1).with_context(|| format!("{name} needs a value"))?.as_str())),
    }
}

fn required<'a>(args: &'a [String], name: &str) -> anyhow::Result<&'a str> {
    option(args, name)?.with_context(|| format!("{name} is required\n{USAGE}"))
}

fn create(args: &[String]) -> anyhow::Result<()> {
    let from = PathBuf::from(required(args, "--from")?);
    let to = PathBuf::from(required(args, "--to")?);
    let out = PathBuf::from(required(args, "--out")?);
    let level = match option(args, "--level")? {
        Some(level) => level.parse().context("--level is not a number")?,
        None => 19,
    };
    let manifest = updater::create_patch(&from, &to, &out, level)?;
    let sha256 = updater::format::sha256_file(&out)?;
    let size = std::fs::metadata(&out)?.len();
    let summary = serde_json::json!({
        "file": out.to_string_lossy(),
        "size": size,
        "sha256hash": sha256,
        "from": manifest.from,
        "to": manifest.to,
        "changed": manifest.changed(),
        "added": manifest.added(),
        "deleted": manifest.deleted(),
    });
    println!("{summary}");
    Ok(())
}

fn apply(args: &[String]) -> anyhow::Result<()> {
    let patch = PathBuf::from(required(args, "--patch")?);
    let install_dir = PathBuf::from(required(args, "--install-dir")?);
    let sha256 = option(args, "--sha256")?;
    let report = updater::apply(&patch, &install_dir, sha256)?;
    println!("{}", serde_json::json!({ "changed": report.changed, "added": report.added, "deleted": report.deleted }));
    Ok(())
}

fn info(args: &[String]) -> anyhow::Result<()> {
    let path = args.first().context(USAGE)?;
    let patch = updater::Patch::open(std::path::Path::new(path))?;
    println!("{}", serde_json::to_string_pretty(&patch.manifest)?);
    Ok(())
}
