//! Compile translation catalogs for `navifast-core`.

#[path = "../../build_support/catalogs.rs"]
mod catalogs;

fn main() {
    let manifest_dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"),
    );
    let workspace_root = manifest_dir
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let catalogs_script = workspace_root.join("build_support/catalogs.rs");
    let i18n_dir = workspace_root.join("assets/i18n");
    println!("cargo:rerun-if-changed={}", catalogs_script.display());
    println!("cargo:rerun-if-changed={}", i18n_dir.display());
    let output =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    let mut modules = Vec::new();
    for entry in std::fs::read_dir(&i18n_dir).expect("translation directory") {
        let path = entry.expect("translation entry").path();
        if path.extension().is_some_and(|ext| ext == "po") {
            let filename = path.file_stem().expect("catalog filename");
            let module = filename
                .to_str()
                .expect("catalog identifier")
                .replace('-', "_")
                .to_ascii_lowercase();
            assert!(
                module
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "invalid catalog identifier"
            );
            let generated = output.join(filename).with_extension("rs");
            catalogs::compile(&path, &generated)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            modules.push(format!("#[path = {generated:?}]\nmod {module};\n"));
        }
    }
    // Generated files are modules so they retain their own module attributes.
    // Sort directory entries for reproducible builds.
    modules.sort();
    std::fs::write(output.join("catalogs.rs"), modules.concat()).expect("catalog module index");
}
