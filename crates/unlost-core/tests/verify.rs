use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::TempDir;
use unlost_core::*;

/// Writes `files` (relative path -> contents) under a new temporary folder.
fn tree(files: &[(&str, &[u8])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (rel, data) in files {
        write(dir.path(), rel, data);
    }
    dir
}

fn write(root: &Path, rel: &str, data: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn photos() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("DCIM/100CANON/IMG_0001.CR3", b"raw image one".as_slice()),
        ("DCIM/100CANON/IMG_0002.CR3", b"raw image two".as_slice()),
        ("DCIM/100CANON/IMG_0002.JPG", b"jpeg two".as_slice()),
        ("notes.txt", b"shoot notes".as_slice()),
    ]
}

fn options(mode: VerifyMode) -> VerifyOptions {
    VerifyOptions {
        mode,
        ..VerifyOptions::default()
    }
}

fn run(source: &Path, dest: &Path, opts: &VerifyOptions) -> VerifyReport {
    verify(
        &Source::Folder(source.into()),
        &[dest.into()],
        opts,
        &Progress::new(),
    )
    .unwrap()
}

fn statuses(report: &DestinationReport) -> BTreeMap<String, FileStatus> {
    report
        .files
        .iter()
        .map(|f| (f.path.clone(), f.status))
        .collect()
}

/// Every file under `root` with its contents and modification time.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    walk(root)
        .into_iter()
        .map(|p| {
            let data = fs::read(&p).unwrap();
            let modified = fs::metadata(&p).unwrap().modified().unwrap();
            (p, (data, modified))
        })
        .collect()
}

