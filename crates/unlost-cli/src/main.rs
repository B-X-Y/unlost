//! `unlost`: verify backups from the command line or a scheduled task.
//!
//! Exit codes: 0 = selected check passed, 1 = problems found,
//! 2 = the check could not run (bad arguments, unreadable folder, cancelled).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use console::style;
use indicatif::{ProgressBar, ProgressStyle};
use unlost_core::{
    copy_missing, create_manifest, ensure_outside, verify, write_report, FileStatus, FilterOptions,
    HashAlgorithm, ManifestOutcome, Progress, ReportFormat, Source, VerifyMode, VerifyOptions,
    VerifyReport, DEFAULT_IGNORE,
};

#[derive(Parser)]
#[command(
    name = "unlost",
    version,
    about = "Check that your backups are complete and undamaged. The originals are only ever read, never changed."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compare the originals (a folder or a saved manifest) with one or more backup folders
    Verify(VerifyArgs),
    /// Save a fingerprint of a folder so backups can be verified against it later
    Manifest(ManifestArgs),
}

#[derive(Args)]
struct VerifyArgs {
    /// Folder with the originals, or a manifest file saved with `unlost manifest`
    source: PathBuf,
    /// Backup folder(s) to check
    #[arg(required = true)]
    backups: Vec<PathBuf>,
    /// Compare names and sizes only (fast, but does not detect damaged files)
    #[arg(long)]
    quick: bool,
    /// Hash for the full check: blake3 (fastest) or sha256
    #[arg(long, default_value = "blake3", value_name = "NAME")]
    algorithm: HashAlgorithm,
    #[command(flatten)]
    filter: FilterArgs,
    /// Match file names regardless of upper/lower case
    #[arg(long)]
    ignore_case: bool,
    /// Treat composed and decomposed Unicode names (as written by macOS) as different
    #[arg(long)]
    exact_unicode: bool,
    /// Files read at the same time per drive: 1 for hard drives and memory cards, more for SSDs
    #[arg(short = 'j', long, default_value_t = 1, value_name = "N")]
    parallel: usize,
    /// Save a .json or .csv report outside the checked folders, separate from any input fingerprint
    #[arg(long, value_name = "FILE")]
    report: Option<PathBuf>,
    /// List every file, not only the problems
    #[arg(long)]
    all: bool,
    /// Then copy files that are missing from the backups. Every copy is checked by
    /// hash; existing files are never overwritten and the originals are never changed
    #[arg(long)]
    copy_missing: bool,
    /// Do not show a progress bar
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Args)]
struct ManifestArgs {
    /// Folder to fingerprint
    folder: PathBuf,
    /// Where to save the manifest, outside the folder [default: the folder's name and
    /// today's date, e.g. Card-2026-12-09.unlost.json, in the current directory]
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// Hash to use: blake3 (fastest) or sha256
    #[arg(long, default_value = "blake3", value_name = "NAME")]
    algorithm: HashAlgorithm,
    #[command(flatten)]
    filter: FilterArgs,
    /// Files read at the same time: 1 for hard drives and memory cards, more for SSDs
    #[arg(short = 'j', long, default_value_t = 1, value_name = "N")]
    parallel: usize,
    /// Also write a checksum list usable with `b3sum --check` / `sha256sum --check`
    #[arg(long)]
    checksums: bool,
    /// Replace the output file if it already exists
    #[arg(long)]
    force: bool,
    /// Do not show a progress bar
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Args)]
struct FilterArgs {
    /// Also skip files or folders matching this pattern (repeatable), e.g. --ignore "*.tmp"
    #[arg(long, value_name = "PATTERN")]
    ignore: Vec<String>,
    /// Do not skip system files such as .DS_Store, Thumbs.db and desktop.ini
    #[arg(long)]
    no_default_ignores: bool,
    /// Only include these file types, e.g. --only cr3,arw,jpg
    #[arg(long, value_delimiter = ',', value_name = "EXT")]
    only: Vec<String>,
}

