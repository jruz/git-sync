use std::{fs, path, process, sync::atomic, thread};

use std::fmt::Write as _;

static NEXT_DIRECTORY: atomic::AtomicUsize = atomic::AtomicUsize::new(0);

pub struct Repository {
    pub project: path::PathBuf,
    pub root: path::PathBuf,
    pub upstream: path::PathBuf,
}

pub fn with_repository(test: impl FnOnce(&Repository) + Send) {
    let sequence = NEXT_DIRECTORY.fetch_add(1, atomic::Ordering::Relaxed);
    let directory = format!("git-sync-test-{}-{sequence}", std::process::id());
    let root = std::env::temp_dir().join(directory);
    assert!(!root.exists(), "fixture directory already exists");
    fs::create_dir_all(&root).expect("create unique fixture directory");
    let repository = Repository {
        project: root.join("project"),
        upstream: root.join("upstream"),
        root,
    };
    thread::scope(|scope| {
        let result = thread::Builder::new()
            .spawn_scoped(scope, || {
                initialize(&repository);
                test(&repository);
            })
            .expect("start fixture test thread")
            .join();
        fs::remove_dir_all(&repository.root).expect("remove fixture directory");
        result.expect("repository test failed");
    });
}

fn initialize(repository: &Repository) {
    git(
        &repository.root,
        &["init", "--bare", "--initial-branch=main", "remote.git"],
    );
    git(
        &repository.root,
        &["init", "--initial-branch=main", "upstream"],
    );
    write(&repository.upstream, "src/lib.rs", "initial source\n");
    write(&repository.upstream, "Cargo.toml", "initial package\n");
    write(&repository.upstream, "notes.txt", "initial notes\n");
    manifest(
        &repository.upstream,
        &[("src/**", "printf 'action\\n' >> .git/actions.log")],
    );
    commit(&repository.upstream, "initial");
    git(
        &repository.upstream,
        &["remote", "add", "origin", "../remote.git"],
    );
    git(
        &repository.upstream,
        &["push", "--set-upstream", "origin", "main"],
    );
    git(&repository.root, &["clone", "remote.git", "project"]);
}

pub fn git(directory: &path::Path, arguments: &[&str]) -> String {
    let output = process::Command::new("git")
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Sync Test")
        .env("GIT_AUTHOR_EMAIL", "sync-test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Sync Test")
        .env("GIT_COMMITTER_EMAIL", "sync-test@example.invalid")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 git output")
}

pub fn write(directory: &path::Path, file: &str, content: &str) {
    let destination = directory.join(file);
    let parent = destination.parent().expect("file parent");
    fs::create_dir_all(parent).expect("create file parent");
    fs::write(destination, content).expect("write fixture file");
}

pub fn manifest(directory: &path::Path, actions: &[(&str, &str)]) {
    let mut content = String::from("interval_seconds = 60\n");
    for (pattern, command) in actions {
        writeln!(
            content,
            "[[actions]]\npaths = [\"{pattern}\"]\ncommand = '''{command}'''"
        )
        .expect("format manifest");
    }
    write(directory, "git-sync.toml", &content);
}

pub fn commit(directory: &path::Path, message: &str) {
    git(directory, &["add", "--all"]);
    git(directory, &["commit", "--message", message]);
}

pub fn publish(repository: &Repository) {
    commit(&repository.upstream, "upstream change");
    git(&repository.upstream, &["push"]);
}

pub fn run(repository: &Repository) -> process::Output {
    invoke(&repository.project, &["--once"])
}

pub fn invoke(directory: &path::Path, arguments: &[&str]) -> process::Output {
    process::Command::new(env!("CARGO_BIN_EXE_git-sync"))
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_NAME", "Sync Test")
        .env("GIT_COMMITTER_EMAIL", "sync-test@example.invalid")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run sync binary")
}

pub fn succeeds(repository: &Repository) {
    let output = run(repository);
    assert!(output.status.success(), "sync failed: {output:?}");
}

pub fn log(repository: &Repository) -> String {
    let file = repository.project.join(".git/actions.log");
    fs::read_to_string(file).expect("read action log")
}

pub fn assert_no_actions(repository: &Repository) {
    assert!(!repository.project.join(".git/actions.log").exists());
}
