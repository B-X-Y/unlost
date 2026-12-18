//! Unlost desktop app: a Tauri shell around `unlost-core`.
//!
//! Long-running work (verifying, fingerprinting, copying) runs on a background
//! thread; its progress is pushed to the page as `job-progress` events. Only one job
//! runs at a time and it can be cancelled from the page.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use unlost_core::{
    copy_missing, create_manifest, join_relative, write_report, CopyOutcome, FilterOptions,
    HashAlgorithm, Issue, ManifestOutcome, ManifestOutput, Progress, ReportFormat, Source,
    VerifyOptions, VerifyReport, DEFAULT_IGNORE,
};

/// Error text the page recognises as "the user cancelled".
const CANCELLED: &str = "cancelled";

type CmdResult<T> = Result<T, String>;

#[derive(Default)]
struct AppState {
    job: Mutex<Option<Arc<Progress>>>,
    last_report: Mutex<Option<VerifyReport>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn message(err: unlost_core::Error) -> String {
    match err {
        unlost_core::Error::Cancelled => CANCELLED.into(),
        other => other.to_string(),
    }
}

/// Runs blocking `work` on a worker thread while streaming its progress to the page.
async fn run_job<R, T, F>(app: &AppHandle<R>, work: F) -> CmdResult<T>
where
    R: Runtime,
    T: Send + 'static,
    F: FnOnce(&Progress) -> unlost_core::Result<T> + Send + 'static,
{
    let progress = Arc::new(Progress::new());
    {
        let state = app.state::<AppState>();
        let mut job = lock(&state.job);
        if job.is_some() {
            return Err("Another task is still running.".into());
        }
        *job = Some(Arc::clone(&progress));
    }

    let finished = Arc::new(AtomicBool::new(false));
    {
        let (app, progress, finished) = (app.clone(), Arc::clone(&progress), Arc::clone(&finished));
        std::thread::spawn(move || {
            while !finished.load(Ordering::Relaxed) {
                let _ = app.emit("job-progress", progress.snapshot());
                std::thread::sleep(Duration::from_millis(150));
            }
        });
    }

    let worker_progress = Arc::clone(&progress);
    let outcome = tauri::async_runtime::spawn_blocking(move || work(&worker_progress)).await;
    finished.store(true, Ordering::Relaxed);
    *lock(&app.state::<AppState>().job) = None;

    match outcome {
        Ok(result) => result.map_err(message),
        Err(err) => Err(format!("The task stopped unexpectedly: {err}")),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Defaults {
    version: &'static str,
    ignore: Vec<&'static str>,
}

#[tauri::command]
fn defaults() -> Defaults {
    Defaults {
        version: unlost_core::VERSION,
        ignore: DEFAULT_IGNORE.to_vec(),
    }
}

#[tauri::command]
async fn run_verify<R: Runtime>(
    app: AppHandle<R>,
    source: Source,
    destinations: Vec<PathBuf>,
    options: VerifyOptions,
) -> CmdResult<VerifyReport> {
    *lock(&app.state::<AppState>().last_report) = None;
    let report = run_job(&app, move |progress| {
        unlost_core::verify(&source, &destinations, &options, progress)
    })
    .await?;
    *lock(&app.state::<AppState>().last_report) = Some(report.clone());
    Ok(report)
}

#[tauri::command]
fn cancel_job(state: State<'_, AppState>) {
    if let Some(progress) = lock(&state.job).as_ref() {
        progress.cancel();
    }
}

/// Saves the most recent verification report; the format follows the extension.
#[tauri::command]
async fn export_report<R: Runtime>(app: AppHandle<R>, path: PathBuf) -> CmdResult<()> {
    let report = lock(&app.state::<AppState>().last_report)
        .clone()
        .ok_or("Run a verification first.")?;
    tauri::async_runtime::spawn_blocking(move || {
        write_report(&report, &path, ReportFormat::from_path(&path)).map_err(message)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum FingerprintResult {
    Saved {
        output: PathBuf,
        algorithm: HashAlgorithm,
        file_count: u64,
        total_bytes: u64,
        invalidated_report: bool,
    },
    Unreadable {
        issues: Vec<Issue>,
    },
}

/// Fingerprints `folder` and saves the manifest to `output` (never inside `folder`).
#[tauri::command]
async fn save_manifest<R: Runtime>(
    app: AppHandle<R>,
    folder: PathBuf,
    output: PathBuf,
    algorithm: HashAlgorithm,
    filter: FilterOptions,
    parallel_files: usize,
) -> CmdResult<FingerprintResult> {
    let handle = app.clone();
    run_job(&app, move |progress| {
        let files = ManifestOutput {
            folder: &folder,
            path: &output,
            checksums: false,
            overwrite: true,
        };
        files.validate(algorithm)?;
        match create_manifest(&folder, algorithm, &filter, parallel_files, progress)? {
            ManifestOutcome::Unreadable(issues) => Ok(FingerprintResult::Unreadable { issues }),
            ManifestOutcome::Complete(manifest) => {
                progress.check()?;
                files.save(&manifest)?;
                let state = handle.state::<AppState>();
                let mut last_report = lock(&state.last_report);
                let invalidated_report = last_report
                    .take_if(|report| report.ensure_output_outside(&output).is_err())
                    .is_some();
                Ok(FingerprintResult::Saved {
                    output,
                    algorithm,
                    file_count: manifest.file_count,
                    total_bytes: manifest.total_bytes,
                    invalidated_report,
                })
            }
        }
    })
    .await
}

#[tauri::command]
async fn copy_missing_files<R: Runtime>(
    app: AppHandle<R>,
    source: PathBuf,
    destination: PathBuf,
    paths: Vec<String>,
    algorithm: HashAlgorithm,
) -> CmdResult<CopyOutcome> {
    run_job(&app, move |progress| {
        copy_missing(&source, &destination, &paths, algorithm, progress)
    })
    .await
}

/// "folder", "file" or "missing".
#[tauri::command]
fn path_kind(path: PathBuf) -> &'static str {
    if path.is_dir() {
        "folder"
    } else if path.is_file() {
        "file"
    } else {
        "missing"
    }
}

/// Shows a file (`root` + relative `rel`) or a folder in the system file manager.
#[tauri::command]
fn reveal<R: Runtime>(app: AppHandle<R>, root: PathBuf, rel: Option<String>) -> CmdResult<()> {
    let target = match rel {
        Some(rel) => join_relative(&root, &rel).map_err(message)?,
        None => root.clone(),
    };
    let opener = app.opener();
    let result = if target.is_file() {
        opener.reveal_item_in_dir(&target)
    } else if target.is_dir() {
        opener.open_path(target.to_string_lossy(), None::<&str>)
    } else if root.is_dir() {
        // The file is gone (e.g. missing from the backup): open the folder instead.
        opener.open_path(root.to_string_lossy(), None::<&str>)
    } else {
        return Err(format!(
            "{} could not be found. Is the drive connected?",
            target.display()
        ));
    };
    result.map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_folder<R: Runtime>(app: AppHandle<R>, title: String) -> CmdResult<Option<PathBuf>> {
    let mut dialog = app.dialog().file().set_title(title);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok()))
}

#[tauri::command]
async fn pick_file<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    filter_name: String,
    extensions: Vec<String>,
) -> CmdResult<Option<PathBuf>> {
    let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
    let mut dialog = app
        .dialog()
        .file()
        .set_title(title)
        .add_filter(filter_name, &extensions);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_file())
        .await
        .map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok()))
}

