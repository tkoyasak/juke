use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::process::{Command, exit};

const REAL_GIT: &str = env!("REAL_GIT", "set REAL_GIT to the absolute path of git");
const _: () = assert!(
    matches!(REAL_GIT.as_bytes(), [b'/', ..]),
    "REAL_GIT must be an absolute path"
);

const PID_VAR: &str = "JJ_GIT_PID";

fn main() {
    // Comparing REAL_GIT with current_exe would miss copies and wrapper scripts
    // that exec back here. A plain marker variable would reject a hook that
    // runs jj itself. exec keeps the PID, so only a real loop sees its own.
    let pid = std::process::id().to_string();
    if std::env::var_os(PID_VAR).is_some_and(|previous| previous == *pid) {
        eprintln!(
            "jj-git: {REAL_GIT} runs jj-git again; rebuild with REAL_GIT set to the real git"
        );
        exit(1);
    }

    let args = allow_hooks(std::env::args_os().skip(1).collect());
    let error = Command::new(REAL_GIT).args(args).env(PID_VAR, pid).exec();
    eprintln!("jj-git: cannot execute {REAL_GIT}: {error}");
    exit(127);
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
}
