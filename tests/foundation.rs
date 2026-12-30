#[test]
fn ct_fnd_01_library_and_binary_build() {
    let _: fn() -> std::process::ExitCode = crontray::app::run;
    assert!(std::path::Path::new(env!("CARGO_BIN_EXE_crontray")).is_file());
}
