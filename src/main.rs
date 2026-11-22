use std::process;

use agent_launcher::run_with_mode;

fn main() {
    match run_with_mode(false) {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("agent-launcher: {err}");
            process::exit(err.exit_code());
        }
    }
}
