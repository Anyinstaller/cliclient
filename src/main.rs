use std::process::ExitCode;

fn main() -> ExitCode {
    match cliclient::run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!(
                "error: {}",
                cliclient::sanitize_terminal_text(&format!("{error:#}"))
            );
            ExitCode::from(2)
        }
    }
}
