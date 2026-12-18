//! Fork-only: stockade must run next to an installed herdr without sharing its
//! process-identity environment.
//!
//! herdr panes export HERDR_ENV, HERDR_SOCKET_PATH, HERDR_PANE_ID and friends.
//! A stockade started from such a pane inherits them. This file guards the
//! rename done by `scripts/fork/apply-rename.sh`: those variables must have no
//! effect on stockade. It is a new file on purpose, so upstream syncs never
//! conflict with it.

#![cfg(unix)]

pub mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use support::{cleanup_test_base, register_runtime_dir, wait_for_socket};

/// What a herdr pane puts in the environment of everything started inside it.
const FOREIGN_HERDR_ENV: [&str; 8] = [
    "HERDR_ENV",
    "HERDR_SOCKET_PATH",
    "HERDR_CLIENT_SOCKET_PATH",
    "HERDR_SESSION",
    "HERDR_PANE_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
    "HERDR_BIN_PATH",
];

struct Harness {
    base: PathBuf,
    config_home: PathBuf,
    runtime_dir: PathBuf,
    foreign_dir: PathBuf,
}

impl Harness {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = PathBuf::from(format!(
            "/tmp/stockade-isolation-{}-{nanos}",
            std::process::id()
        ));
        let harness = Self {
            config_home: base.join("config"),
            runtime_dir: base.join("runtime"),
            foreign_dir: base.join("foreign-herdr"),
            base,
        };
        fs::create_dir_all(&harness.config_home).unwrap();
        fs::create_dir_all(&harness.runtime_dir).unwrap();
        fs::create_dir_all(&harness.foreign_dir).unwrap();
        register_runtime_dir(&harness.runtime_dir);
        harness
    }

    fn app_dir(&self) -> PathBuf {
        let name = if cfg!(debug_assertions) {
            "stockade-dev"
        } else {
            "stockade"
        };
        self.config_home.join(name)
    }

    /// A stockade command running inside a (simulated) herdr pane.
    fn stockade(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_stockade"));
        command
            .args(args)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_RUNTIME_DIR", &self.runtime_dir)
            .env("XDG_STATE_HOME", self.base.join("state"))
            .env("SHELL", "/bin/sh")
            .env_remove("STOCKADE_ENV")
            .env_remove("STOCKADE_SOCKET_PATH")
            .env_remove("STOCKADE_CLIENT_SOCKET_PATH")
            .env_remove("STOCKADE_SESSION")
            .stdin(Stdio::null());
        for name in FOREIGN_HERDR_ENV {
            let value = match name {
                "HERDR_ENV" => "1".to_string(),
                "HERDR_SOCKET_PATH" => self
                    .foreign_dir
                    .join("herdr.sock")
                    .to_string_lossy()
                    .into_owned(),
                "HERDR_CLIENT_SOCKET_PATH" => self
                    .foreign_dir
                    .join("herdr-client.sock")
                    .to_string_lossy()
                    .into_owned(),
                "HERDR_SESSION" => "foreign".to_string(),
                "HERDR_BIN_PATH" => "/nonexistent/herdr".to_string(),
                other => format!("foreign-{other}"),
            };
            command.env(name, value);
        }
        command
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        cleanup_test_base(&self.base);
    }
}

