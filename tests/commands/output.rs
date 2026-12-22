use std::{fs, io::Write as _, process, sync::mpsc, thread, time};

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

fn minutes_today() -> u64 {
    time::SystemTime::now()
        .duration_since(time::UNIX_EPOCH)
        .expect("system time after epoch")
        .as_secs()
        .div_euclid(60)
        .rem_euclid(1440)
}

fn assert_header(line: &str, repository: &sync::Repository, event: &str, before: u64) {
    let (timestamp, description) = line.split_once("  ").expect("timestamp and event");
    assert_eq!(timestamp.len(), 5);
    let parts: Vec<u64> = timestamp
        .split(':')
        .map(|part| part.parse().expect("numeric timestamp component"))
        .collect();
    let [hours, minutes]: [u64; 2] = parts.try_into().expect("two timestamp components");
    assert!(hours < 24 && minutes < 60);
    let actual = hours * 60 + minutes;
    let elapsed = (minutes_today() + 1440 - before).rem_euclid(1440);
    assert!((actual + 1440 - before).rem_euclid(1440) <= elapsed);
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
fn dirty_cycles_are_silent_without_updates() {
    sync::with_repository(|repository| {
        sync::write(&repository.project, "notes.txt", "local work\n");
        let output = sync::run(repository);
        assert_silent(&output);
        sync::assert_no_actions(repository);
    });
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
        let before = minutes_today();
        let output = isolated_command(repository)
            .arg("--once")
            .output()
            .expect("run sync");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(binary::stderr(&output), "");
        assert_block(
            &output,
            repository,
            "\u{2193}",
            before,
            "       \u{2713} sh .git/action.sh\n       \u{2713} true\n\n",
        );
        assert_silent_cycle(repository);
    });
}

#[test]
fn nonmatching_update_reports_only_the_header() {
    sync::with_repository(|repository| {
        sync::write(&repository.upstream, "notes.txt", "updated notes\n");
        sync::publish(repository);
        let before = minutes_today();
        let output = sync::run(repository);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(binary::stderr(&output), "");
        assert_block(&output, repository, "\u{2193}", before, "\n");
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
        let before = minutes_today();
        let output = sync::run(repository);
        assert!(!output.status.success(), "{output:?}");
        assert_block(
            &output,
            repository,
            "\u{2193}",
            before,
            "       \u{2713} printf 'first\\n' >> .git/actions.log\n",
        );
        assert_eq!(
            binary::stderr(&output),
            "       \u{2717} sh .git/action.sh \u{b7} exit 23\n\nfailure-stdout\nfailure-stderr\n\nSync stopped. Restart git-sync to retry the failed action.\n"
        );
        assert_eq!(sync::log(repository), "first\n");
        sync::write(&repository.project, ".git/action.sh", "exit 0\n");
        let before_resume = minutes_today();
        let resumed = sync::run(repository);
        assert!(resumed.status.success(), "{resumed:?}");
        assert_eq!(binary::stderr(&resumed), "");
        assert_block(
            &resumed,
            repository,
            "resuming at",
            before_resume,
            "       \u{2713} sh .git/action.sh\n       \u{2713} printf 'last\\n' >> .git/actions.log\n\n",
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

#[cfg(unix)]
#[test]
fn foreground_waits_after_slow_action_and_stops_on_termination() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.upstream,
            "git-sync.toml",
            "interval_seconds = 1\n[[actions]]\npaths = ['src/**']\ncommand = 'sleep 2'\n",
        );
        sync::write(&repository.upstream, "src/lib.rs", "changed\n");
        sync::publish(repository);
        let start = time::Instant::now();
        let lines = scheduled_output(repository);
        assert!(lines.contains("interval: 1m"), "{lines}");
        assert!(lines.contains("interval: 1s"), "{lines}");
        assert!(lines.contains("\u{2713} sleep 2"), "{lines}");
        assert!(!lines.contains("up to date"), "{lines}");
        assert!(start.elapsed() >= time::Duration::from_secs(3));
    });
}

#[cfg(unix)]
#[test]
fn unchanged_checks_report_only_at_startup() {
    sync::with_repository(|repository| {
        sync::write(
            &repository.upstream,
            "git-sync.toml",
            "interval_seconds = 1\nactions = []\n",
        );
        sync::publish(repository);
        sync::succeeds(repository);
        let lines = scheduled_output(repository);
        let (banner, status) = lines.split_once("\n\n").expect("banner and status");
        assert!(banner.starts_with("git-sync running"), "{lines}");
        let (timestamp, description) = status.split_once("  ").expect("timestamp and status");
        assert_eq!(timestamp.len(), 5, "{lines}");
        assert_eq!(description, "\u{2713} up to date\n\n");
        assert_eq!(lines.matches("up to date").count(), 1, "{lines}");
    });
}

