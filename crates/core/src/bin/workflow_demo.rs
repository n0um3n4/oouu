//! Run an offline example with the inputs packaged in oouu-core.

use std::error::Error;
use std::io::{self, Write};

use oouu_core::demos::{CATALOG, Demo};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let requested = arguments.next();
    if arguments.next().is_some() {
        return Err("usage: workflow_demo [--list | --all | demo-id]".into());
    }
    let mut output = io::stdout().lock();
    let id = requested
        .as_deref()
        .map(|value| value.to_str().ok_or("invalid demo ID"))
        .transpose()?;
    match id {
        None | Some("--list") => {
            for demo in CATALOG {
                writeln!(output, "{}\t{}", demo.id, demo.title)?;
            }
        }
        Some("--all") => {
            let reports = CATALOG
                .iter()
                .map(|demo| demo.run())
                .collect::<Result<Vec<_>, _>>()?;
            serde_json::to_writer_pretty(&mut output, &reports)?;
            writeln!(output)?;
        }
        Some(id) => {
            let demo = Demo::find(id).ok_or("unknown demo ID; use --list")?;
            serde_json::to_writer_pretty(&mut output, &demo.run()?)?;
            writeln!(output)?;
        }
    }
    Ok(())
}
