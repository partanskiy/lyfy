mod common;
use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

#[test]
fn all_report_encodings_describe_the_same_scan() {
    let f = Fixture::new();
    f.write("etc/example.conf.pacnew", "changed\n");
    for format in ["json", "toml", "yaml", "text", "markdown", "sarif"] {
        let output = f.run(&["lint", "--format", format, "--progress", "never"]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{format}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains('\u{1b}'));
        assert!(text.contains("arch.pacnew"));
        match format {
            "json" | "toml" | "yaml" => {
                let value: Value = match format {
                    "json" => serde_json::from_str(&text).unwrap(),
                    "toml" => {
                        serde_json::to_value(toml::from_str::<toml::Value>(&text).unwrap()).unwrap()
                    }
                    _ => serde_yaml_ng::from_str(&text).unwrap(),
                };
                assert_eq!(value["schema_version"], 2);
                assert_eq!(value["findings"][0]["rule"], "arch.pacnew");
                assert_eq!(value["summary"]["exit_code"], 1);
                assert_eq!(value["summary"]["complete"], true);
                assert!(value["rules"].as_array().unwrap().len() >= 14);
                assert!(
                    value["checks"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c["id"] == "pacfiles" && c["status"] == "complete")
                );
            }
            "sarif" => {
                let value: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(value["version"], "2.1.0");
                let run = &value["runs"][0];
                assert_eq!(run["results"][0]["ruleId"], "arch.pacnew");
                assert_eq!(run["results"][0]["level"], "error");
                let index = run["results"][0]["ruleIndex"].as_u64().unwrap() as usize;
                assert_eq!(run["tool"]["driver"]["rules"][index]["id"], "arch.pacnew");
                assert_eq!(run["invocations"][0]["executionSuccessful"], true);
                assert!(run["results"][0]["locations"][0]["physicalLocation"]["region"].is_null());
            }
            "text" => assert!(text.contains("Action: Review with pacdiff")),
            _ => assert!(text.contains("# lyfy lint")),
        }
    }
}