#[cfg(unix)]
fn scheduled_output(repository: &sync::Repository) -> String {
    let mut command = process::Command::new("bash");
    isolate(&mut command, repository);
    command.args([
            "-c",
            r#"
            GIT_TRACE="$PWD/.git/trace" "$1" > .git/progress &
            pid=$!
            for i in {1..100}; do
                if [[ -f .git/trace && $(<.git/trace) == *"built-in: git pull"*"built-in: git pull"*"built-in: git pull"* ]]; then
                    kill -TERM "$pid"
                    wait "$pid"
                    exit $?
                fi
                sleep 0.1
            done
            kill -KILL "$pid"
            wait "$pid"
        "#,
            "scheduler",
            env!("CARGO_BIN_EXE_git-sync"),
        ]);
    let output = command.output().expect("wait for scheduler");
    let progress = repository.project.join(".git/progress");
    assert!(binary::stderr(&output).contains("Sync stopped: interrupted."));
    fs::read_to_string(progress).expect("read progress")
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
        let before = minutes_today();
        let mut command = process::Command::new("bash");
        command.args([
            "-c",
            "printf '%s\\n' \"$$\" > .git/pid; exec \"$1\" --once",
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
        assert_block(&output, repository, "\u{2193}", before, "");
        assert!(!output.status.success());
        assert!(!repository.project.join(".git/subsequent").exists());
        sync::write(&repository.project, ".git/action.sh", "exit 0\n");
        let before_resume = minutes_today();
        let resumed = sync::run(repository);
        assert!(resumed.status.success(), "{resumed:?}");
        assert_eq!(binary::stderr(&resumed), "");
        assert_block(
            &resumed,
            repository,
            "resuming at",
            before_resume,
            "       \u{2713} sh .git/action.sh\n       \u{2713} touch .git/subsequent\n\n",
        );
        assert!(repository.project.join(".git/subsequent").exists());
        assert_silent_cycle(repository);
    });
}

#[cfg(target_os = "linux")]
fn wait_for(repository: &sync::Repository, fragment: &str, occurrences: usize) -> String {
    let location = repository.project.join(".git/screen");
    let start = time::Instant::now();
    let timeout = time::Duration::from_secs(20);
    let interval = time::Duration::from_millis(50);
    loop {
        let screen = fs::read_to_string(&location).expect("read terminal screen");
        if screen.matches(fragment).count() >= occurrences {
            return screen;
        }
        assert!(
            start.elapsed() < timeout,
            "missing {fragment:?}: {screen:?}"
        );
        thread::sleep(interval);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn terminal_shows_running_actions_and_syncs_on_request() {
    sync::with_repository(|repository| {
        let action = "sleep 1; echo private-payload";
        prepare_actions(repository, &[("src/**", action)]);
        sync::write(&repository.project, ".git/screen", "");
        let fifo = process::Command::new("mkfifo")
            .arg(".git/keyboard")
            .current_dir(&repository.project)
            .output()
            .expect("create keyboard FIFO");
        assert!(fifo.status.success(), "{fifo:?}");
        let mut command = process::Command::new("bash");
        isolate(&mut command, repository);
        command.args([
            "-c",
            r#"timeout 60 script --quiet --return --command "$1" /dev/null <.git/keyboard >.git/screen"#,
            "terminal",
            env!("CARGO_BIN_EXE_git-sync"),
        ]);
        let (exit_sender, finished) = mpsc::channel();
        thread::spawn(move || {
            let output = command.output();
            exit_sender.send(output).expect("send process result");
        });

        let location = repository.project.join(".git/keyboard");
        let mut keyboard = fs::File::options()
            .write(true)
            .open(location)
            .expect("open keyboard");
        let running = format!("\u{2026} {action}");
        let completed = format!("\r\u{1b}[2K       \u{2713} {action}");
        wait_for(repository, "s to sync now", 1);
        wait_for(repository, "\u{2026} checking for updates", 1);
        wait_for(repository, &running, 1);
        let screen = wait_for(repository, &completed, 1);
        assert!(!screen.contains("\nprivate-payload"), "{screen}");

        keyboard.write_all(b"s").expect("request unchanged sync");
        wait_for(repository, "sync requested", 1);
        wait_for(repository, "\u{2713} up to date", 1);

        sync::write(&repository.upstream, "src/lib.rs", "requested update\n");
        sync::publish(repository);
        keyboard.write_all(b"s").expect("request updated sync");
        wait_for(repository, "sync requested", 2);
        wait_for(repository, &running, 2);
        wait_for(repository, &completed, 2);

        keyboard.write_all(b"\x03").expect("press Ctrl+C");
        wait_for(repository, "Sync stopped: interrupted.", 1);
        let timeout = time::Duration::from_secs(10);
        let output = finished
            .recv_timeout(timeout)
            .expect("terminal exits promptly")
            .expect("wait for terminal");
        assert!(!output.status.success(), "{output:?}");
    });
}
