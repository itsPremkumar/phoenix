use std::process::Output;
use std::time::Duration;

#[derive(Debug)]
pub(crate) enum Outcome {
    Exited(Output),
    TimedOut,
}

pub(crate) async fn run_bounded(
    program: &str,
    args: &[&str],
    budget: Duration,
) -> std::io::Result<Outcome> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let child = cmd.spawn()?;
    match tokio::time::timeout(budget, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(Outcome::Exited(output)),
        Ok(Err(e)) => Err(e),
        Err(_elapsed) => Ok(Outcome::TimedOut),
    }
}

pub(crate) fn first_version_field(stdout: &str) -> Option<String> {
    let line = stdout.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut fields = line.split_whitespace();
    let _name = fields.next()?;
    let version = fields.next()?;
    Some(version.to_string())
}
