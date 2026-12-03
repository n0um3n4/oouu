use std::{env, io};

use oouu_core::model_candidate::evaluation_candidate;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let candidate = evaluation_candidate()?;
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None, None) => serde_json::to_writer_pretty(io::stdout().lock(), &candidate)?,
        (Some("--verify"), None) => {
            let verified = candidate.verify_bytes(io::stdin().lock())?;
            serde_json::to_writer_pretty(io::stdout().lock(), &verified)?;
        }
        _ => return Err("usage: model_candidate [--verify]".into()),
    }
    println!();
    Ok(())
}