fn walk(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn identical_copy_passes_in_both_modes() {
    let src = tree(&photos());
    let dst = tree(&photos());
    for mode in [VerifyMode::Quick, VerifyMode::Hash] {
        let report = run(src.path(), dst.path(), &options(mode));
        assert!(report.is_ok(), "{mode:?}");
        let summary = &report.destinations[0].summary;
        assert_eq!(summary.matched, 4);
        assert_eq!(summary.source_files, 4);
        assert_eq!(report.source_files, 4);
    }
    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    let file = &report.destinations[0].files[0];
    assert_eq!(file.source_hash, file.dest_hash);
    assert!(file.source_hash.is_some());
}

#[test]
fn finds_missing_corrupted_truncated_and_extra_files() {
    let src = tree(&photos());
    let dst = tree(&[
        // IMG_0001.CR3 missing
        ("DCIM/100CANON/IMG_0002.CR3", b"raw image TWO"), // same size, different bytes
        ("DCIM/100CANON/IMG_0002.JPG", b"jpeg"),          // truncated
        ("notes.txt", b"shoot notes"),
        ("unrelated.doc", b"something else"),
    ]);

    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    assert!(!report.is_ok());
    let dest = &report.destinations[0];
    let got = statuses(dest);
    assert_eq!(got["DCIM/100CANON/IMG_0001.CR3"], FileStatus::Missing);
    assert_eq!(got["DCIM/100CANON/IMG_0002.CR3"], FileStatus::Corrupted);
    assert_eq!(got["DCIM/100CANON/IMG_0002.JPG"], FileStatus::SizeMismatch);
    assert_eq!(got["notes.txt"], FileStatus::Match);
    assert_eq!(got["unrelated.doc"], FileStatus::Extra);
    let s = &dest.summary;
    assert_eq!(
        (s.missing, s.corrupted, s.size_mismatch, s.matched, s.extra),
        (1, 1, 1, 1, 1)
    );
    assert_eq!(s.problems(), 3);
    assert_eq!(s.missing_bytes, b"raw image one".len() as u64);
    // Most serious first.
    assert_eq!(dest.files[0].status, FileStatus::Missing);
    assert_eq!(dest.files.last().unwrap().status, FileStatus::Match);

    // Quick mode cannot see the same-size corruption.
    let quick = run(src.path(), dst.path(), &options(VerifyMode::Quick));
    let got = statuses(&quick.destinations[0]);
    assert_eq!(got["DCIM/100CANON/IMG_0002.CR3"], FileStatus::Match);
    assert_eq!(quick.destinations[0].summary.problems(), 2);
}

#[test]
fn extra_files_alone_are_not_a_problem() {
    let src = tree(&photos());
    let mut more = photos();
    more.push(("edits/IMG_0002-edit.tif", b"tiff"));
    let dst = tree(&more);
    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    assert!(report.is_ok());
    assert_eq!(report.destinations[0].summary.extra, 1);
}

#[test]
fn system_files_are_ignored_by_default_and_extension_filter_works() {
    let mut with_junk = photos();
    with_junk.push((".DS_Store", b"mac"));
    with_junk.push(("DCIM/Thumbs.db", b"win"));
    with_junk.push(("._IMG_0001.CR3", b"appledouble"));
    let src = tree(&with_junk);
    let dst = tree(&photos());
    assert!(run(src.path(), dst.path(), &options(VerifyMode::Quick)).is_ok());

    let mut opts = options(VerifyMode::Quick);
    opts.filter.ignore.clear();
    assert_eq!(
        run(src.path(), dst.path(), &opts).destinations[0]
            .summary
            .missing,
        3
    );

    // Only RAW files: the missing JPG is not counted.
    let dst = tree(&photos()[..2]);
    let mut opts = options(VerifyMode::Hash);
    opts.filter.only_extensions = vec!["cr3".into()];
    let report = run(src.path(), dst.path(), &opts);
    assert!(report.is_ok());
    assert_eq!(report.source_files, 2);
}

#[test]
fn name_matching_options() {
    let src = tree(&[("Caf\u{e9}/IMG_0001.JPG", b"x")]);
    let dst = tree(&[("Cafe\u{301}/img_0001.jpg", b"x")]);

    let mut opts = options(VerifyMode::Hash);
    let report = run(src.path(), dst.path(), &opts);
    assert_eq!(report.destinations[0].summary.missing, 1);

    opts.matching.ignore_case = true;
    let report = run(src.path(), dst.path(), &opts);
    assert!(report.is_ok());
    assert_eq!(
        report.destinations[0].files[0].dest_path.as_deref(),
        Some("Cafe\u{301}/img_0001.jpg")
    );

    opts.matching.normalize_unicode = false;
    let report = run(src.path(), dst.path(), &opts);
    assert_eq!(report.destinations[0].summary.missing, 1);
    assert_eq!(report.destinations[0].summary.extra, 1);
}

#[test]
fn several_backups_are_checked_independently() {
    let src = tree(&photos());
    let good = tree(&photos());
    let bad = tree(&photos()[1..]);
    let report = verify(
        &Source::Folder(src.path().into()),
        &[good.path().into(), bad.path().into()],
        &options(VerifyMode::Hash),
        &Progress::new(),
    )
    .unwrap();
    assert!(report.destinations[0].summary.is_ok());
    assert_eq!(report.destinations[1].summary.missing, 1);
    assert!(!report.is_ok());
}

#[test]
fn manifest_round_trip_and_bit_rot_detection() {
    let src = tree(&photos());
    let out = tempfile::tempdir().unwrap();
    let manifest_path = out.path().join("card.unlost.json");

    let outcome = create_manifest(
        src.path(),
        HashAlgorithm::Sha256,
        &FilterOptions::default(),
        2,
        &Progress::new(),
    )
    .unwrap();
    let ManifestOutcome::Complete(manifest) = outcome else {
        panic!("all the originals should be readable");
    };
    assert_eq!(manifest.file_count, 4);
    ManifestOutput {
        folder: src.path(),
        path: &manifest_path,
        checksums: false,
        overwrite: false,
    }
    .save(&manifest)
    .unwrap();
    let loaded = Manifest::load(&manifest_path).unwrap();
    assert_eq!(loaded, manifest);
    assert!(loaded
        .checksum_list()
        .contains("  DCIM/100CANON/IMG_0001.CR3\n"));

    // The card is gone; check the backup against the manifest instead.
    let backup = tree(&photos());
    let source = Source::Manifest(manifest_path.clone());
    let mut opts = options(VerifyMode::Hash);
    opts.algorithm = HashAlgorithm::Blake3; // the manifest's algorithm wins
    let report = verify(&source, &[backup.path().into()], &opts, &Progress::new()).unwrap();
    assert!(report.is_ok());
    assert_eq!(report.options.algorithm, HashAlgorithm::Sha256);

    // Years later, a bit flips.
    write(backup.path(), "notes.txt", b"shoot notez");
    let report = verify(&source, &[backup.path().into()], &opts, &Progress::new()).unwrap();
    assert_eq!(
        statuses(&report.destinations[0])["notes.txt"],
        FileStatus::Corrupted
    );

    // Losing a row must invalidate the fingerprint even if the remaining files match.
    let mut broken = loaded.clone();
    broken.files.pop();
    let damaged = out.path().join("damaged.json");
    fs::write(&damaged, serde_json::to_vec(&broken).unwrap()).unwrap();
    assert!(Manifest::load(&damaged).is_err());
    broken.file_count -= 1;
    fs::write(&damaged, serde_json::to_vec(&broken).unwrap()).unwrap();
    assert!(Manifest::load(&damaged).is_err());

    // Not a manifest.
    fs::write(out.path().join("other.json"), b"{\"hello\": 1}").unwrap();
    let err = Manifest::load(&out.path().join("other.json")).unwrap_err();
    assert!(matches!(err, Error::Manifest { .. }));
}

#[test]
fn copy_missing_copies_verifies_and_never_overwrites() {
    let src = tree(&photos());
    let dst = tree(&[("DCIM/100CANON/IMG_0002.CR3", b"different bytes")]);
    let before = snapshot(src.path());

    let report = run(src.path(), dst.path(), &options(VerifyMode::Quick));
    let mut wanted: Vec<String> = report.destinations[0]
        .files
        .iter()
        .filter(|f| f.status == FileStatus::Missing)
        .map(|f| f.path.clone())
        .collect();
    assert_eq!(wanted.len(), 3);
    // Also ask for the existing (different) file: it must be left alone.
    wanted.push("DCIM/100CANON/IMG_0002.CR3".into());

    let outcome = copy_missing(
        src.path(),
        dst.path(),
        &wanted,
        HashAlgorithm::Blake3,
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(outcome.copied.len(), 3);
    assert_eq!(
        outcome.skipped_existing,
        vec!["DCIM/100CANON/IMG_0002.CR3".to_string()]
    );
    assert!(outcome.failed.is_empty());
    assert_eq!(
        fs::read(dst.path().join("DCIM/100CANON/IMG_0002.CR3")).unwrap(),
        b"different bytes"
    );

    // Copies keep the original's modification time and leave no temporary files.
    let original = fs::metadata(src.path().join("notes.txt"))
        .unwrap()
        .modified()
        .unwrap();
    let copied = fs::metadata(dst.path().join("notes.txt"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(original, copied);
    assert!(walk(dst.path())
        .iter()
        .all(|p| !p.to_string_lossy().ends_with(PARTIAL_SUFFIX)));

    // The source was not touched at all.
    assert_eq!(before, snapshot(src.path()));

    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    let summary = &report.destinations[0].summary;
    assert_eq!(
        (summary.matched, summary.size_mismatch, summary.missing),
        (3, 1, 0)
    );
}

#[test]
fn copy_rejects_paths_that_escape_the_folders() {
    let src = tree(&photos());
    let dst = tempfile::tempdir().unwrap();
    let outcome = copy_missing(
        src.path(),
        dst.path(),
        &["../outside.txt".into(), "notes.txt".into()],
        HashAlgorithm::Blake3,
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(outcome.copied, vec!["notes.txt".to_string()]);
    assert_eq!(outcome.failed.len(), 1);
}

#[cfg(unix)]
#[test]
fn a_link_in_the_backup_cannot_redirect_copies_or_reports() {
    let src = tree(&[("roll/sub/a.mov", b"original")]);
    let dst = tree(&[]);
    let outside = tree(&[]);
    let link = dst.path().join("roll");
    std::os::unix::fs::symlink(src.path(), &link).unwrap();
    let report = run(src.path(), dst.path(), &VerifyOptions::default());
    assert_eq!(report.destinations[0].summary.missing, 1);
    let outcome = copy_missing(
        src.path(),
        dst.path(),
        &["roll/sub/a.mov".to_string()],
        HashAlgorithm::Sha256,
        &Progress::new(),
    )
    .unwrap();
    assert!(outcome.copied.is_empty());
    assert_eq!(outcome.failed.len(), 1);
    assert!(!src.path().join("sub").exists());
    let alias = outside.path().join("alias");
    std::os::unix::fs::symlink(dst.path(), &alias).unwrap();
    assert!(write_report(&report, &alias.join("file.csv"), ReportFormat::Csv).is_err());
    let dangling = outside.path().join("dangling");
    std::os::unix::fs::symlink(src.path().join("new"), &dangling).unwrap();
    assert!(write_report(&report, &dangling, ReportFormat::Json).is_err());
    assert!(dangling.is_symlink());
}

#[test]
fn temporary_names_do_not_belong_to_the_next_job() {
    let src = tree(&[("image.jpg", b"original")]);
    let dst = tree(&[("image.jpg.unlost-partial", b"other copy")]);
    let out = tree(&[("result.json.tmp", b"other export")]);
    let report = run(src.path(), dst.path(), &VerifyOptions::default());
    write_report(&report, &out.path().join("result.json"), ReportFormat::Json).unwrap();
    let result = copy_missing(
        src.path(),
        dst.path(),
        &["image.jpg".into()],
        HashAlgorithm::Blake3,
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(result.copied, ["image.jpg"]);
    assert_eq!(
        fs::read(dst.path().join("image.jpg.unlost-partial")).unwrap(),
        b"other copy"
    );
    assert_eq!(
        fs::read(out.path().join("result.json.tmp")).unwrap(),
        b"other export"
    );
}

#[test]
fn works_with_read_only_originals() {
    let src = tree(&photos());
    for path in walk(src.path()) {
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
    }
    let dst = tempfile::tempdir().unwrap();
    let before = snapshot(src.path());

    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    let missing: Vec<String> = report.destinations[0]
        .files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    let outcome = copy_missing(
        src.path(),
        dst.path(),
        &missing,
        HashAlgorithm::Sha256,
        &Progress::new(),
    )
    .unwrap();
    assert_eq!(outcome.copied.len(), 4);
    assert!(run(src.path(), dst.path(), &options(VerifyMode::Hash)).is_ok());
    assert_eq!(before, snapshot(src.path()));

    for path in walk(src.path()) {
        let mut perms = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&path, perms).unwrap();
    }
}

#[test]
fn backup_folder_inside_the_source_is_handled() {
    let src = tree(&photos());
    let nested = src.path().join("backup");
    fs::create_dir(&nested).unwrap();

    // The nested backup is not counted as part of the originals.
    let report = run(src.path(), &nested, &options(VerifyMode::Quick));
    assert_eq!(report.source_files, 4);
    assert_eq!(report.destinations[0].summary.missing, 4);

    // ...and nothing is ever copied into the source.
    let err = copy_missing(
        src.path(),
        &nested,
        &["notes.txt".into()],
        HashAlgorithm::Blake3,
        &Progress::new(),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)));
    assert!(fs::read_dir(&nested).unwrap().next().is_none());

    // The source inside the backup folder: the source's own files are not "the backup".
    let outer = tempfile::tempdir().unwrap();
    let card = outer.path().join("card");
    for (rel, data) in photos() {
        write(&card, rel, data);
    }
    let report = run(&card, outer.path(), &options(VerifyMode::Quick));
    assert_eq!(report.destinations[0].summary.missing, 4);
    assert_eq!(report.destinations[0].summary.extra, 0);
}

#[test]
fn rejects_bad_input() {
    let src = tree(&photos());
    let progress = Progress::new();
    let source = Source::Folder(src.path().into());
    let opts = VerifyOptions::default();

    assert!(matches!(
        verify(&source, &[], &opts, &progress),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        verify(&source, &[src.path().into()], &opts, &progress),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        verify(&source, &[src.path().join("nope")], &opts, &progress),
        Err(Error::NotAFolder(_))
    ));
}

#[test]
fn cancelling_stops_the_job() {
    let src = tree(&photos());
    let dst = tree(&photos());
    let progress = Progress::new();
    progress.cancel();
    let result = verify(
        &Source::Folder(src.path().into()),
        &[dst.path().into()],
        &VerifyOptions::default(),
        &progress,
    );
    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn reports_export_as_json_and_csv() {
    let src = tree(&photos());
    let dst = tree(&photos()[1..]);
    let report = run(src.path(), dst.path(), &options(VerifyMode::Hash));
    let out = tempfile::tempdir().unwrap();

    let json = out.path().join("report.json");
    write_report(&report, &json, ReportFormat::from_path(&json)).unwrap();
    let parsed: VerifyReport = serde_json::from_slice(&fs::read(&json).unwrap()).unwrap();
    assert_eq!(parsed, report);

    let csv = out.path().join("report.CSV");
    write_report(&report, &csv, ReportFormat::from_path(&csv)).unwrap();
    let text = fs::read_to_string(&csv).unwrap();
    assert!(text.starts_with("backup,status,path,"));
    assert!(text.contains(",Missing,DCIM/100CANON/IMG_0001.CR3,"));
    assert_eq!(text.lines().count(), 5);
}

#[test]
fn larger_files_and_parallel_hashing() {
    // Bigger than the 1 MiB read buffer, with a single flipped byte near the end.
    let big: Vec<u8> = (0..3_500_000u32).map(|i| (i % 251) as u8).collect();
    let mut flipped = big.clone();
    flipped[3_400_000] ^= 1;
    let mut files: Vec<(String, Vec<u8>)> = (0..20)
        .map(|i| (format!("roll/{i:03}.bin"), big.clone()))
        .collect();
    let src = tempfile::tempdir().unwrap();
    for (rel, data) in &files {
        write(src.path(), rel, data);
    }
    files[7].1 = flipped;
    let dst = tempfile::tempdir().unwrap();
    for (rel, data) in &files {
        write(dst.path(), rel, data);
    }

    let mut opts = options(VerifyMode::Hash);
    opts.parallel_files = 4;
    let progress = Progress::new();
    let report = verify(
        &Source::Folder(src.path().into()),
        &[dst.path().into()],
        &opts,
        &progress,
    )
    .unwrap();
    let got = statuses(&report.destinations[0]);
    assert_eq!(got["roll/007.bin"], FileStatus::Corrupted);
    assert_eq!(report.destinations[0].summary.matched, 19);
    let snap = progress.snapshot();
    assert_eq!(snap.bytes_done, snap.bytes_total);
    assert_eq!(snap.files_done, 20);
}