struct ServerGuard(Child);

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn assert_no_foreign_socket(foreign_dir: &Path) {
    let leaked: Vec<_> = fs::read_dir(foreign_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert!(
        leaked.is_empty(),
        "stockade touched the foreign herdr directory: {leaked:?}"
    );
}

#[test]
fn foreign_herdr_environment_does_not_redirect_server_or_cli() {
    let harness = Harness::new();

    let server = harness
        .stockade(&["server"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn stockade server");
    let mut server = ServerGuard(server);

    // The server owns its own sockets, not the ones named by HERDR_*.
    let own_socket = harness.app_dir().join("herdr.sock");
    wait_for_socket(&own_socket, Duration::from_secs(10));
    assert_no_foreign_socket(&harness.foreign_dir);

    // The CLI finds that server instead of following HERDR_SOCKET_PATH.
    let output = harness
        .stockade(&["workspace", "list"])
        .output()
        .expect("run stockade workspace list");
    assert!(
        output.status.success(),
        "workspace list failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("\"workspaces\":[]"),
        "unexpected workspace list: {}",
        String::from_utf8_lossy(&output.stdout)
    );

    // And stopping it stops the right server.
    let stop = harness
        .stockade(&["server", "stop"])
        .output()
        .expect("run stockade server stop");
    assert!(
        stop.status.success(),
        "server stop failed: {}",
        String::from_utf8_lossy(&stop.stderr)
    );
    assert!(
        wait_for_exit(&mut server.0, Duration::from_secs(10)),
        "server did not exit after `server stop`"
    );
    assert_no_foreign_socket(&harness.foreign_dir);
}

#[test]
fn nested_guard_follows_stockade_env_not_herdr_env() {
    // HERDR_ENV=1 is what makes upstream refuse to start nested. For stockade it
    // must be inert, and only its own STOCKADE_ENV may trigger the guard. There
    // is no terminal in the test, so getting past the guard means failing later
    // on the missing terminal.
    let harness = Harness::new();

    let inside_herdr = harness.stockade(&[]).output().expect("run stockade");
    let stderr = String::from_utf8_lossy(&inside_herdr.stderr);
    assert!(
        !stderr.contains("nested stockade is disabled"),
        "HERDR_ENV must not trigger stockade's nested guard: {stderr}"
    );
    assert!(
        stderr.contains("cannot attach without a usable terminal"),
        "expected to get past the guard and stop at the terminal check: {stderr}"
    );

    let inside_stockade = harness
        .stockade(&[])
        .env("STOCKADE_ENV", "1")
        .output()
        .expect("run stockade nested");
    assert!(!inside_stockade.status.success());
    assert!(
        String::from_utf8_lossy(&inside_stockade.stderr).contains("nested stockade is disabled"),
        "STOCKADE_ENV must trigger the nested guard: {}",
        String::from_utf8_lossy(&inside_stockade.stderr)
    );
}

#[test]
fn plugin_processes_get_upstream_names_alongside_stockade_names() {
    // Plugins written for herdr read HERDR_ENV, HERDR_SOCKET_PATH, HERDR_BIN_PATH
    // and the workspace/tab/pane ids. Plugin processes (only those) get both name
    // families, with the same values.
    let harness = Harness::new();
    let plugin_dir = harness.base.join("plugin");
    let dump = harness.base.join("plugin-env.txt");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(
        plugin_dir.join("herdr-plugin.toml"),
        format!(
            "id = \"example.envcheck\"\nname = \"envcheck\"\nversion = \"0.1.0\"\n\
             min_herdr_version = \"0.6.10\"\n\n[[actions]]\nid = \"dump\"\ntitle = \"Dump\"\n\
             command = [\"sh\", \"-c\", \"env > {}\"]\n",
            dump.display()
        ),
    )
    .unwrap();

    let server = harness
        .stockade(&["server"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn stockade server");
    let _server = ServerGuard(server);
    wait_for_socket(
        &harness.app_dir().join("herdr.sock"),
        Duration::from_secs(10),
    );

    let run = |args: &[&str]| {
        let output = harness.stockade(args).output().expect("run stockade");
        assert!(
            output.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run(&["plugin", "link", plugin_dir.to_str().unwrap()]);
    run(&[
        "workspace",
        "create",
        "--cwd",
        harness.base.to_str().unwrap(),
    ]);
    run(&[
        "plugin",
        "action",
        "invoke",
        "dump",
        "--plugin",
        "example.envcheck",
    ]);

    let deadline = Instant::now() + Duration::from_secs(10);
    while !dump.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
    // The shell redirect creates the file before `env` has written to it.
    thread::sleep(Duration::from_millis(200));
    let env = fs::read_to_string(&dump).expect("plugin action wrote its environment");
    let get = |name: &str| {
        env.lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .map(str::to_owned)
    };

    for (ours, theirs) in [
        ("STOCKADE_ENV", "HERDR_ENV"),
        ("STOCKADE_SOCKET_PATH", "HERDR_SOCKET_PATH"),
        ("STOCKADE_BIN_PATH", "HERDR_BIN_PATH"),
        ("STOCKADE_WORKSPACE_ID", "HERDR_WORKSPACE_ID"),
        ("STOCKADE_TAB_ID", "HERDR_TAB_ID"),
        ("STOCKADE_PANE_ID", "HERDR_PANE_ID"),
    ] {
        let value = get(ours).unwrap_or_else(|| panic!("{ours} missing in plugin env:\n{env}"));
        assert_eq!(
            get(theirs).as_deref(),
            Some(value.as_str()),
            "{theirs} must mirror {ours}"
        );
    }
    // Nothing of the herdr pane the harness simulates may reach the plugin: not the
    // renamed family, and not the ones stockade has no use for (session, client socket).
    assert!(
        !env.contains("foreign"),
        "foreign herdr identity leaked into the plugin environment:\n{env}"
    );

    let _ = harness.stockade(&["server", "stop"]).output();
}

#[test]
fn integration_install_and_uninstall_leave_herdr_hooks_alone() {
    // Agents' config dirs are shared with an installed herdr. stockade must use its
    // own hook file and its own settings entries, so installing or uninstalling
    // never overwrites or removes herdr's.
    let harness = Harness::new();
    let home = harness.base.join("home");
    let hooks_dir = home.join(".claude/hooks");
    fs::create_dir_all(&hooks_dir).unwrap();

    let herdr_hook = hooks_dir.join("herdr-agent-state.sh");
    let herdr_script = "#!/bin/sh\n# stand-in for herdr's own hook\n";
    fs::write(&herdr_hook, herdr_script).unwrap();
    let settings_path = home.join(".claude/settings.json");
    fs::write(
        &settings_path,
        format!(
            r#"{{"hooks":{{"SessionStart":[{{"matcher":"startup","hooks":[{{"type":"command","command":"'{}' session"}}]}}]}}}}"#,
            herdr_hook.display()
        ),
    )
    .unwrap();

    let run = |action: &str| {
        let output = harness
            .stockade(&["integration", action, "claude"])
            .env("HOME", &home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .expect("run stockade integration");
        assert!(
            output.status.success(),
            "integration {action} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let settings = || fs::read_to_string(&settings_path).unwrap();

    run("install");
    assert!(hooks_dir.join("stockade-agent-state.sh").is_file());
    assert_eq!(fs::read_to_string(&herdr_hook).unwrap(), herdr_script);
    let installed = settings();
    assert!(installed.contains("herdr-agent-state.sh"), "{installed}");
    assert!(installed.contains("stockade-agent-state.sh"), "{installed}");

    run("uninstall");
    assert!(!hooks_dir.join("stockade-agent-state.sh").exists());
    assert_eq!(fs::read_to_string(&herdr_hook).unwrap(), herdr_script);
    let uninstalled = settings();
    assert!(
        uninstalled.contains("herdr-agent-state.sh"),
        "{uninstalled}"
    );
    assert!(
        !uninstalled.contains("stockade-agent-state.sh"),
        "{uninstalled}"
    );
}

#[test]
fn skill_flag_prints_the_stockade_skill() {
    // Agents in a stockade pane are told to run `stockade --skill`. The
    // upstream skill would check HERDR_ENV and drive the `herdr` binary, which
    // is a different server; the fork prints skills/stockade/SKILL.md instead.
    let output = Command::new(env!("CARGO_BIN_EXE_stockade"))
        .arg("--skill")
        .output()
        .expect("run stockade --skill");
    assert!(output.status.success(), "stockade --skill failed");
    let skill = String::from_utf8_lossy(&output.stdout);
    assert!(skill.starts_with("---\nname: stockade\n"), "{skill}");
    assert!(skill.contains(r#"test "${STOCKADE_ENV:-}" = 1"#), "{skill}");
    assert!(!skill.contains("HERDR_ENV:-"), "{skill}");
    assert!(skill.contains("stockade pane split"), "{skill}");
}
