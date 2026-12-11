use std::{fs, process, sync::mpsc, thread, time};

use crate::utils::{binary, sync};

fn assert_silent(output: &process::Output) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(binary::stdout(output), "");
    assert_eq!(binary::stderr(output), "");
}

fn assert_silent_cycle(repository: &sync::Repository) {
    let output = sync::run(repository);
    assert_silent(&output);
}

fn seconds_today() -> u64 {
    time::SystemTime::now()
        .duration_since(time::UNIX_EPOCH)
        .expect("system time after epoch")
        .as_secs()
        .rem_euclid(86_400)
}

fn assert_header(line: &str, repository: &sync::Repository, event: &str, before: u64) {
    let (timestamp, description) = line.split_once("  ").expect("timestamp and event");
    assert_eq!(timestamp.len(), 8);
    let parts: Vec<u64> = timestamp
        .split(':')
        .map(|part| part.parse().expect("numeric timestamp component"))
        .collect();
    let [hours, minutes, seconds]: [u64; 3] = parts.try_into().expect("three timestamp components");
    assert!(hours < 24 && minutes < 60 && seconds < 60);
    let actual = hours * 3600 + minutes * 60 + seconds;
    let elapsed = (seconds_today() + 86_400 - before).rem_euclid(86_400);
    assert!((actual + 86_400 - before).rem_euclid(86_400) <= elapsed);
    let revision = sync::git(&repository.project, &["rev-parse", "--short", "HEAD"]);
    assert_eq!(description, format!("{event} {}", revision.trim()));
}

fn assert_block(
    output: &process::Output,
    repository: &sync::Repository,
    event: &str,
    before: u64,
    body: &str,
) {
    let stdout = binary::stdout(output);
    let (header, remainder) = stdout.split_once('\n').expect("header newline");
    assert_header(header, repository, event, before);
    assert_eq!(remainder, body);
}

fn prepare_actions(repository: &sync::Repository, actions: &[(&str, &str)]) {
    sync::manifest(&repository.upstream, actions);
    sync::publish(repository);
    sync::succeeds(repository);
    sync::write(&repository.upstream, "src/lib.rs", "updated source\n");
    sync::publish(repository);
}

#[test]
fn unchanged_cycles_are_silent() {
    sync::with_repository(|repository| {
        assert_silent_cycle(repository);
        assert_silent_cycle(repository);
    });
}

#[test]
fn dirty_cycles_are_silent() {
    for file in ["src/lib.rs", "untracked.txt"] {
        sync::with_repository(|repository| {
            sync::write(&repository.upstream, "src/lib.rs", "remote change\n");
            sync::publish(repository);
            let head = sync::git(&repository.project, &["rev-parse", "HEAD"]);
            sync::write(&repository.project, file, "local work\n");
            assert_silent_cycle(repository);
            assert_eq!(sync::git(&repository.project, &["rev-parse", "HEAD"]), head);
            sync::assert_no_actions(repository);
        });
    }
}

#[test]
fn successful_actions_report_once_without_exposing_captured_output() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.project,
            ".git/action.sh",
            "printf 'private-stdout-payload\\n'\nprintf 'private-stderr-payload\\n' >&2\n",
        );
        prepare_actions(
            repository,
            &[("src/**", "sh .git/action.sh"), ("src/**", "true")],
        );
        let before = seconds_today();
        let output = isolated_command(repository).output().expect("run sync");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(binary::stderr(&output), "");
        assert_block(
            &output,
            repository,
            "updated to",
            before,
            "          \u{2713} sh .git/action.sh\n          \u{2713} true\n\n",
        );
        assert_silent_cycle(repository);
    });
}

#[test]
fn nonmatching_update_reports_only_the_header() {
    sync::with_repository(|repository| {
        sync::write(&repository.upstream, "notes.txt", "updated notes\n");
        sync::publish(repository);
        let before = seconds_today();
        let output = sync::run(repository);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(binary::stderr(&output), "");
        assert_block(&output, repository, "updated to", before, "\n");
        assert_silent_cycle(repository);
    });
}

#[test]
fn failure_reports_captured_streams_and_resume_skips_completed_actions() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.project,
            ".git/action.sh",
            "printf 'failure-stdout\\n'\nprintf 'failure-stderr\\n' >&2\nexit 23\n",
        );
        prepare_actions(
            repository,
            &[
                ("src/**", "printf 'first\\n' >> .git/actions.log"),
                ("src/**", "sh .git/action.sh"),
                ("src/**", "printf 'last\\n' >> .git/actions.log"),
            ],
        );
        let before = seconds_today();
        let output = sync::run(repository);
        assert!(!output.status.success(), "{output:?}");
        assert_block(
            &output,
            repository,
            "updated to",
            before,
            "          \u{2713} printf 'first\\n' >> .git/actions.log\n",
        );
        assert_eq!(
            binary::stderr(&output),
            "          \u{2717} sh .git/action.sh \u{b7} exit 23\n\nfailure-stdout\nfailure-stderr\n\nSync stopped.\n"
        );
        assert_eq!(sync::log(repository), "first\n");
        sync::write(&repository.project, ".git/action.sh", "exit 0\n");
        let before_resume = seconds_today();
        let resumed = sync::run(repository);
        assert!(resumed.status.success(), "{resumed:?}");
        assert_eq!(binary::stderr(&resumed), "");
        assert_block(
            &resumed,
            repository,
            "resuming at",
            before_resume,
            "          \u{2713} sh .git/action.sh\n          \u{2713} printf 'last\\n' >> .git/actions.log\n\n",
        );
        assert_eq!(sync::log(repository), "first\nlast\n");
        assert_silent_cycle(repository);
    });
}

