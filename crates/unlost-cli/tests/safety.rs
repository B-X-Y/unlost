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
