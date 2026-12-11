use std::fs;

use crate::utils::{binary, sync};

#[test]
fn sync_subcommand_is_removed() {
    let output = binary::run(&["sync"]);
    assert!(!output.status.success());
    let message = binary::stderr(&output);
    assert!(message.contains("unrecognized subcommand 'sync'"));
}

#[test]
fn sync_rejects_project_path_arguments() {
    let output = binary::run(&["--project", "."]);
    assert!(!output.status.success());
    let message = binary::stderr(&output);
    assert!(message.contains("unexpected argument '--project'"));
}

#[test]
fn matching_actions_run_once_in_order_from_project_root() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.upstream,
            "git-sync.toml",
            "interval_seconds = 60\n\
             [[actions]]\npaths = [\"src/**\", \"Cargo.toml\"]\n\
             command = \"test -f Cargo.toml && printf 'first\\\\n' >> .git/actions.log\"\n\
             [[actions]]\npaths = [\"Cargo.toml\"]\n\
             command = \"printf 'second\\\\n' >> .git/actions.log\"\n\
             [[actions]]\npaths = [\"src/**\"]\n\
             command = \"printf 'third\\\\n' >> .git/actions.log\"\n",
        );
        sync::publish(repository);
        sync::succeeds(repository);
        sync::assert_no_actions(repository);
        sync::write(&repository.upstream, "src/lib.rs", "updated source\n");
        sync::write(
            &repository.upstream,
            "src/nested/module.rs",
            "nested source\n",
        );
        sync::write(&repository.upstream, "Cargo.toml", "updated package\n");
        sync::publish(repository);

        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nsecond\nthird\n");
        assert_eq!(
            sync::git(&repository.project, &["status", "--porcelain"]),
            ""
        );
        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nsecond\nthird\n");
    });
}

#[test]
fn nonmatching_changes_are_pulled_without_actions() {
    sync::with_repository(|repository| {
        sync::write(&repository.upstream, "notes.txt", "updated notes\n");
        sync::publish(repository);
        sync::succeeds(repository);
        sync::assert_no_actions(repository);
        assert_eq!(
            fs::read_to_string(repository.project.join("notes.txt")).expect("read pulled file"),
            "updated notes\n"
        );
    });
}

#[test]
fn no_upstream_changes_run_no_actions() {
    sync::with_repository(|repository| {
        sync::succeeds(repository);
        sync::succeeds(repository);
        sync::assert_no_actions(repository);
    });
}

#[test]
fn local_commit_survives_rebase_without_triggering_its_paths() {
    sync::with_repository(|repository| {
        sync::write(&repository.project, "src/local.rs", "local source\n");
        sync::commit(&repository.project, "local work");
        sync::write(&repository.upstream, "notes.txt", "remote notes\n");
        sync::publish(repository);
        let upstream_head = sync::git(&repository.upstream, &["rev-parse", "HEAD"]);

        sync::succeeds(repository);
        sync::assert_no_actions(repository);
        assert_eq!(
            sync::git(&repository.project, &["log", "-1", "--format=%s"]),
            "local work\n"
        );
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD^"]),
            upstream_head
        );
        assert_eq!(
            fs::read_to_string(repository.project.join("src/local.rs")).expect("read local work"),
            "local source\n"
        );
    });
}

#[test]
fn local_only_commit_after_baseline_does_not_trigger_actions() {
    sync::with_repository(|repository| {
        sync::succeeds(repository);
        sync::write(&repository.project, "src/local.rs", "local-only source\n");
        sync::commit(&repository.project, "local-only change");
        let local_head = sync::git(&repository.project, &["rev-parse", "HEAD"]);

        sync::succeeds(repository);
        sync::assert_no_actions(repository);
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            local_head
        );
        sync::succeeds(repository);
        sync::assert_no_actions(repository);
    });
}

#[test]
fn dirty_worktrees_pull_and_run_actions_without_losing_local_edits() {
    for file in ["notes.txt", "untracked.txt", "staged.txt"] {
        sync::with_repository(|repository| {
            sync::write(&repository.project, file, "local work\n");
            if file == "staged.txt" {
                sync::git(&repository.project, &["add", file]);
            }
            sync::write(&repository.upstream, "src/lib.rs", "remote source\n");
            sync::publish(repository);
            let output = sync::run(repository);
            assert!(output.status.success(), "dirty pull failed: {output:?}");
            assert!(binary::stderr(&output).contains("dirty worktree"));
            assert_eq!(sync::log(repository), "action\n");
            let path = repository.project.join(file);
            let local = fs::read_to_string(path).expect("local file");
            assert_eq!(local, "local work\n");
        });
    }
}

