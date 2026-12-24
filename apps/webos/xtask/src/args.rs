//! A task's command line, and the commands it runs.

use std::process::Command;

use crate::Result;

/// The command line after the task: options are taken out as they are read.
pub struct Args(pub Vec<String>);

impl Args {
    pub fn flag(&mut self, name: &str) -> bool {
        let found = self.0.iter().position(|a| a == name);
        found.map(|i| self.0.remove(i)).is_some()
    }

    pub fn value(&mut self, name: &str) -> Result<Option<String>> {
        if let Some(i) = self.0.iter().position(|a| a == name) {
            if i + 1 >= self.0.len() {
                return Err(format!("{name} needs a value").into());
            }
            let value = self.0.remove(i + 1);
            self.0.remove(i);
            return Ok(Some(value));
        }
        let prefix = format!("{name}=");
        Ok(self.0.iter().position(|a| a.starts_with(&prefix)).map(|i| self.0.remove(i)[prefix.len()..].to_owned()))
    }

    /// What is left: the positional arguments, or an error naming an option no task reads.
    pub fn done(self) -> Result<Vec<String>> {
        match self.0.iter().find(|a| a.starts_with('-')) {
            Some(unknown) => Err(format!("unknown option {unknown} (--help lists them)").into()),
            None => Ok(self.0),
        }
    }
}

/// Runs a command, failing if it does.
pub fn run_command(mut command: Command) -> Result<()> {
    eprintln!("> {command:?}");
    let status = command.status().map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", command.get_program()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        Args(list.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn reads_flags_and_values() {
        let mut a = args(&["--no-build", "--binary", "x/pley", "--out=dist", "file.ipk"]);
        assert!(a.flag("--no-build"));
        assert!(!a.flag("--locked"));
        assert_eq!(a.value("--binary").unwrap().as_deref(), Some("x/pley"));
        assert_eq!(a.value("--out").unwrap().as_deref(), Some("dist"));
        assert_eq!(a.value("--strip").unwrap(), None);
        assert_eq!(a.done().unwrap(), ["file.ipk"]);
        assert!(args(&["--binary"]).value("--binary").is_err());
        assert!(args(&["--bogus"]).done().is_err());
    }
}
