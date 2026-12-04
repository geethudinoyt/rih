fn main() {
    if let Err(error) = rih_desktop::run_ci_smoke() {
        eprintln!("native desktop runtime smoke failed: {error}");
        std::process::exit(1);
    }
}