impl FilterArgs {
    fn options(&self) -> FilterOptions {
        let mut ignore: Vec<String> = if self.no_default_ignores {
            Vec::new()
        } else {
            DEFAULT_IGNORE.iter().map(|s| s.to_string()).collect()
        };
        ignore.extend(self.ignore.iter().cloned());
        FilterOptions {
            ignore,
            only_extensions: self.only.clone(),
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let progress = Arc::new(Progress::new());
    {
        let progress = Arc::clone(&progress);
        // First Ctrl-C asks the job to stop cleanly (removing any half-copied file).
        let _ = ctrlc::set_handler(move || progress.cancel());
    }

    let result = match cli.command {
        Command::Verify(args) => run_verify(args, &progress),
        Command::Manifest(args) => run_manifest(args, &progress),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            if matches!(
                err.downcast_ref::<unlost_core::Error>(),
                Some(unlost_core::Error::Cancelled)
            ) {
                eprintln!("{}", style("Cancelled.").yellow());
            } else {
                eprintln!("{} {err:#}", style("error:").red().bold());
            }
            ExitCode::from(2)
        }
    }
}

fn run_verify(args: VerifyArgs, progress: &Progress) -> Result<ExitCode> {
    let source = if args.source.is_file() {
        Source::Manifest(args.source.clone())
    } else {
        Source::Folder(args.source.clone())
    };
    let mut options = VerifyOptions {
        mode: if args.quick {
            VerifyMode::Quick
        } else {
            VerifyMode::Hash
        },
        algorithm: args.algorithm,
        filter: args.filter.options(),
        parallel_files: args.parallel,
        ..VerifyOptions::default()
    };
    options.matching.ignore_case = args.ignore_case;
    options.matching.normalize_unicode = !args.exact_unicode;

    if let Some(path) = &args.report {
        ensure_outside(path, source.path())?;
        for backup in &args.backups {
            ensure_outside(path, backup)?;
        }
    }

    let report = with_progress(progress, args.quiet, || {
        verify(&source, &args.backups, &options, progress)
    })?;
    print_report(&report, args.all);

    if let Some(path) = &args.report {
        write_report(&report, path, ReportFormat::from_path(path))
            .with_context(|| format!("could not save the report to {}", path.display()))?;
        println!("Report saved to {}", path.display());
    }

    let mut problems: u64 = report.source_issues.len() as u64
        + report
            .destinations
            .iter()
            .map(|d| d.summary.problems())
            .sum::<u64>();
    if args.copy_missing && problems > 0 {
        problems -= copy_missing_files(&report, progress, args.quiet)?;
    }

    println!();
    if problems == 0 {
        let backups = report.destinations.len();
        let location = if backups == 1 {
            "the backup".to_string()
        } else {
            format!("all {backups} backups")
        };
        let files = file_count(report.source_files);
        let verdict = match report.options.mode {
            VerifyMode::Quick => format!("Names and sizes match for {files} in {location}. Run a full check to verify contents."),
            VerifyMode::Hash => format!("Verified {files} by content in {location}."),
        };
        println!("{}", style(format!("✔ {verdict}")).green().bold());
        Ok(ExitCode::SUCCESS)
    } else {
        println!(
            "{}",
            style(format!("✖ {} problem(s) need attention.", count(problems)))
                .red()
                .bold()
        );
        Ok(ExitCode::from(1))
    }
}

/// Copies missing files into each backup. Returns how many were copied successfully.
fn copy_missing_files(report: &VerifyReport, progress: &Progress, quiet: bool) -> Result<u64> {
    let Source::Folder(root) = &report.source else {
        println!("\nMissing files cannot be copied when checking against a manifest: the originals are needed.");
        return Ok(0);
    };
    let algorithm = match report.options.mode {
        VerifyMode::Hash => report.options.algorithm,
        VerifyMode::Quick => HashAlgorithm::Blake3,
    };
    let mut fixed = 0;
    for dest in &report.destinations {
        let missing: Vec<String> = dest
            .files
            .iter()
            .filter(|f| f.status == FileStatus::Missing)
            .map(|f| f.path.clone())
            .collect();
        if missing.is_empty() {
            continue;
        }
        println!(
            "\nCopying {} missing file(s) to {} …",
            count(missing.len() as u64),
            dest.path.display()
        );
        let outcome = with_progress(progress, quiet, || {
            copy_missing(root, &dest.path, &missing, algorithm, progress)
        })?;
        println!(
            "  {} copied ({}), each checked with {}",
            style(count(outcome.copied.len() as u64)).green(),
            bytes(outcome.bytes_copied),
            algorithm.label()
        );
        for path in &outcome.skipped_existing {
            println!(
                "  {} {path}: already exists in the backup, left untouched",
                style("skipped").yellow()
            );
        }
        for failure in &outcome.failed {
            println!(
                "  {} {}: {}",
                style("failed").red(),
                failure.path,
                failure.message
            );
        }
        fixed += outcome.copied.len() as u64;
        if outcome.cancelled {
            bail!(unlost_core::Error::Cancelled);
        }
    }
    Ok(fixed)
}

fn run_manifest(args: ManifestArgs, progress: &Progress) -> Result<ExitCode> {
    if !args.folder.is_dir() {
        bail!("not found or not a folder: {}", args.folder.display());
    }
    let output = match &args.output {
        Some(path) => path.clone(),
        None => {
            let name = std::fs::canonicalize(&args.folder)
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "manifest".into());
            PathBuf::from(format!(
                "{name}-{}.unlost.json",
                chrono::Local::now().format("%Y-%m-%d")
            ))
        }
    };
    ensure_outside(&output, &args.folder)?;
    if output.exists() && !args.force {
        bail!(
            "{} already exists (choose another name with --output, or pass --force)",
            output.display()
        );
    }

