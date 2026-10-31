//! End-to-end Windows containment checks against the real restricted-token backend.
//!
//! These tests spawn the `phoenix-sandbox-run` helper exactly the way the launcher does, so they
//! exercise the shipped mechanism: capability-SID ACL grants, `CreateProcessAsUserW` with a
//! `WRITE_RESTRICTED | LUA_TOKEN | DISABLE_MAX_PRIVILEGE` token and the kill-on-close job object.
//!
//! Everything runs inside one test so the process-global `PHOENIX_HOME` and helper overrides
//! cannot race with a second test.

#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;

use phoenix_sandbox::{wrap_command, ProxySettings, SandboxPolicy};

fn run_wrapped(
    policy: &SandboxPolicy,
    home: &std::path::Path,
    helper: &std::path::Path,
    program: &str,
    args: &[String],
    cwd: &std::path::Path,
) -> std::process::Output {
    let wrapped = wrap_command(policy, program, args).expect("wrap succeeds");
    let mut command = Command::new(&wrapped.program);
    command
        .args(&wrapped.args)
        .current_dir(cwd)
        .env("PHOENIX_HOME", home)
        .env("PHOENIX_SANDBOX_HELPER", helper);
    for (key, value) in &wrapped.env {
        command.env(key, value);
    }
    command.output().expect("the helper runs")
}

fn text(output: &std::process::Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn restricted_token_containment_is_enforced() {
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_phoenix-sandbox-run"));
    let root = tempfile::tempdir().expect("temp dir");
    let home = root.path().join("phoenix-home");
    let workspace = root.path().join("workspace");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // A file that exists *before* the ACL grant exercises inheritance propagation; a nested
    // directory covers the container-inherit path.
    let nested = workspace.join("src");
    std::fs::create_dir_all(&nested).unwrap();
    let existing = nested.join("existing.txt");
    std::fs::write(&existing, "before").unwrap();
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "top-secret").unwrap();

    std::env::set_var("PHOENIX_HOME", &home);
    let policy = SandboxPolicy::workspace_write(vec![workspace.clone()]);

    // 1. Creating a file inside the writable root succeeds.
    let new_file = workspace.join("created.txt");
    let output = run_wrapped(
        &policy,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "echo created > created.txt".into()],
        &workspace,
    );
    assert!(output.status.success(), "create failed: {}", text(&output));
    assert!(new_file.is_file(), "created file is missing");

    // 2. Overwriting a pre-existing file inside the root succeeds (ACL propagation).
    let output = run_wrapped(
        &policy,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "echo after > src\\existing.txt".into()],
        &workspace,
    );
    assert!(
        output.status.success(),
        "pre-existing file write failed: {}",
        text(&output)
    );
    assert_eq!(std::fs::read_to_string(&existing).unwrap().trim(), "after");

    // 3. Writing outside the writable roots is denied by the restricted token.
    let escape = outside.join("escape.txt");
    let output = run_wrapped(
        &policy,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "echo nope > ..\\outside\\escape.txt".into()],
        &workspace,
    );
    assert!(
        !output.status.success(),
        "writing outside the writable root must fail: {}",
        text(&output)
    );
    assert!(!escape.exists(), "the escape file must not exist");

    // 4. Deleting a file inside the root succeeds (DELETE is part of the capability grant).
    let doomed = workspace.join("created.txt");
    let output = run_wrapped(
        &policy,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "del created.txt".into()],
        &workspace,
    );
    assert!(output.status.success(), "delete failed: {}", text(&output));
    assert!(!doomed.exists(), "the file should be gone");

    // 5. Reads stay unrestricted (documented divergence: reads are not sandboxed unelevated).
    let output = run_wrapped(
        &policy,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "type ..\\outside\\secret.txt".into()],
        &workspace,
    );
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("top-secret"),
        "reads are expected to stay available: {}",
        text(&output)
    );

    // 6. Read-only scope denies every write, including inside the former root.
    let read_only = SandboxPolicy::read_only();
    let output = run_wrapped(
        &read_only,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "echo nope > ro.txt".into()],
        &workspace,
    );
    assert!(
        !output.status.success(),
        "read-only scope must deny writes: {}",
        text(&output)
    );
    assert!(!workspace.join("ro.txt").exists());

    // 7. The proxy environment reaches contained children when a proxy is configured.
    let mut proxied = SandboxPolicy::workspace_write(vec![workspace.clone()]);
    proxied.allowed_hosts.push("example.com".into());
    proxied.proxy = Some(ProxySettings {
        http_url: "http://127.0.0.1:3128".into(),
        socks_url: None,
        allow_local_binding: false,
    });
    let output = run_wrapped(
        &proxied,
        &home,
        &helper,
        "cmd.exe",
        &["/C".into(), "echo %HTTP_PROXY%".into()],
        &workspace,
    );
    assert!(
        output.status.success(),
        "proxy print failed: {}",
        text(&output)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("http://127.0.0.1:3128"),
        "HTTP_PROXY must be visible: {}",
        text(&output)
    );

    // 8. Cleanup revokes every capability ACE and removes the state file.
    let state = phoenix_sandbox::windows::load_state().unwrap().unwrap();
    assert!(!state.roots.is_empty(), "state records granted roots");
    let revoked = phoenix_sandbox::windows::revoke_all_grants().unwrap();
    assert!(revoked >= 1, "at least one grant should have been revoked");
    assert!(phoenix_sandbox::windows::load_state().unwrap().is_none());
}
