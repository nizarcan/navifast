//! Compile translation test fixture and embed native Windows resources.

#[path = "build_support/catalogs.rs"]
mod catalogs;

fn main() {
    println!("cargo:rerun-if-changed=build_support/catalogs.rs");
    println!("cargo:rerun-if-changed=tests/fixtures/translation.po");
    let output =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    catalogs::compile(
        std::path::Path::new("tests/fixtures/translation.po"),
        &output.join("test_translation.rs"),
    )
    .expect("translation regression fixture");
    std::fs::write(
        output.join("test_catalog.rs"),
        format!(
            "#[path = {:?}]\nmod fixture;\n",
            output.join("test_translation.rs")
        ),
    )
    .expect("test catalog module index");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=packaging/windows/navifast.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("packaging/windows/navifast.ico")
            .set("ProductName", "Navifast")
            .set("FileDescription", "A native Navidrome client");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=Windows resources not embedded: {error}");
        }
    }
}
