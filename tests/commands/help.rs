use crate::utils::binary::{run, stderr, stdout};

#[test]
fn describes_commands() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let help = stdout(&output);
    assert!(help.contains("git-sync"));
    assert!(help.contains("--help"));
    assert!(help.contains("--version"));
    assert!(help.contains("Show version and build metadata"));
    assert!(help.contains("Create an example git-sync.toml manifest"));
    assert!(help.contains("check"));
    assert!(help.contains("Validate git-sync.toml without pulling or running commands"));
    assert_eq!(stderr(&output), "");
}

#[test]
fn explains_default_one_shot_workflow_and_manifest_contract() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let help = stdout(&output);
    for fragment in [
        "without arguments",
        "pull once",
        "folder containing git-sync.toml",
        "interval_seconds = 600",
        "[[actions]]",
        "paths = [",
        "command = ",
        "required",
        "positive integer",
        "seconds",
        "10 minutes",
        "Scheduling is not implemented",
        "folder-relative glob",
        "* matches within one directory",
        "** matches recursively",
        "declaration order",
        "failed command stops",
        "sh -c",
        "inherit your environment",
        "trusted manifests only",
    ] {
        assert!(help.contains(fragment), "missing {fragment:?}: {help}");
    }
}

#[test]
fn check_help_describes_validation_only() {
    let output = run(&["check", "--help"]);
    assert!(output.status.success(), "{output:?}");
    let help = stdout(&output);
    assert!(help.contains("git-sync.toml"), "{help}");
    assert!(
        help.contains("without pulling or running commands"),
        "{help}"
    );
    assert_eq!(stderr(&output), "");
}

#[test]
fn nonexistent_command_is_rejected() {
    let output = run(&["nonexistent-command"]);
    let exit_code: i32 = 2;
    assert_eq!(output.status.code(), Some(exit_code));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("unrecognized subcommand 'nonexistent-command'"));
}
