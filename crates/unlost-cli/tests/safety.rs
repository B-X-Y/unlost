use std::fs;
use std::path::Path;
use std::process::Command;

fn folders() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["src", "dst"] {
        fs::create_dir(dir.path().join(name)).unwrap();
    }
    dir
}

fn check(dir: &Path, args: &[&str], expected: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_unlost"))
        .current_dir(dir)
        .args(args)
        .arg("--quiet")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(expected), "{args:?}\n{text}");
    text
}

#[test]
fn no_selected_files_never_pass_or_replace_an_earlier_fingerprint() {
    let temp = folders();
    let dir = temp.path();
    check(dir, &["verify", "src", "dst"], 2);
    fs::write(dir.join("src/a.jpg"), b"").unwrap();
    check(dir, &["verify", "src", "dst"], 1);
    check(dir, &["manifest", "src", "-o", "a.json"], 0);
    let original = fs::read(dir.join("a.json")).unwrap();
    for source in ["src", "a.json"] {
        let msg = check(
            dir,
            &["verify", source, "dst", "--only", "mov", "--quick"],
            2,
        );
        assert!(msg.contains("No original files"));
    }
    check(
        dir,
        &[
            "manifest", "src", "-o", "a.json", "--force", "--ignore", "*",
        ],
        2,
    );
    assert_eq!(fs::read(dir.join("a.json")).unwrap(), original);
    fs::write(dir.join("dst/a.jpg"), b"").unwrap();
    check(dir, &["verify", "a.json", "dst"], 0);
}

#[test]
fn quick_success_does_not_claim_a_content_match() {
    let temp = folders();
    let dir = temp.path();
    fs::write(dir.join("src/a"), b"one").unwrap();
    fs::write(dir.join("dst/a"), b"two").unwrap();
    let msg = check(dir, &["verify", "src", "dst", "--quick"], 0);
    assert!(msg.contains("Names and sizes match"));
    assert!(msg.contains("full check"));
    assert!(!msg.contains("safely"));
    check(dir, &["verify", "src", "dst"], 1);
}

#[test]
fn parent_as_backup_cannot_receive_copies_inside_the_source() {
    let temp = folders();
    let dir = temp.path();
    fs::create_dir(dir.join("src/src")).unwrap();
    fs::write(dir.join("src/src/a"), b"movie").unwrap();
    check(dir, &["verify", "src", ".", "--copy-missing"], 2);
    assert!(!dir.join("src/a").exists());
}

#[test]
fn report_cannot_replace_a_backup_or_the_input_fingerprint() {
    let temp = folders();
    let dir = temp.path();
    fs::create_dir(dir.join("other")).unwrap();
    for path in ["src/a.json", "dst/a.json", "other/a.json"] {
        fs::write(dir.join(path), b"photo metadata").unwrap();
    }
    check(dir, &["manifest", "src", "-o", "ref.json"], 0);
    for file in ["./ref.json", "dst/a.json", "other/../other/a.json"] {
        let before = fs::read(dir.join(file)).unwrap();
        check(
            dir,
            &["verify", "ref.json", "dst", "other", "--report", file],
            2,
        );
        assert_eq!(fs::read(dir.join(file)).unwrap(), before);
    }
    fs::write(dir.join("check.csv"), b"older report").unwrap();
    check(
        dir,
        &["verify", "ref.json", "dst", "--report", "check.csv"],
        0,
    );
    assert!(fs::read_to_string(dir.join("check.csv"))
        .unwrap()
        .contains("a.json"));
}

#[test]
fn checksum_conflicts_are_checked_before_either_output_is_written() {
    let temp = folders();
    let dir = temp.path();
    fs::write(dir.join("src/a"), b"data").unwrap();
    fs::write(dir.join("ref.b3"), b"old list").unwrap();
    check(
        dir,
        &["manifest", "src", "-o", "ref.json", "--checksums"],
        2,
    );
    assert!(!dir.join("ref.json").exists());
    assert_eq!(fs::read(dir.join("ref.b3")).unwrap(), b"old list");
    for (hash, name) in [("blake3", "ref.b3"), ("sha256", "ref.SHA256")] {
        check(
            dir,
            &[
                "manifest",
                "src",
                "-o",
                name,
                "--algorithm",
                hash,
                "--checksums",
                "--force",
            ],
            2,
        );
    }
    assert_eq!(fs::read(dir.join("ref.b3")).unwrap(), b"old list");
    assert!(!dir.join("ref.SHA256").exists());
}

