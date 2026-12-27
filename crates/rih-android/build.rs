fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        // NDK r29 removed libnativewindow; its ANativeWindow symbols now live in
        // libandroid (which is also linked). Provide an empty archive so the
        // `-lnativewindow` link flag from ndk-sys still resolves.
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set"));
        let archive = out.join("libnativewindow.a");
        std::fs::write(&archive, b"!<arch>\n").expect("write empty archive");
        println!("cargo:rustc-link-search=native={}", out.display());
    }
}
