use std::{fs, path};

use crate::utils::{binary, sync};

fn assert_valid(directory: &path::Path) {
    let output = sync::invoke(directory, &["check"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(binary::stdout(&output), "git-sync.toml is valid\n");
    assert_eq!(binary::stderr(&output), "");
}

fn assert_invalid(directory: &path::Path, expected: &[&str]) -> String {
    let output = sync::invoke(directory, &["check"]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(binary::stdout(&output), "");
    let message = binary::stderr(&output);
    assert!(message.contains("git-sync.toml"), "{message}");
    for fragment in expected {
        assert!(
            message.contains(fragment),
            "missing {fragment:?}: {message}"
        );
    }
    message
}

#[test]
fn validates_current_directory_manifest_outside_git() {
    sync::with_repository(|repository| {
        assert!(!repository.root.join(".git").exists());
        sync::write(
            &repository.root,
            "git-sync.toml",
            "interval_seconds = 600\n[[actions]]\npaths = ['src/*', 'src/**']\ncommand = 'touch should-not-run'\n",
        );
        assert_valid(&repository.root);
        assert!(!repository.root.join("should-not-run").exists());
        assert!(!repository.root.join(".git").exists());
    });
}

#[test]
fn accepts_explicit_empty_actions() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.root,
            "git-sync.toml",
            "interval_seconds = 1\nactions = []\n",
        );
        assert_valid(&repository.root);
    });
}

#[test]
fn accepts_both_generated_templates_without_executing_them() {
    for arguments in [&["init"][..], &["init", "--js"][..]] {
        sync::with_repository(|repository| {
            let output = sync::invoke(&repository.root, arguments);
            assert!(output.status.success(), "{output:?}");
            assert_valid(&repository.root);
            assert!(!repository.root.join(".git").exists());
            assert!(!repository.root.join("node_modules").exists());
            assert!(!repository.root.join("target").exists());
        });
    }
}

#[test]
fn missing_manifest_names_file_and_suggests_init() {
    sync::with_repository(|repository| {
        assert_invalid(&repository.root, &["init"]);
    });
}

#[test]
fn unreadable_manifest_names_file() {
    sync::with_repository(|repository| {
        let location = repository.root.join("git-sync.toml");
        fs::create_dir_all(location).expect("create manifest directory");
        assert_invalid(&repository.root, &[]);
    });
}

#[test]
fn rejects_schema_errors_with_toml_location() {
    let cases: &[(&str, &[&str])] = &[
        ("actions = []\n", &["missing field", "interval_seconds"]),
        ("interval_seconds = 60\n", &["missing field", "actions"]),
        (
            "interval_seconds = 60\nactions = []\nunknown = true\n",
            &["unknown field", "unknown"],
        ),
        (
            "interval_seconds = '600'\nactions = []\n",
            &["interval_seconds", "invalid type"],
        ),
        (
            "interval_seconds = -1\nactions = []\n",
            &["interval_seconds", "invalid value"],
        ),
        (
            "interval_seconds = 60\nactions = 'not an array'\n",
            &["actions", "invalid type"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**']\ncommand = 'true'\nunknown = true\n",
            &["actions[0]", "unknown field", "unknown"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\ncommand = 'true'\n",
            &["actions[0]", "missing field", "paths"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**']\ncommand = 'true'\n[[actions]]\npaths = ['notes.txt']\n",
            &["actions[1]", "missing field", "command"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = 'src/**'\ncommand = 'true'\n",
            &["actions[0].paths", "invalid type"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**', 42]\ncommand = 'true'\n",
            &["actions[0].paths[1]", "invalid type"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**']\ncommand = false\n",
            &["actions[0].command", "invalid type"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**'\ncommand = 'true'\n",
            &["TOML"],
        ),
    ];
    sync::with_repository(|repository| {
        for (manifest, expected) in cases {
            sync::write(&repository.root, "git-sync.toml", manifest);
            let message = assert_invalid(&repository.root, expected);
            assert!(message.contains("line"), "{message}");
            assert!(message.contains("column"), "{message}");
        }
    });
}

#[test]
fn rejects_semantic_errors_with_zero_based_field_paths() {
    let cases: &[(&str, &[&str])] = &[
        (
            "interval_seconds = 0\nactions = []\n",
            &["interval_seconds", "nonzero"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = []\ncommand = 'true'\n",
            &["actions[0].paths: expected at least one glob pattern"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**']\ncommand = ''\n",
            &["actions[0].command: expected a nonblank shell command"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**']\ncommand = '   '\n",
            &["actions[0].command: expected a nonblank shell command"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['']\ncommand = 'true'\n",
            &["actions[0].paths[0]: expected a nonblank glob pattern"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['   ']\ncommand = 'true'\n",
            &["actions[0].paths[0]: expected a nonblank glob pattern"],
        ),
        (
            "interval_seconds = 60\n[[actions]]\npaths = ['src/**', '[']\ncommand = 'true'\n",
            &["actions[0].paths[1]:", "unclosed character class"],
        ),
    ];
    sync::with_repository(|repository| {
        for (manifest, expected) in cases {
            sync::write(&repository.root, "git-sync.toml", manifest);
            assert_invalid(&repository.root, expected);
        }
    });
}

#[test]
fn validation_never_pulls_writes_sync_state_or_runs_actions_even_when_dirty() {
    sync::with_repository(|repository| {
        sync::manifest(
            &repository.project,
            &[("src/**", "touch .git/should-not-run")],
        );
        sync::commit(&repository.project, "validation action");
        sync::write(&repository.upstream, "src/lib.rs", "upstream update\n");
        sync::publish(repository);
        let original_head = sync::git(&repository.project, &["rev-parse", "HEAD"]);
        let source = repository.project.join("src/lib.rs");
        let original_source = fs::read(&source).expect("read source");
        assert_valid(&repository.project);
        sync::write(&repository.project, "notes.txt", "dirty local work\n");
        assert_valid(&repository.project);
        sync::write(
            &repository.project,
            "git-sync.toml",
            "interval_seconds = 60\n[[actions]]\npaths = []\ncommand = 'touch .git/should-not-run'\n",
        );
        assert_invalid(
            &repository.project,
            &["actions[0].paths: expected at least one glob pattern"],
        );
        assert_eq!(
            sync::git(&repository.project, &["rev-parse", "HEAD"]),
            original_head
        );
        assert_eq!(
            fs::read(&source).expect("read unchanged source"),
            original_source
        );
        let notes = repository.project.join("notes.txt");
        assert_eq!(
            fs::read_to_string(notes).expect("read dirty notes"),
            "dirty local work\n"
        );
        assert!(!repository.project.join(".git/git-sync-state.toml").exists());
        assert!(!repository.project.join(".git/should-not-run").exists());
        assert!(!repository.project.join(".git/FETCH_HEAD").exists());
    });
}