#[test]
fn configuration_errors_go_only_to_stderr() {
    sync::with_repository(|repository| {
        sync::write(&repository.project, "git-sync.toml", "invalid = [\n");
        sync::commit(&repository.project, "invalid config");
        let output = sync::run(repository);
        assert!(!output.status.success());
        assert_eq!(binary::stdout(&output), "");
        assert_ne!(binary::stderr(&output), "");
    });
}

fn isolated_command(repository: &sync::Repository) -> process::Command {
    let mut command = process::Command::new(env!("CARGO_BIN_EXE_git-sync"));
    isolate(&mut command, repository);
    command
}

fn isolate(command: &mut process::Command, repository: &sync::Repository) {
    command
        .current_dir(&repository.project)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_NAME", "Sync Test")
        .env("GIT_COMMITTER_EMAIL", "sync-test@example.invalid")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("TZ", "Pacific/Honolulu");
}

#[cfg(unix)]
fn signal_group(pid: u32, signal: &str) {
    let group = format!("-{pid}");
    let output = process::Command::new("bash")
        .args([
            "-c",
            "kill -s \"$1\" -- \"$2\"",
            "signal-group",
            signal,
            &group,
        ])
        .output()
        .expect("signal sync process group");
    assert!(output.status.success(), "{output:?}");
}

#[cfg(unix)]
fn ready_channel(repository: &sync::Repository) -> mpsc::Receiver<u32> {
    let output = process::Command::new("mkfifo")
        .args([".git/ready", ".git/gate", ".git/pid"])
        .current_dir(&repository.project)
        .output()
        .expect("create action FIFOs");
    assert!(output.status.success(), "{output:?}");
    let ready = repository.project.join(".git/ready");
    let pid_file = repository.project.join(".git/pid");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let pid = fs::read_to_string(pid_file).expect("read process ID FIFO");
        let pid = pid.trim().parse().expect("numeric process group ID");
        assert_eq!(
            fs::read_to_string(ready).expect("read ready FIFO"),
            "ready\n"
        );
        sender.send(pid).expect("report action ready");
    });
    receiver
}

#[cfg(unix)]
#[test]
fn interrupt_keeps_unfinished_actions_pending_without_premature_success() {
    use std::os::unix::process::CommandExt as _;

    sync::with_repository(|repository| {
        sync::write(
            &repository.project,
            ".git/action.sh",
            "printf 'ready\\n' > .git/ready\ncat .git/gate\n",
        );
        prepare_actions(
            repository,
            &[
                ("src/**", "sh .git/action.sh"),
                ("src/**", "touch .git/subsequent"),
            ],
        );
        let ready = ready_channel(repository);
        let before = seconds_today();
        let mut command = process::Command::new("bash");
        command.args([
            "-c",
            "printf '%s\\n' \"$$\" > .git/pid; exec \"$1\"",
            "sync-group",
            env!("CARGO_BIN_EXE_git-sync"),
        ]);
        isolate(&mut command, repository);
        command.process_group(0);
        let (exit_sender, finished) = mpsc::channel();
        thread::spawn(move || {
            let output = command.output();
            exit_sender.send(output).expect("send process result");
        });
        let timeout = time::Duration::from_secs(10);
        let pid = ready
            .recv_timeout(timeout)
            .expect("action reached blocking command");
        signal_group(pid, "INT");
        let result = match finished.recv_timeout(timeout) {
            Ok(output) => Ok(output),
            Err(error) => {
                signal_group(pid, "KILL");
                finished
                    .recv_timeout(timeout)
                    .expect("reap killed process")
                    .expect("wait for killed process");
                Err(error)
            }
        };
        let output = result
            .expect("interrupt exits promptly")
            .expect("wait for sync");
        assert_block(&output, repository, "updated to", before, "");
        assert!(!output.status.success());
        assert!(!repository.project.join(".git/subsequent").exists());
        sync::write(&repository.project, ".git/action.sh", "exit 0\n");
        let before_resume = seconds_today();
        let resumed = sync::run(repository);
        assert!(resumed.status.success(), "{resumed:?}");
        assert_eq!(binary::stderr(&resumed), "");
        assert_block(
            &resumed,
            repository,
            "resuming at",
            before_resume,
            "          \u{2713} sh .git/action.sh\n          \u{2713} touch .git/subsequent\n\n",
        );
        assert!(repository.project.join(".git/subsequent").exists());
        assert_silent_cycle(repository);
    });
}