#[test]
fn autostash_conflict_stops_actions_until_resolved() {
    sync::with_repository(|repository| {
        sync::write(&repository.project, "src/lib.rs", "local edit\n");
        sync::write(&repository.upstream, "src/lib.rs", "remote edit\n");
        sync::publish(repository);
        let output = sync::run(repository);
        assert!(!output.status.success(), "conflict succeeded: {output:?}");
        assert!(binary::stderr(&output).contains("autostash conflict"));
        sync::assert_no_actions(repository);

        sync::write(&repository.project, "src/lib.rs", "resolved\n");
        sync::git(&repository.project, &["add", "src/lib.rs"]);
        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "action\n");
    });
}

#[test]
fn rebase_conflict_fails_without_actions() {
    sync::with_repository(|repository| {
        sync::write(&repository.project, "src/lib.rs", "local conflict\n");
        sync::commit(&repository.project, "conflicting local work");
        sync::write(&repository.upstream, "src/lib.rs", "remote conflict\n");
        sync::publish(repository);

        let output = sync::run(repository);
        assert!(!output.status.success(), "conflict succeeded: {output:?}");
        sync::assert_no_actions(repository);
        assert_ne!(
            sync::git(
                &repository.project,
                &["diff", "--name-only", "--diff-filter=U"]
            ),
            ""
        );
    });
}

#[test]
fn failed_action_retries_without_changes_then_runs_following_action_once() {
    sync::with_repository(|repository| {
        prepare_retry(repository);
        assert_retry_failure(repository);
        sync::write(&repository.project, ".git/allow-action", "ready\n");

        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nretry\nretry\nlast\n");
        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nretry\nretry\nlast\n");
        assert_eq!(
            sync::git(&repository.project, &["status", "--porcelain"]),
            ""
        );
    });
}

#[test]
fn pending_actions_keep_their_original_commands_after_manifest_changes() {
    sync::with_repository(|repository| {
        prepare_retry(repository);
        assert_retry_failure(repository);
        sync::manifest(
            &repository.upstream,
            &[("src/**", "printf 'replacement\\n' >> .git/actions.log")],
        );
        sync::publish(repository);
        sync::write(&repository.project, ".git/allow-action", "ready\n");

        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nretry\nretry\nlast\n");
        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "first\nretry\nretry\nlast\n");
    });
}

fn prepare_retry(repository: &sync::Repository) {
    sync::manifest(
        &repository.upstream,
        &[
            ("src/**", "printf 'first\\n' >> .git/actions.log"),
            (
                "src/**",
                "printf 'retry\\n' >> .git/actions.log; test -f .git/allow-action",
            ),
            ("src/**", "printf 'last\\n' >> .git/actions.log"),
        ],
    );
    sync::publish(repository);
    sync::succeeds(repository);
    sync::assert_no_actions(repository);
    sync::write(&repository.upstream, "src/lib.rs", "trigger retry\n");
    sync::publish(repository);
}

fn assert_retry_failure(repository: &sync::Repository) {
    let output = sync::run(repository);
    assert!(
        !output.status.success(),
        "failed command succeeded: {output:?}"
    );
    assert_eq!(sync::log(repository), "first\nretry\n");
    assert_eq!(
        sync::git(&repository.project, &["status", "--porcelain"]),
        ""
    );
}

#[test]
fn malformed_manifests_are_rejected_without_actions() {
    for (manifest, expected) in [
        (
            "interval_seconds = 60\nunknown = true\nactions = []\n",
            "unknown",
        ),
        ("actions = []\n", "interval_seconds"),
        ("interval_seconds = 0\nactions = []\n", "nonzero"),
        (
            "interval_seconds = 60\n[[actions]]\npaths = [\"[\"]\ncommand = 'true'\n",
            "glob",
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = [\"src/**\"]\n",
            "command",
        ),
        (
            "interval_seconds = 60\n[[actions]]\ncommand = 'true'\n",
            "paths",
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = [\"src/**\"]\ncommand = 'true'\nunknown = true\n",
            "unknown",
        ),
    ] {
        sync::with_repository(|repository| {
            sync::write(&repository.project, "git-sync.toml", manifest);
            sync::commit(&repository.project, "invalid manifest");
            let output = sync::run(repository);
            assert!(
                !output.status.success(),
                "invalid manifest succeeded: {output:?}"
            );
            let message = format!("{}{}", binary::stdout(&output), binary::stderr(&output));
            assert!(message.contains(expected), "{message}");
            sync::assert_no_actions(repository);
        });
    }
}
