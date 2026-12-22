fn main() {
    // RIH_SMOKE_GPU=1 exercises the wgpu presenter instead of the software one.
    let result = if std::env::var_os("RIH_SMOKE_GPU").is_some() {
        rih_desktop::run_gpu_ci_smoke()
    } else {
        rih_desktop::run_ci_smoke()
    };
    if let Err(error) = result {
        eprintln!("native desktop runtime smoke failed: {error}");
        std::process::exit(1);
    }
}