#[tauri::command]
async fn pick_save_path<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    default_name: String,
    filters: Vec<(String, Vec<String>)>,
) -> CmdResult<Option<PathBuf>> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title(title)
        .set_file_name(default_name);
    for (name, extensions) in &filters {
        let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(name, &extensions);
    }
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
        .await
        .map_err(|e| e.to_string())?;
    Ok(picked.and_then(|p| p.into_path().ok()))
}

/// State and commands, shared by the real app and the tests.
fn with_commands<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            defaults,
            run_verify,
            cancel_job,
            export_report,
            save_manifest,
            copy_missing_files,
            path_kind,
            reveal,
            pick_folder,
            pick_file,
            pick_save_path,
        ])
}

fn main() {
    with_commands(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running Unlost");
}

#[cfg(test)]
mod tests {
    //! Calls the commands through Tauri's IPC layer with the same JSON the page
    //! sends (see `ui/app.js`), so a renamed argument or field fails here.

    use std::fs;
    use std::path::Path;

    use serde_json::{json, Value};
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::webview::InvokeRequest;
    use tauri::WebviewWindowBuilder;

    use super::with_commands;

    fn invoke<W: AsRef<tauri::Webview<tauri::test::MockRuntime>>>(
        webview: &W,
        cmd: &str,
        args: Value,
    ) -> Result<Value, Value> {
        get_ipc_response(
            webview,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                // The app's own origin, which differs per platform. Any other origin
                // is treated as a remote page and denied by the capability rules.
                url: if cfg!(any(windows, target_os = "android")) {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                }
                .parse()
                .unwrap(),
                body: InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|body| body.deserialize::<Value>().unwrap())
    }

    fn write(root: &Path, rel: &str, data: &[u8]) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn filter(defaults: &Value) -> Value {
        json!({ "ignore": defaults["ignore"], "onlyExtensions": [] })
    }

    #[test]
    fn saving_a_fingerprint_invalidates_only_affected_checks() {
        let app = with_commands(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for folder in ["card", "backup", "offsite", "other"] {
            write(root, &format!("{folder}/album/photo.json"), b"metadata");
        }
        let save = |path: &str| {
            invoke(
                &webview,
                "save_manifest",
                json!({
                    "folder": root.join("other"),
                    "output": root.join(path),
                    "algorithm": "blake3",
                    "filter": {},
                    "parallelFiles": 1,
                }),
            )
            .unwrap()
        };
        let export = || {
            invoke(
                &webview,
                "export_report",
                json!({ "path": root.join("check.csv") }),
            )
        };
        let reference = "reference.json";
        save(reference);
        for (kind, source, target) in [
            ("manifest", reference, reference),
            ("folder", "card", "offsite/album/photo.json"),
            ("folder", "card", "card/album/photo.json"),
        ] {
            let report = invoke(
                &webview,
                "run_verify",
                json!({
                    "source": { "kind": kind, "path": root.join(source) },
                    "destinations": [root.join("backup"), root.join("offsite")],
                    "options": {},
                }),
            )
            .unwrap();
            assert_eq!(report["destinations"][1]["summary"]["matched"], 1);
            assert_eq!(save("unrelated.json")["invalidatedReport"], false);
            export().unwrap();
            assert_eq!(save(target)["invalidatedReport"], true);
            assert!(export().is_err());
            write(root, target, b"metadata");
        }
    }

    #[test]
    fn page_commands_round_trip() {
        let app = with_commands(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let card = tempfile::tempdir().unwrap();
        let backup = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        for i in 1..=3 {
            write(
                card.path(),
                &format!("DCIM/IMG_{i}.CR3"),
                format!("raw {i}").as_bytes(),
            );
        }
        write(backup.path(), "DCIM/IMG_1.CR3", b"raw 1");
        write(backup.path(), "DCIM/IMG_2.CR3", b"raw X");

        let defaults = invoke(&webview, "defaults", json!({})).unwrap();
        assert!(defaults["ignore"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "Thumbs.db"));

        assert_eq!(
            invoke(&webview, "path_kind", json!({ "path": card.path() })).unwrap(),
            "folder"
        );

        let options = json!({
            "mode": "hash",
            "algorithm": "blake3",
            "filter": filter(&defaults),
            "matching": { "ignoreCase": false, "normalizeUnicode": true },
            "parallelFiles": 1,
        });
        let report = invoke(
            &webview,
            "run_verify",
            json!({
                "source": { "kind": "folder", "path": card.path() },
                "destinations": [backup.path()],
                "options": options,
            }),
        )
        .unwrap();
        let summary = &report["destinations"][0]["summary"];
        assert_eq!(summary["missing"], 1);
        assert_eq!(summary["corrupted"], 1);
        assert_eq!(summary["matched"], 1);
        assert_eq!(report["sourceFiles"], 3);
        assert_eq!(report["source"]["kind"], "folder");
        assert_eq!(report["destinations"][0]["files"][0]["status"], "missing");

        let csv = out.path().join("report.csv");
        invoke(&webview, "export_report", json!({ "path": csv })).unwrap();
        assert!(fs::read_to_string(&csv).unwrap().contains("Missing"));
        let inside = invoke(
            &webview,
            "export_report",
            json!({ "path": card.path().join("r.csv") }),
        );
        assert!(inside
            .unwrap_err()
            .as_str()
            .unwrap()
            .contains("never writes"));
        let backup_file = backup.path().join("DCIM/IMG_1.CR3");
        assert!(invoke(&webview, "export_report", json!({ "path": backup_file })).is_err());
        assert_eq!(fs::read(backup_file).unwrap(), b"raw 1");

        let copied = invoke(
            &webview,
            "copy_missing_files",
            json!({
                "source": card.path(),
                "destination": backup.path(),
                "paths": ["DCIM/IMG_3.CR3"],
                "algorithm": "blake3",
            }),
        )
        .unwrap();
        assert_eq!(copied["copied"], json!(["DCIM/IMG_3.CR3"]));
        assert_eq!(copied["skippedExisting"], json!([]));
        assert_eq!(copied["failed"], json!([]));

        let manifest = out.path().join("card.unlost.json");
        let saved = invoke(
            &webview,
            "save_manifest",
            json!({
                "folder": card.path(),
                "output": manifest,
                "algorithm": "sha256",
                "filter": filter(&defaults),
                "parallelFiles": 2,
            }),
        )
        .unwrap();
        assert_eq!(saved["status"], "saved");
        assert_eq!(saved["fileCount"], 3);
        assert_eq!(saved["algorithm"], "sha256");
        let refused = invoke(
            &webview,
            "save_manifest",
            json!({
                "folder": card.path(),
                "output": card.path().join("inside.json"),
                "algorithm": "blake3",
                "filter": filter(&defaults),
                "parallelFiles": 1,
            }),
        );
        assert!(refused
            .unwrap_err()
            .as_str()
            .unwrap()
            .contains("never writes"));

        let against_manifest = invoke(
            &webview,
            "run_verify",
            json!({
                "source": { "kind": "manifest", "path": manifest },
                "destinations": [backup.path()],
                "options": options,
            }),
        )
        .unwrap();
        let summary = &against_manifest["destinations"][0]["summary"];
        assert_eq!(
            (summary["matched"].clone(), summary["corrupted"].clone()),
            (json!(2), json!(1))
        );
        assert_eq!(against_manifest["options"]["algorithm"], "sha256");
        let original_fingerprint = fs::read(&manifest).unwrap();
        assert!(invoke(&webview, "export_report", json!({ "path": manifest })).is_err());
        assert_eq!(fs::read(&manifest).unwrap(), original_fingerprint);

        let missing = invoke(
            &webview,
            "run_verify",
            json!({
                "source": { "kind": "folder", "path": card.path() },
                "destinations": [out.path().join("nope")],
                "options": options,
            }),
        );
        assert!(missing
            .unwrap_err()
            .as_str()
            .unwrap()
            .contains("not a folder"));
        let stale = out.path().join("stale.csv");
        assert!(invoke(&webview, "export_report", json!({ "path": stale })).is_err());
        assert!(!stale.exists());
    }
}
