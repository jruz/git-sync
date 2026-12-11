use std::fs;

use crate::utils::{binary, sync};

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    actions: Vec<Action>,
    interval_seconds: u64,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    command: String,
    paths: Vec<String>,
}

fn read_manifest(repository: &sync::Repository) -> Manifest {
    let location = repository.root.join("git-sync.toml");
    let text = fs::read_to_string(location).expect("read generated manifest");
    toml::from_str(&text).expect("parse generated manifest")
}

#[test]
fn init_creates_rust_example_in_current_directory() {
    sync::with_repository(|repository| {
        let output = sync::invoke(&repository.root, &["init"]);
        assert!(output.status.success(), "{output:?}");
        let manifest = read_manifest(repository);
        assert_eq!(manifest.interval_seconds, 600);
        assert_eq!(manifest.actions.len(), 1);
        let action = manifest.actions.first().expect("Rust action");
        assert_eq!(action.command, "cargo install --path .");
        assert_eq!(
            action.paths,
            ["Cargo.toml", "Cargo.lock", "src/**", "build.rs"]
        );
    });
}

#[test]
fn init_js_creates_ordered_pnpm_example() {
    sync::with_repository(|repository| {
        let output = sync::invoke(&repository.root, &["init", "--js"]);
        assert!(output.status.success(), "{output:?}");
        let manifest = read_manifest(repository);
        assert_eq!(manifest.interval_seconds, 600);
        assert_eq!(manifest.actions.len(), 2);
        let install = manifest.actions.first().expect("install action");
        assert_eq!(install.command, "pnpm install --frozen-lockfile");
        assert_eq!(
            install.paths,
            ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"]
        );
        let build = manifest.actions.get(1).expect("build action");
        assert_eq!(build.command, "pnpm run build");
        assert_eq!(
            build.paths,
            [
                "src/**",
                "public/**",
                "package.json",
                "pnpm-lock.yaml",
                "pnpm-workspace.yaml"
            ]
        );
    });
}

#[test]
fn init_preserves_existing_manifest_for_both_templates() {
    for arguments in [&["init"][..], &["init", "--js"][..]] {
        sync::with_repository(|repository| {
            let original = "existing project configuration\n";
            sync::write(&repository.root, "git-sync.toml", original);
            let output = sync::invoke(&repository.root, arguments);
            assert!(!output.status.success(), "{output:?}");
            let message = binary::stderr(&output);
            assert!(message.contains("git-sync.toml"), "{message}");
            let location = repository.root.join("git-sync.toml");
            let unchanged = fs::read_to_string(location).expect("read original manifest");
            assert_eq!(unchanged, original);
        });
    }
}

#[test]
fn generated_templates_are_accepted_by_default_sync() {
    for arguments in [&["init"][..], &["init", "--js"][..]] {
        sync::with_repository(|repository| {
            let location = repository.project.join("git-sync.toml");
            fs::remove_file(location).expect("remove fixture manifest");
            let output = sync::invoke(&repository.project, arguments);
            assert!(output.status.success(), "{output:?}");
            sync::commit(&repository.project, "generated manifest");
            sync::succeeds(repository);
            sync::assert_no_actions(repository);
        });
    }
}

#[test]
fn init_help_lists_js_without_creating_a_manifest() {
    sync::with_repository(|repository| {
        let output = sync::invoke(&repository.root, &["init", "--help"]);
        assert!(output.status.success(), "{output:?}");
        let help = binary::stdout(&output);
        assert!(help.contains("--js"));
        let location = repository.root.join("git-sync.toml");
        assert!(!location.exists());
    });
}
