use std::io;

use oouu_core::hardware::observe_local_hardware;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    serde_json::to_writer_pretty(io::stdout().lock(), &observe_local_hardware())?;
    println!();
    Ok(())
}
