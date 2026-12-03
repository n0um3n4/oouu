use std::{env, io};

use oouu_core::hardware::observe_linux_memory;
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let report = json!({
        "os": env::consts::OS,
        "architecture": env::consts::ARCH,
        "memory": observe_linux_memory(),
    });
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    println!();
    Ok(())
}
