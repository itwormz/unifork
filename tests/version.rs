use std::process::Command;

#[test]
fn version_prints_build_metadata_on_one_line() {
    let result = Command::new(env!("CARGO_BIN_EXE_unifork"))
        .arg("--version")
        .output()
        .expect("run unifork --version");

    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(
        String::from_utf8(result.stdout).expect("UTF-8 version output"),
        format!(
            "unifork {} ({} {} {})\n",
            env!("CARGO_PKG_VERSION"),
            env!("UNIFORK_BUILD_COMMIT"),
            env!("UNIFORK_BUILD_DATE"),
            env!("UNIFORK_BUILD_TARGET")
        )
    );
}

#[test]
fn help_lists_commands_without_router_configuration() {
    for flag in ["--help", "-h"] {
        let result = Command::new(env!("CARGO_BIN_EXE_unifork"))
            .env_clear()
            .arg(flag)
            .output()
            .expect("run unifork help");

        assert!(result.status.success());
        assert!(result.stderr.is_empty());
        let help = String::from_utf8(result.stdout).expect("UTF-8 help output");
        assert!(help.starts_with("Usage: unifork [COMMAND]\n"));
        let commands: Vec<_> = help
            .lines()
            .filter(|line| line.starts_with("  "))
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(
            commands,
            [
                "serve",
                "check",
                "healthcheck",
                "hash-password",
                "--version"
            ]
        );
    }
}

#[test]
fn unknown_command_returns_usage_error_without_router_configuration() {
    let result = Command::new(env!("CARGO_BIN_EXE_unifork"))
        .env_clear()
        .arg("unknown-command")
        .output()
        .expect("run unifork with an unknown command");

    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).expect("UTF-8 error output");
    assert!(error.contains("unknown command \"unknown-command\""));
    assert!(error.contains("--help"));
}