#[test]
fn force_replaces_a_checksum_link_without_modifying_the_original() {
    let temp = folders();
    let dir = temp.path();
    let source = dir.join("src/movie");
    fs::write(&source, b"data").unwrap();
    let list = dir.join("ref.sha256");
    fs::hard_link(&source, &list).unwrap();
    let mut args = vec![
        "manifest",
        "src",
        "-o",
        "ref.json",
        "--algorithm",
        "sha256",
        "--checksums",
    ];
    check(dir, &args, 2);
    assert!(!dir.join("ref.json").exists());
    args.push("--force");
    check(dir, &args, 0);
    assert!(fs::read_to_string(&list).unwrap().ends_with("  movie\n"));
    assert_eq!(fs::read(&source).unwrap(), b"data");
}

#[cfg(any(windows, unix))]
#[test]
fn one_unreadable_item_preserves_both_previous_outputs() {
    let temp = folders();
    let dir = temp.path();
    fs::write(dir.join("src/good"), b"photo").unwrap();
    fs::write(dir.join("ref.json"), b"earlier fingerprint").unwrap();
    fs::write(dir.join("ref.b3"), b"earlier list").unwrap();
    let path = dir.join("src/bad");
    #[cfg(unix)]
    let _blocked = std::os::unix::net::UnixDatagram::bind(path).unwrap();
    #[cfg(windows)]
    let _blocked = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    };
    let message = check(
        dir,
        &[
            "manifest",
            "src",
            "-o",
            "ref.json",
            "--force",
            "--checksums",
        ],
        1,
    );
    assert!(message.contains("bad") && message.contains("not saved"));
    assert_eq!(
        fs::read(dir.join("ref.json")).unwrap(),
        b"earlier fingerprint"
    );
    assert_eq!(fs::read(dir.join("ref.b3")).unwrap(), b"earlier list");
}

#[cfg(windows)]
#[test]
fn locked_fingerprint_rolls_back_the_checksum_list() {
    use std::os::windows::fs::OpenOptionsExt;

    let temp = folders();
    let dir = temp.path();
    fs::write(dir.join("src/a"), b"new data").unwrap();
    let json = dir.join("ref.json");
    let list = dir.join("ref.b3");
    fs::write(&json, b"previous fingerprint").unwrap();
    // Allow reads but deny replacement after the checksum list has been published.
    let _lock = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&json)
        .unwrap();
    let args = [
        "manifest",
        "src",
        "-o",
        "ref.json",
        "--force",
        "--checksums",
    ];
    check(dir, &args, 2);
    assert!(!list.exists());
    fs::write(&list, b"previous list").unwrap();
    check(dir, &args, 2);
    assert_eq!(fs::read(&list).unwrap(), b"previous list");
    assert_eq!(fs::read(&json).unwrap(), b"previous fingerprint");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 4);
}

#[cfg(unix)]
#[test]
fn generated_files_respect_the_same_umask_as_normal_files() {
    use std::os::unix::fs::PermissionsExt;
    let temp = folders();
    let dir = temp.path();
    fs::write(dir.join("src/a"), b"original").unwrap();
    let mode = |name: &str| fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
    check(
        dir,
        &[
            "verify",
            "src",
            "dst",
            "--copy-missing",
            "--report",
            "check.csv",
        ],
        0,
    );
    check(
        dir,
        &["manifest", "src", "-o", "ref.json", "--checksums"],
        0,
    );
    for file in ["dst/a", "ref.json", "ref.b3", "check.csv"] {
        assert_eq!(mode(file), mode("src/a"), "{file}");
    }
    fs::set_permissions(dir.join("ref.b3"), fs::Permissions::from_mode(0o600)).unwrap();
    check(
        dir,
        &[
            "manifest",
            "src",
            "-o",
            "ref.json",
            "--checksums",
            "--force",
        ],
        0,
    );
    assert_eq!(mode("ref.b3"), 0o600);
}
