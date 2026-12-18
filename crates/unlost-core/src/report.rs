use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::output::PendingFile;
use crate::{ensure_outside, Result, VerifyReport};

/// File format for an exported verification report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    /// The complete report, including options and summaries.
    Json,
    /// One row per file and backup; opens in Excel, Numbers, etc.
    Csv,
}

impl ReportFormat {
    /// Picks the format from a file extension (`.csv`, anything else is JSON).
    pub fn from_path(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("csv") => ReportFormat::Csv,
            _ => ReportFormat::Json,
        }
    }
}

impl VerifyReport {
    /// Check that a write leaves every input of this verification untouched.
    pub fn ensure_output_outside(&self, path: &Path) -> Result<()> {
        ensure_outside(path, self.source.path())?;
        for dest in &self.destinations {
            ensure_outside(path, &dest.path)?;
        }
        Ok(())
    }
}

/// Reports can replace previous reports, but must stay clear of both sides of the check.
pub fn write_report(report: &VerifyReport, path: &Path, format: ReportFormat) -> Result<()> {
    report.ensure_output_outside(path)?;
    let mut output = PendingFile::new(path, true)?;
    output.write(|out| match format {
        ReportFormat::Json => {
            serde_json::to_writer_pretty(&mut *out, report).map_err(std::io::Error::other)
        }
        ReportFormat::Csv => write_csv(report, out).map_err(std::io::Error::other),
    })?;
    output.publish()
}

fn write_csv(report: &VerifyReport, out: impl std::io::Write) -> csv::Result<()> {
    let mut writer = csv::Writer::from_writer(out);
    writer.write_record([
        "backup",
        "status",
        "path",
        "backup_path",
        "source_size",
        "backup_size",
        "source_hash",
        "backup_hash",
        "note",
    ])?;
    let size = |s: Option<u64>| s.map(|s| s.to_string()).unwrap_or_default();
    for dest in &report.destinations {
        let backup = dest.path.display().to_string();
        for issue in &dest.issues {
            writer.write_record([
                backup.as_str(),
                "Could not list",
                &issue.path,
                "",
                "",
                "",
                "",
                "",
                &issue.message,
            ])?;
        }
        for file in &dest.files {
            writer.write_record([
                backup.as_str(),
                file.status.label(),
                &file.path,
                file.dest_path.as_deref().unwrap_or(""),
                &size(file.source_size),
                &size(file.dest_size),
                file.source_hash.as_deref().unwrap_or(""),
                file.dest_hash.as_deref().unwrap_or(""),
                file.message.as_deref().unwrap_or(""),
            ])?;
        }
    }
    for issue in &report.source_issues {
        writer.write_record([
            "(source)",
            "Could not list",
            &issue.path,
            "",
            "",
            "",
            "",
            "",
            &issue.message,
        ])?;
    }
    writer.flush()?;
    Ok(())
}
