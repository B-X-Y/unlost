fn main() {
    // The UI is embedded into the binary. Watch the whole folder so that adding a
    // new file (not only editing an already-embedded one) triggers a rebuild.
    println!("cargo:rerun-if-changed=ui");
    tauri_build::build()
}