#[test]
fn report_files_are_private_and_never_replace_existing_nodes() {
    let f = Fixture::new();
    let path = f.temp.path().join("report.json");
    let output = f.run(&["lint", "--output_file", path.to_str().unwrap()]);
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    let metadata = fs::metadata(&path).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(metadata.uid(), fs::metadata(f.temp.path()).unwrap().uid());
    let data = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&data).unwrap()["schema_version"],
        2
    );
    assert_eq!(
        f.run(&["lint", "--output_file", path.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(fs::read(&path).unwrap(), data);
    let link = f.temp.path().join("link.json");
    symlink(&path, &link).unwrap();
    assert_eq!(
        f.run(&["lint", "--output_file", link.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(
        fs::read_dir(f.temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
            .count(),
        0
    );
}

#[test]
fn coverage_is_an_invocation_diagnostic_in_sarif() {
    let f = Fixture::new();
    fs::remove_dir_all(f.root.join("etc")).unwrap();
    let output = f.run(&["lint", "--format", "sarif"]);
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let run = &value["runs"][0];
    assert!(run["results"].as_array().unwrap().is_empty());
    assert_eq!(run["invocations"][0]["executionSuccessful"], false);
    assert!(
        !run["invocations"][0]["toolExecutionNotifications"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rule_policy_obeys_flag_environment_and_config_precedence() {
    let f = Fixture::new();
    f.write("etc/example.conf.pacnew", "different\n");
    fs::OpenOptions::new()
        .append(true)
        .open(&f.config)
        .and_then(|mut file| {
            use std::io::Write;
            writeln!(file, "disabled_rules = ['arch.pacnew']\nfail_on = 'error'")
        })
        .unwrap();
    assert!(f.run(&["lint"]).status.success());
    assert_eq!(
        f.run(&["lint", "--disabled_rules", ""]).status.code(),
        Some(1)
    );
    assert_eq!(
        f.command()
            .env("LYFY_DISABLED_RULES", "")
            .arg("lint")
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let env = f
        .command()
        .env("LYFY_DISABLED_RULES", "arch.pacsave")
        .args(["lint"])
        .output()
        .unwrap();
    assert_eq!(env.status.code(), Some(1));
    let flag = f
        .command()
        .env("LYFY_DISABLED_RULES", "arch.pacsave")
        .args(["lint", "--disabled_rules", "arch.pacnew"])
        .output()
        .unwrap();
    assert!(flag.status.success());
    for args in [
        ["lint", "--disabled_rules", "arch.typo"],
        ["lint", "--fail_on", "fatal"],
    ] {
        assert_eq!(f.run(&args).status.code(), Some(2));
    }
    f.write("etc/old.pacsave", "review\n");
    assert!(f.run(&["lint"]).status.success());
    assert_eq!(
        f.command()
            .env("LYFY_FAIL_ON", "warning")
            .args(["lint"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    assert!(
        f.command()
            .env("LYFY_FAIL_ON", "warning")
            .args(["lint", "--fail_on", "error"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn incompatible_export_settings_are_rejected_before_mutation() {
    let f = Fixture::new();
    for format in ["markdown", "sarif"] {
        assert_eq!(f.run(&["save", "--format", format]).status.code(), Some(2));
        assert!(!f.data.exists());
    }
    assert_eq!(
        f.run(&["save", "--output_file", "report.json"])
            .status
            .code(),
        Some(2)
    );
    assert!(!f.data.exists());
}

#[derive(Clone, Copy)]
enum TerminalStream {
    Stdout,
    Stderr,
}

fn terminal_capture(
    command: &mut std::process::Command,
    columns: u16,
    stream: TerminalStream,
) -> (std::process::Output, String) {
    use std::{
        fs::File,
        io::Read,
        os::fd::{FromRawFd, OwnedFd},
        process::Stdio,
    };
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize {
        ws_row: 24,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: valid output pointers and a terminal size for the new PTY.
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                &size,
            )
        },
        0
    );
    // SAFETY: openpty returned distinct owned descriptors.
    let mut master = unsafe { File::from_raw_fd(master) };
    let slave = Stdio::from(unsafe { OwnedFd::from_raw_fd(slave) });
    let redirect = |command: &mut std::process::Command, destination| match stream {
        TerminalStream::Stdout => {
            command.stdout(destination);
        }
        TerminalStream::Stderr => {
            command.stderr(destination);
        }
    };
    redirect(command, slave);
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        match master.read_to_string(&mut text) {
            Ok(_) => (),
            Err(error) => assert_eq!(error.raw_os_error(), Some(libc::EIO)),
        }
        text
    });
    let output = command.output().unwrap();
    redirect(command, Stdio::null());
    (output, reader.join().unwrap())
}

#[test]
fn terminal_progress_keeps_completed_checks_and_json_separate() {
    for term in ["xterm-256color", "dumb"] {
        let f = Fixture::new();
        let (output, feedback) = terminal_capture(
            f.command()
                .env("TERM", term)
                .env("NO_COLOR", "1")
                .args(["lint", "--elevate=never"]),
            80,
            TerminalStream::Stderr,
        );
        assert!(output.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["schema_version"],
            2
        );
        let completed = if term == "dumb" {
            assert!(!feedback.contains('\u{1b}'));
            "done Arch identity"
        } else {
            assert!(!feedback.contains("\x1b[32m"));
            "done  Arch identity"
        };
        assert_eq!(feedback.matches(completed).count(), 1);
        assert!(
            feedback
                .lines()
                .any(|line| line.contains(completed) && line.ends_with("s)"))
        );
    }
}

#[test]
fn capture_count_is_visible_in_a_narrow_terminal() {
    let f = Fixture::new();
    let (output, feedback) = terminal_capture(
        f.command()
            .env("TERM", "xterm-256color")
            .args(["save", "--dry_run", "--elevate=never"]),
        32,
        TerminalStream::Stderr,
    );
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["dry_run"],
        true
    );
    assert!(feedback.contains("capturing"), "{feedback:?}");
    assert!(feedback.contains(" entries"), "{feedback:?}");

    let frames: Vec<_> = feedback
        .split("\r\x1b[J\x1b7\x1b[?7l")
        .skip(1)
        .map(|chunk| chunk.split_once("\x1b8").unwrap().0)
        .collect();
    assert!(!frames.is_empty(), "{feedback:?}");
    for frame in frames {
        assert!(!frame.contains('\n'));
        assert!(console::measure_text_width(frame) < 32);
    }
    assert!(feedback.ends_with("\r\x1b[J"), "{feedback:?}");
}

#[test]
fn terminal_result_styles_respect_format_and_no_color() {
    let f = Fixture::new();
    f.ok(&["save", "--progress", "never"]);
    f.write("etc/example.conf", "changed\n");
    f.write("etc/example.conf.pacnew", "changed\n");

    for (operation, anchor) in [
        ("lint", "lyfy lint"),
        ("save", "lyfy save"),
        ("fmt", "plan"),
        ("apply", "changes"),
    ] {
        let command = |format| {
            let mut command = f.command();
            command.env("TERM", "xterm-256color").args([
                operation,
                "--format",
                format,
                "--progress",
                "never",
            ]);
            if operation == "save" {
                command.arg("--dry_run");
            }
            command
        };
        let (colored, styled) = terminal_capture(&mut command("text"), 80, TerminalStream::Stdout);
        let (plain, text) = terminal_capture(
            command("text").env("NO_COLOR", "1"),
            80,
            TerminalStream::Stdout,
        );
        let (structured, json) = terminal_capture(&mut command("json"), 80, TerminalStream::Stdout);
        assert_eq!(colored.status, plain.status, "{operation}");
        assert_eq!(colored.status, structured.status, "{operation}");
        assert!(styled.contains('\u{1b}'), "{operation}");
        assert!(!text.contains('\u{1b}'), "{operation}");
        assert!(text.contains(anchor), "{operation}");
        assert!(!json.contains('\u{1b}'), "{operation}");
        serde_json::from_str::<Value>(&json).unwrap();
    }
}

#[test]
fn sarif_percent_encodes_artifacts_and_retains_typed_evidence() {
    let f = Fixture::new();
    f.write("etc/a space#%.pacnew", "pending\n");
    let output = f.run(&["lint", "--format", "sarif"]);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let run = &value["runs"][0];
    let result = &run["results"][0];
    let uri = result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
        .as_str()
        .unwrap();
    assert!(uri.starts_with("file:///"));
    assert!(uri.ends_with("/etc/a%20space%23%25.pacnew"));
    assert_eq!(
        result["partialFingerprints"]["lyfy/v1"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
}
