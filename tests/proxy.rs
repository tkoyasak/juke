use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROXY: &str = env!("CARGO_BIN_EXE_jj-git");

fn isolated(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}

fn git(repo: &Path, args: &[&str]) -> Output {
    isolated(PROXY)
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn repo_with_hook(name: &str, hook: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["init", "-q", "--bare", "../remote"],
        &["remote", "add", "origin", "../remote"],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a",
        ],
    ] {
        let output = git(&repo, args);
        assert!(output.status.success(), "{}", stderr(&output));
    }
    let path = repo.join(".git/hooks/pre-push");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\n{hook}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    repo
}

fn push(repo: &Path) -> Output {
    git(repo, &["push", "--no-verify", "origin", "main"])
}

fn remote_has_main(repo: &Path) -> bool {
    git(&repo.join("../remote"), &["rev-parse", "--verify", "main"])
        .status
        .success()
}

#[test]
fn rejecting_hook_stops_the_push() {
    let repo = repo_with_hook("reject", "exit 1");
    assert!(!push(&repo).status.success());
    assert!(!remote_has_main(&repo));
}

#[test]
fn hook_may_run_the_proxy_itself() {
    let repo = repo_with_hook("nested", &format!("'{PROXY}' --version"));
    let output = push(&repo);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(remote_has_main(&repo));
}

#[test]
fn exec_loop_is_reported() {
    let output = isolated("/bin/sh")
        .args(["-c", r#"JJ_GIT_PID=$$ exec "$0" --version"#, PROXY])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("runs jj-git again"));
}
