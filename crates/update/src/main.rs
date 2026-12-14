//! `review3d-update.exe`: see the crate's documentation (`lib.rs`) and app-update's
//! README.

fn main() -> std::process::ExitCode {
    app_update::main(&review_update::APP)
}
