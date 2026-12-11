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
}

#[test]
fn nonexistent_command_is_rejected() {
    let output = run(&["nonexistent-command"]);
    let exit_code: i32 = 2;
    assert_eq!(output.status.code(), Some(exit_code));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("unrecognized subcommand 'nonexistent-command'"));
}
