use std::env;
use std::io::{self, Write};

use oouu_core::model_candidate::CpuCandidate;

const USAGE: &str = "usage: model_candidate [--candidate PROFILE] [--verify]";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut selected: Option<CpuCandidate> = None;
    let mut verify = false;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--candidate" if selected.is_none() => {
                selected = Some(args.next().ok_or(USAGE)?.parse()?)
            }
            "--verify" if !verify => verify = true,
            _ => return Err(USAGE.into()),
        }
    }
    let candidate = selected.unwrap_or(CpuCandidate::Small).manifest()?;
    let mut output = io::stdout().lock();
    if verify {
        let verified = candidate.verify_bytes(io::stdin().lock())?;
        serde_json::to_writer_pretty(&mut output, &verified)?;
    } else {
        serde_json::to_writer_pretty(&mut output, &candidate)?;
    }
    writeln!(output)?;
    Ok(())
}
