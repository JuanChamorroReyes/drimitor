//! Incrusta el icono, la versión y el manifiesto en el .exe.

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=DRIMITOR_TEST_API");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let assets = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let assets = assets.display().to_string().replace('\\', "/");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let commas = version.replace('.', ",");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{assets}/drimitor.ico"
1 24 "{assets}/app.manifest"
1 VERSIONINFO
FILEVERSION {commas},0
PRODUCTVERSION {commas},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "0C0A04B0"
    BEGIN
      VALUE "CompanyName", "Juan Chamorro"
      VALUE "FileDescription", "Drimitor"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Drimitor"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0C0A, 1200
  END
END
"#
    );
    let (src, obj) = (out.join("app.rc"), out.join("app.o"));
    fs::write(&src, rc).unwrap();
    // windres llama a gcc para preprocesar: necesita a su lado el resto de w64devkit.
    let kit = PathBuf::from(env::var("USERPROFILE").unwrap_or_default()).join("w64devkit/bin");
    let mut cmd = Command::new(if kit.join("windres.exe").exists() {
        kit.join("windres.exe")
    } else {
        "windres".into()
    });
    let path = env::var("PATH").unwrap_or_default();
    cmd.env("PATH", format!("{};{path}", kit.display()));
    let ok = cmd.arg("--codepage=65001").arg(&src).arg(&obj).status().is_ok_and(|s| s.success());
    assert!(ok, "windres falló: hace falta w64devkit o MinGW");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