    let outcome = with_progress(progress, args.quiet, || {
        create_manifest(
            &args.folder,
            args.algorithm,
            &args.filter.options(),
            args.parallel,
            progress,
        )
    })?;
    let manifest = match outcome {
        ManifestOutcome::Complete(manifest) => manifest,
        ManifestOutcome::Unreadable(issues) => {
            eprintln!(
                "{}",
                style("Fingerprint not saved. Resolve the read errors and try again.")
                    .red()
                    .bold()
            );
            for issue in issues {
                eprintln!("  {}: {}", display_path(&issue.path), issue.message);
            }
            return Ok(ExitCode::from(1));
        }
    };
    progress.check()?;
    manifest.save(&output)?;
    println!(
        "Saved a {} fingerprint of {} ({}) to {}",
        manifest.algorithm.label(),
        file_count(manifest.file_count),
        bytes(manifest.total_bytes),
        output.display()
    );
    if args.checksums {
        let list = output.with_extension(manifest.algorithm.checksum_extension());
        ensure_outside(&list, &args.folder)?;
        std::fs::write(&list, manifest.checksum_list())
            .with_context(|| format!("could not write {}", list.display()))?;
        println!("Checksum list saved to {}", list.display());
    }
    Ok(ExitCode::SUCCESS)
}

