#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod desktop;
mod recognition;

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some("--self-test".as_ref()) {
        return match recognition::self_test() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(windows)]
    {
        desktop::run()
    }
    #[cfg(not(windows))]
    {
        eprintln!("Use Windows for dictation, or pass --self-test to check the embedded models.");
        ExitCode::FAILURE
    }
}
