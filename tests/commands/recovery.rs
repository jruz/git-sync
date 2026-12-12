use std::{fs, path};

use crate::utils::{binary, sync};

fn assert_silent_cycle(directory: &path::Path) {
    let output = sync::invoke(directory, &["--once"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(binary::stdout(&output), "");
    assert_eq!(binary::stderr(&output), "");
}

fn assert_clean(repository: &sync::Repository) {
    assert_eq!(
        sync::git(&repository.project, &["status", "--porcelain"]),
        ""
    );
}

#[test]
fn pending_actions_reject_another_manifest_directory_before_pull_or_execution() {
    sync::with_repository(|repository| {
        sync::manifest(
            &repository.upstream,
            &[(
                "src/**",
                "pwd >> \"$(git rev-parse --git-path action-context)\"; test -f \"$(git rev-parse --git-path allow-action)\"",
            )],
        );
        let upstream_child = repository.upstream.join("child");
        let child = repository.project.join("child");
        sync::manifest(
            &upstream_child,
            &[("src/**", "printf 'child\\n' >> ../.git/actions.log")],
        );
        sync::publish(repository);
        sync::succeeds(repository);
        sync::write(&repository.upstream, "src/lib.rs", "trigger root action\n");
        sync::publish(repository);

        let failed = sync::run(repository);
        assert!(!failed.status.success(), "{failed:?}");
        let context_file = repository.project.join(".git/action-context");
        let root = fs::canonicalize(&repository.project).expect("canonical project directory");
        let context = format!("{}\n", root.display());
        assert_eq!(
            fs::read_to_string(&context_file).expect("read failed action context"),
            context
        );
        let pending_head = sync::git(&repository.project, &["rev-parse", "HEAD"]);
        sync::write(&repository.upstream, "notes.txt", "later remote update\n");
        sync::publish(repository);
        sync::write(&repository.project, ".git/allow-action", "ready\n");

        let rejected = sync::invoke(&child, &["--once"]);
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(
            binary::stderr(&rejected).contains("pending synchronization belongs to"),
            "{rejected:?}"
        );
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            pending_head
        );
        assert_eq!(
            fs::read_to_string(&context_file).expect("read unchanged action context"),
            context
        );
        sync::assert_no_actions(repository);
        assert_clean(repository);

        sync::succeeds(repository);
        let completed_context = context.repeat(2);
        assert_eq!(
            fs::read_to_string(&context_file).expect("read resumed action context"),
            completed_context
        );
        assert_silent_cycle(&repository.project);
        assert_silent_cycle(&child);
        assert_silent_cycle(&repository.project);
        assert_eq!(
            fs::read_to_string(&context_file).expect("read completed action context"),
            completed_context
        );
        sync::assert_no_actions(repository);
        assert_clean(repository);
    });
}

#[test]
fn nested_manifest_matches_relative_paths_and_executes_in_its_directory_once() {
    sync::with_repository(|repository| {
        let upstream_nested = repository.upstream.join("apps/example");
        sync::manifest(
            &upstream_nested,
            &[("src/**", "printf 'nested\\n' >> ../../.git/nested.log")],
        );
        sync::write(
            &repository.upstream,
            "apps/example/src/lib.rs",
            "initial nested source\n",
        );
        sync::publish(repository);
        sync::git(&repository.project, &["pull", "--rebase"]);
        let nested = repository.project.join("apps/example");
        let log = repository.project.join(".git/nested.log");
        assert_silent_cycle(&nested);

        sync::write(&repository.upstream, "src/lib.rs", "outside source\n");
        sync::publish(repository);
        let outside = sync::invoke(&nested, &["--once"]);
        assert!(outside.status.success(), "{outside:?}");
        assert!(!log.exists());
        sync::assert_no_actions(repository);
        assert_silent_cycle(&nested);

        sync::write(
            &repository.upstream,
            "apps/example/src/lib.rs",
            "updated nested source\n",
        );
        sync::publish(repository);
        let updated = sync::invoke(&nested, &["--once"]);
        assert!(updated.status.success(), "{updated:?}");
        assert_eq!(
            fs::read_to_string(&log).expect("read nested log"),
            "nested\n"
        );
        assert_silent_cycle(&nested);
        assert_eq!(
            fs::read_to_string(&log).expect("read nested log"),
            "nested\n"
        );
        sync::assert_no_actions(repository);
        assert_clean(repository);
    });
}

#[test]
fn advanced_head_keeps_recoverable_changes_after_invalid_pulled_manifest() {
    sync::with_repository(|repository| {
        assert_silent_cycle(&repository.project);
        sync::write(&repository.upstream, "src/lib.rs", "recoverable update\n");
        sync::write(
            &repository.upstream,
            "git-sync.toml",
            "interval_seconds = 60\nunknown = true\nactions = []\n",
        );
        sync::publish(repository);
        let updated_head = sync::git(&repository.upstream, &["rev-parse", "HEAD"]);

        let failed = sync::run(repository);
        assert!(!failed.status.success(), "{failed:?}");
        assert!(binary::stderr(&failed).contains("unknown"), "{failed:?}");
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            updated_head
        );
        sync::assert_no_actions(repository);
        sync::manifest(
            &repository.project,
            &[("src/**", "printf 'action\\n' >> .git/actions.log")],
        );
        sync::commit(&repository.project, "repair manifest");
        assert_eq!(
            sync::git(
                &repository.project,
                &["diff", "--name-only", "HEAD^", "HEAD"]
            ),
            "git-sync.toml\n"
        );

        sync::succeeds(repository);
        assert_eq!(sync::log(repository), "action\n");
        assert_silent_cycle(&repository.project);
        assert_eq!(sync::log(repository), "action\n");
        assert_clean(repository);
    });
}

#[test]
fn failed_pull_without_head_advance_does_not_replay_local_commits() {
    sync::with_repository(|repository| {
        assert_silent_cycle(&repository.project);
        let original_head = sync::git(&repository.project, &["rev-parse", "HEAD"]);
        sync::git(
            &repository.project,
            &["remote", "set-url", "origin", "../missing.git"],
        );
        let failed = sync::run(repository);
        assert!(!failed.status.success(), "{failed:?}");
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            original_head
        );
        sync::assert_no_actions(repository);
        sync::write(&repository.project, "src/new.rs", "local outage work\n");
        sync::commit(&repository.project, "local work during outage");
        let local_head = sync::git(&repository.project, &["rev-parse", "HEAD"]);
        sync::git(
            &repository.project,
            &["remote", "set-url", "origin", "../remote.git"],
        );

        assert_silent_cycle(&repository.project);
        assert_silent_cycle(&repository.project);
        sync::assert_no_actions(repository);
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            local_head
        );
        assert_clean(repository);
    });
}