fn print_report(report: &VerifyReport, all: bool) {
    let quick = report.options.mode == VerifyMode::Quick;
    println!();
    match &report.source {
        Source::Folder(path) => println!("{} {}", style("Originals:").bold(), path.display()),
        Source::Manifest(path) => {
            println!("{} manifest {}", style("Originals:").bold(), path.display())
        }
    }
    println!(
        "           {}, {}",
        file_count(report.source_files),
        bytes(report.source_bytes)
    );
    if quick {
        println!(
            "{}    quick check (names and sizes)",
            style("Method:").bold()
        );
    } else {
        println!(
            "{}    full check ({} hash of every file)",
            style("Method:").bold(),
            report.options.algorithm.label()
        );
    }
    for issue in &report.source_issues {
        println!(
            "  {} could not list {}: {}",
            style("CAN'T READ").yellow().bold(),
            display_path(&issue.path),
            issue.message
        );
    }

    const LIMIT: usize = 25;
    for dest in &report.destinations {
        let s = &dest.summary;
        println!("\n{} {}", style("Backup:").bold(), dest.path.display());
        let mut parts = vec![format!(
            "{} {}",
            style(count(s.matched)).green(),
            if quick { "present" } else { "verified" }
        )];
        let mut add = |n: u64, label: &str, bad: bool| {
            if n > 0 {
                let n = count(n);
                parts.push(format!(
                    "{} {label}",
                    if bad { style(n).red() } else { style(n).dim() }
                ));
            }
        };
        add(s.missing, "missing", true);
        add(s.corrupted, "corrupted", true);
        add(s.size_mismatch, "size differs", true);
        add(s.unreadable, "unreadable", true);
        add(s.scan_issues, "folders could not be listed", true);
        add(s.extra, "only in backup", false);
        println!("  {}", parts.join(" · "));

        for issue in &dest.issues {
            println!(
                "  {:<13} {}  {}",
                style("CAN'T LIST").yellow().bold(),
                display_path(&issue.path),
                style(&issue.message).dim()
            );
        }
        let mut shown: std::collections::HashMap<FileStatus, usize> = Default::default();
        let mut hidden = 0usize;
        for file in &dest.files {
            if !all && !file.status.is_problem() {
                continue;
            }
            let n = shown.entry(file.status).or_default();
            *n += 1;
            if !all && *n > LIMIT {
                hidden += 1;
                continue;
            }
            let label = format!("{:<13}", file.status.label().to_uppercase());
            let label = match file.status {
                FileStatus::Match => style(label).green(),
                FileStatus::Extra => style(label).dim(),
                FileStatus::Unreadable => style(label).yellow().bold(),
                _ => style(label).red().bold(),
            };
            let mut line = format!("  {label} {}", file.path);
            if let Some(dest_path) = &file.dest_path {
                line.push_str(&format!("  (in backup as {dest_path})"));
            }
            if let (FileStatus::SizeMismatch, Some(a), Some(b)) =
                (file.status, file.source_size, file.dest_size)
            {
                line.push_str(&format!("  {} → {}", bytes(a), bytes(b)));
            } else if let (FileStatus::Unreadable, Some(message)) = (file.status, &file.message) {
                line.push_str(&format!("  {}", style(message).dim()));
            }
            println!("{line}");
        }
        if hidden > 0 {
            println!(
                "  … and {} more (use --all, or --report FILE for the full list)",
                count(hidden as u64)
            );
        }
    }
}

/// Runs `work` while drawing a progress bar from `progress` (unless `quiet`).
fn with_progress<T>(progress: &Progress, quiet: bool, work: impl FnOnce() -> T) -> T {
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        if !quiet {
            scope.spawn(|| draw_progress(progress, &done));
        }
        let out = work();
        done.store(true, Ordering::Relaxed);
        out
    })
}

fn draw_progress(progress: &Progress, done: &AtomicBool) {
    let bar = ProgressBar::new(0);
    let counting = ProgressStyle::with_template("{spinner:.cyan} {msg}").expect("valid template");
    let measuring = ProgressStyle::with_template(
        "{spinner:.cyan} {prefix}\n  [{bar:32.cyan/blue}] {bytes}/{total_bytes} · {binary_bytes_per_sec} · {eta} left\n  {wide_msg:.dim}",
    )
    .expect("valid template")
    .progress_chars("=> ");

    let mut stage = String::new();
    let mut measured = false;
    while !done.load(Ordering::Relaxed) {
        let snap = progress.snapshot();
        let new_stage = snap.stage != stage;
        if snap.bytes_total > 0 {
            if !measured || new_stage {
                bar.set_style(measuring.clone());
                bar.reset();
                measured = true;
            }
            bar.set_prefix(format!(
                "{} · {} of {} files",
                snap.stage,
                count(snap.files_done),
                count(snap.files_total)
            ));
            bar.set_length(snap.bytes_total);
            bar.set_position(snap.bytes_done);
            bar.set_message(snap.current);
        } else {
            if measured || new_stage {
                bar.set_style(counting.clone());
                measured = false;
            }
            bar.set_message(format!("{} · {} files", snap.stage, count(snap.files_done)));
        }
        stage = snap.stage;
        bar.tick();
        thread::sleep(Duration::from_millis(100));
    }
    bar.finish_and_clear();
}

fn display_path(path: &str) -> &str {
    if path.is_empty() {
        "(top folder)"
    } else {
        path
    }
}

fn file_count(n: u64) -> String {
    match n {
        1 => "1 file".to_string(),
        _ => format!("{} files", count(n)),
    }
}

/// 1234567 -> "1,234,567"
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} bytes");
    }
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1000), "1,000");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(bytes(512), "512 bytes");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
