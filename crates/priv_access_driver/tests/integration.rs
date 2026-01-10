use std::path::PathBuf;
use std::process::Command;

#[test]
fn priv_access_fixture() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.join("../..");
    let fixture_manifest = root.join("tests/fixtures/priv_access_example/Cargo.toml");
    let wrapper = wrapper_path(&root);

    let status = Command::new("cargo")
        .arg("test")
        .arg("--manifest-path")
        .arg(&fixture_manifest)
        .arg("-p")
        .arg("example")
        .current_dir(&root)
        .env("RUSTC_WRAPPER", wrapper)
        .env("RUSTUP_TOOLCHAIN", "nightly")
        .status()
        .expect("failed to run cargo");

    assert!(status.success(), "fixture tests failed");
}

fn wrapper_path(root: &PathBuf) -> PathBuf {
    if let Ok(wrapper) = std::env::var("CARGO_BIN_EXE_priv_access_driver") {
        return PathBuf::from(wrapper);
    }

    let mut path = root.join("target/debug/priv_access_driver");
    if cfg!(windows) {
        path.set_extension("exe");
    }

    if path.exists() {
        return path;
    }

    let status = Command::new("cargo")
        .arg("build")
        .arg("-p")
        .arg("priv_access_driver")
        .current_dir(root)
        .status()
        .expect("failed to build priv_access_driver");

    assert!(status.success(), "failed to build priv_access_driver");
    path
}
