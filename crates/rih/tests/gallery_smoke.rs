use std::process::Command;

#[test]
fn gallery_example_runs_and_writes_a_png() {
    let target = std::env::temp_dir().join("rih-gallery-smoke.png");
    let _ = std::fs::remove_file(&target);
    let status = Command::new("cargo")
        .args(["run", "-p", "rih", "--example", "gallery", "--"])
        .arg(&target)
        .status()
        .expect("cargo runs");
    assert!(status.success(), "gallery example exited with {status}");
    let metadata = std::fs::metadata(&target).expect("gallery PNG exists");
    assert!(metadata.len() > 1024, "gallery PNG is non-trivial");
    let _ = std::fs::remove_file(&target);
}
