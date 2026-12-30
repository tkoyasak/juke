use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt, parent_id};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};

const REAL_GIT: &str = env!("REAL_GIT", "set REAL_GIT to the absolute path of git");
const _: () = assert!(
    matches!(REAL_GIT.as_bytes(), [b'/', ..]),
    "REAL_GIT must be an absolute path"
);

const PID_VAR: &str = "JUKE_PID";

fn main() {
    // Comparing REAL_GIT with current_exe would miss copies and wrapper scripts
    // that exec back here. A plain marker variable would reject a hook that
    // runs jj itself. A loop comes back as this process or as its direct child,
    // while a hook is always at least one real git further down.
    let pid = std::process::id();
    let previous = std::env::var(PID_VAR).ok().and_then(|pid| pid.parse().ok());
    if previous.is_some_and(|previous: u32| previous == pid || previous == parent_id()) {
        eprintln!("juke: {REAL_GIT} runs juke again; rebuild with REAL_GIT set to the real git");
        exit(1);
    }

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let porcelain_push =
        push_index(&args).is_some_and(|push| args[push..].iter().any(|arg| arg == "--porcelain"));
    let mut git = Command::new(REAL_GIT);
    if let Some(root) = workspace_root(&args) {
        git.current_dir(root);
    }
    git.args(allow_hooks(args)).env(PID_VAR, pid.to_string());
    let error = if porcelain_push {
        match run_porcelain_push(&mut git) {
            Ok(code) => exit(code),
            Err(error) => error,
        }
    } else {
        git.exec()
    };
    eprintln!("juke: cannot run {REAL_GIT}: {error}");
    exit(127);
}

fn run_porcelain_push(git: &mut Command) -> io::Result<i32> {
    let mut child = git.stdout(Stdio::piped()).spawn()?;
    let output = child.stdout.take().expect("stdout is piped");
    let report = split_report(output, &mut io::stderr())?;
    io::stdout().write_all(&report)?;
    let status = child.wait()?;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

/// Returns git's push report and forwards the hook output before it to `hooks`.
///
/// Hooks inherit git's stdout, and jj fails to parse a report with anything in
/// front of it, although the push has already reached the remote by then.
fn split_report(output: impl Read, hooks: &mut impl Write) -> io::Result<Vec<u8>> {
    let mut output = BufReader::new(output);
    let mut report = Vec::new();
    let mut line = Vec::new();
    while output.read_until(b'\n', &mut line)? > 0 {
        // Hook output without a final newline ends up on the header line, so
        // matching only at the start of a line would miss the header.
        let is_ref_status = line.get(1) == Some(&b'\t');
        let header = line.windows(3).rposition(|bytes| bytes == b"To ");
        match header {
            Some(start) if !is_ref_status => {
                hooks.write_all(&report)?;
                hooks.write_all(&line[..start])?;
                report = line.split_off(start);
            }
            _ if report.is_empty() => hooks.write_all(&line)?,
            _ => report.extend_from_slice(&line),
        }
        line.clear();
    }
    Ok(report)
}

/// Returns the root of the jj workspace to push from, if jj started the push.
///
/// jj passes `--git-dir` and stays in the user's directory. Git then takes that
/// directory for the top of the work tree, and skips the hooks of a relative
/// `core.hooksPath` that it does not find there.
fn workspace_root(args: &[OsString]) -> Option<PathBuf> {
    let push = push_index(args)?;
    // Not for a relative path: it would lead elsewhere from the root.
    let started_by_jj = args[..push]
        .windows(2)
        .any(|pair| pair[0] == "--git-dir" && Path::new(&pair[1]).is_absolute());
    if !started_by_jj {
        return None;
    }
    // Not the parent of the Git directory: a secondary workspace is elsewhere.
    let current = std::env::current_dir().ok()?;
    let root = current.ancestors().find(|dir| dir.join(".jj").is_dir())?;
    Some(root.to_path_buf())
}

fn allow_hooks(mut args: Vec<OsString>) -> Vec<OsString> {
    let Some(push) = push_index(&args) else {
        return args;
    };
    let end = args[push..]
        .iter()
        .position(|arg| arg == "--")
        .map_or(args.len(), |offset| push + offset);
    let mut index = 0;
    args.retain(|arg| {
        let keep = !(push..end).contains(&index) || arg != "--no-verify";
        index += 1;
        keep
    });
    args
}

fn push_index(args: &[OsString]) -> Option<usize> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        match arg.to_str() {
            Some("push") => return Some(index),
            Some(
                "-c" | "-C" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
                | "--super-prefix" | "--attr-source",
            ) => index += 2,
            _ if arg.as_encoded_bytes().starts_with(b"-") => index += 1,
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(input: &str, expected: &str) {
        let output = allow_hooks(input.split(' ').map(OsString::from).collect());
        assert_eq!(output, expected.split(' ').collect::<Vec<_>>());
    }

    #[test]
    fn push_loses_no_verify() {
        check(
            "--git-dir /r push --porcelain --no-verify o a:b",
            "--git-dir /r push --porcelain o a:b",
        );
    }

    #[test]
    fn other_commands_keep_no_verify() {
        check("commit --no-verify", "commit --no-verify");
    }

    #[test]
    fn option_value_named_push_is_not_the_subcommand() {
        check("-C push commit --no-verify", "-C push commit --no-verify");
    }

    #[test]
    fn arguments_after_the_separator_are_kept() {
        check("push --no-verify -- --no-verify", "push -- --no-verify");
    }

    fn check_split(hook_output: &str) {
        let report = "To /r\n!\ta:b\t[remote rejected] (Go To docs)\nDone\n";
        let mut hooks = Vec::new();
        let output = format!("{hook_output}{report}");
        assert_eq!(
            split_report(output.as_bytes(), &mut hooks).unwrap(),
            report.as_bytes()
        );
        assert_eq!(hooks, hook_output.as_bytes());
    }

    #[test]
    fn hook_output_is_separated_from_the_report() {
        check_split("");
        check_split("lint ok\n");
        check_split("no final newline");
        check_split("To fix, run x\nDone\n");
    }
}
