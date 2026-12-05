use std::collections::BTreeMap;
use std::fmt::Write;

use super::{Compiled, Diagnostic, FileInput, Graph, MAX_SOURCE_BYTES, Node, Operation, PortType};

impl Compiled {
    pub fn parse(source: &str) -> Result<Self, Diagnostic> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Diagnostic::graph("The workflow script is too long."));
        }
        let mut lines = source.lines().enumerate().filter_map(|(index, line)| {
            let line = line.trim();
            (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
        });
        if lines.next().is_none_or(|(_, line)| line != "oouu 1") {
            return Err(Diagnostic::graph("Start the script with oouu 1."));
        }
        let Some((_, name)) = lines.next().and_then(|(line, value)| {
            value
                .strip_prefix("workflow ")
                .map(|name| (line, name.trim()))
        }) else {
            return Err(Diagnostic::graph(
                "Give the workflow a name on the second line.",
            ));
        };
        let mut graph = Graph {
            name: name.to_owned(),
            inputs: Vec::new(),
            steps: Vec::new(),
            outputs: BTreeMap::new(),
        };
        for (line, declaration) in lines {
            graph.declare(declaration).map_err(|message| Diagnostic {
                line: Some(line),
                message: message.to_owned(),
            })?;
        }
        graph.compile()
    }

    pub fn source(&self) -> String {
        let mut source = format!("oouu 1\nworkflow {}\n", self.graph.name);
        for input in &self.graph.inputs {
            let _ = writeln!(source, "input {}: {}", input.name, input.kind.name());
        }
        for node in &self.graph.steps {
            let spec = node.op.spec();
            let args = spec
                .inputs
                .iter()
                .map(|port| format!("{}: {}", port.name, node.args[port.name]))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(source, "step {} = {}({args})", node.name, spec.name);
            if let Some(options) = &node.spending {
                let _ = writeln!(
                    source,
                    "configure {} = {}",
                    node.name,
                    serde_json::json!(options)
                );
            }
        }
        for (name, value) in &self.graph.outputs {
            let _ = writeln!(source, "output {name} = {value}");
        }
        source
    }
}

fn split(value: &str, separator: char) -> Result<(&str, &str), &'static str> {
    value
        .split_once(separator)
        .map(|(left, right)| (left.trim(), right.trim()))
        .ok_or("The declaration is incomplete.")
}

impl Graph {
    fn declare(&mut self, declaration: &str) -> Result<(), &'static str> {
        let (keyword, rest) = split(declaration, ' ')?;
        match keyword {
            "input" => {
                let (name, kind) = split(rest, ':')?;
                let kind = match kind {
                    "csv" => PortType::Csv,
                    "xlsx" => PortType::Xlsx,
                    "txt" => PortType::Txt,
                    "ics" => PortType::Ics,
                    _ => return Err("Choose a supported file type."),
                };
                self.inputs.push(FileInput {
                    name: name.to_owned(),
                    kind,
                });
            }
            "step" => {
                let (name, expression) = split(rest, '=')?;
                let (op, args) = split(expression, '(')?;
                let spec = Operation::specs()
                    .into_iter()
                    .find(|spec| spec.name == op)
                    .ok_or("Choose an operation from the task palette.")?;
                let args = args
                    .strip_suffix(')')
                    .ok_or("Close the operation with a parenthesis.")?;
                let mut bindings = BTreeMap::new();
                for arg in args.split(',') {
                    let (port, value) = split(arg, ':')?;
                    if bindings.insert(port.to_owned(), value.to_owned()).is_some() {
                        return Err("Connect each input once.");
                    }
                }
                self.steps.push(Node {
                    name: name.to_owned(),
                    op: spec.op,
                    args: bindings,
                    spending: None,
                });
            }
            "configure" => {
                let (name, settings) = split(rest, '=')?;
                let node = self
                    .steps
                    .last_mut()
                    .filter(|node| node.name == name && node.spending.is_none())
                    .ok_or("Put spending settings directly after their step, once.")?;
                node.spending = Some(
                    serde_json::from_str(settings).map_err(|_| "Check the spending settings.")?,
                );
            }
            "output" => {
                let (name, value) = split(rest, '=')?;
                if self
                    .outputs
                    .insert(name.to_owned(), value.to_owned())
                    .is_some()
                {
                    return Err("Each result needs a different name.");
                }
            }
            _ => return Err("Use input, step, configure, or output on this line."),
        }
        Ok(())
    }
}
