//! Public driver regressions. The no-op compiler tests exercise the staging
//! layer even on machines that only have a Rust toolchain.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn cli(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bloodpp"));
    command
        .current_dir(root)
        .args(args)
        .env_remove("BLOODPP_CACHE_DIR")
        .env_remove("BLOODPP_NO_CACHE");
    command
}
fn output(root: &Path, args: &[&str], success: bool) -> Output {
    let out = cli(root, args).output().unwrap();
    assert_eq!(
        out.status.success(),
        success,
        "{args:?} stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}
fn ok(root: &Path, args: &[&str]) -> String {
    String::from_utf8(output(root, args, true).stdout).unwrap()
}

fn package(root: &Path) {
    fs::write(
        root.join("package.blood"),
        r#"Package { name: "app", entry: "app.main" }"#,
    )
    .unwrap();
    fs::write(
        root.join("main.bpp"),
        "namespace app\npub fn main() { assert value() == 1 }\n",
    )
    .unwrap();
    fs::write(
        root.join("helper.bloodpp"),
        "namespace app\nfn value() -> u64 => 1\n",
    )
    .unwrap();
}

#[cfg(unix)]
#[test]
fn cache_compiles_only_changed_inputs_and_keeps_the_mirror_exact() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    package(dir);
    let check = || {
        String::from_utf8(output(dir, &["check", "--cache-stats", "--blood", "true"], true).stderr)
            .unwrap()
    };
    assert!(check().contains("compiled=2 reused=0 written=3"));
    let data = fs::read_dir(dir.join(".bloodpp/cache-v2"))
        .unwrap()
        .filter_map(|f| f.ok())
        .find(|e| e.path().is_dir())
        .unwrap()
        .path()
        .join("data");
    let main = data.join("project/main.blood");
    let modified = fs::metadata(&main).unwrap().modified().unwrap();
    assert!(check().contains("compiled=0 reused=2 written=0"));
    fs::write(
        dir.join("helper.bloodpp"),
        "namespace app\nfn value() -> u64 => 2\n",
    )
    .unwrap();
    assert!(check().contains("compiled=1 reused=1 written=1"));
    assert_eq!(modified, fs::metadata(&main).unwrap().modified().unwrap());
    fs::write(&main, "damaged mirror").unwrap();
    assert!(check().contains("compiled=0 reused=2 written=1"));
    assert!(fs::read_to_string(&main).unwrap().contains("pub fn main"));
    for e in fs::read_dir(data.join("translations")).unwrap() {
        fs::write(e.unwrap().path(), "corrupt").unwrap();
    }
    assert!(check().contains("compiled=2 reused=0 written=0"));
    fs::remove_file(dir.join("helper.bloodpp")).unwrap();
    assert!(check().contains("compiled=0 reused=1 written=0 removed=1"));
    assert!(!data.join("project/helper.blood").exists());
    ok(dir, &["clean"]);
    assert!(!data.exists());
    assert!(check().contains("compiled=1 reused=0"));
    let out = output(
        dir,
        &["check", "--no-cache", "--cache-stats", "--blood", "true"],
        true,
    );
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("temporary compiled=1 reused=0")
    );
    assert!(check().contains("compiled=0 reused=1"));
}

#[cfg(unix)]
#[test]
fn caches_are_isolated_and_never_follow_directory_links() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    package(dir);
    let private = tempfile::tempdir().unwrap();
    fs::write(private.path().join("keep"), "safe").unwrap();
    std::os::unix::fs::symlink(private.path(), dir.join(".bloodpp")).unwrap();
    output(dir, &["check", "--blood", "true"], false);
    output(dir, &["clean"], false);
    assert_eq!(fs::read_dir(private.path()).unwrap().count(), 1);
    for input in ["main.bpp", "helper.bloodpp", "."] {
        let out = output(
            dir,
            &[
                "check",
                input,
                "--cache-dir",
                "build",
                "--cache-stats",
                "--blood",
                "true",
            ],
            true,
        );
        assert!(String::from_utf8(out.stderr).unwrap().contains("reused=0"));
    }
    ok(dir, &["clean", "main.bpp", "--cache-dir", "build"]);
    let out = output(
        dir,
        &[
            "check",
            "helper.bloodpp",
            "--cache-dir",
            "build",
            "--cache-stats",
            "--blood",
            "true",
        ],
        true,
    );
    assert!(String::from_utf8(out.stderr).unwrap().contains("reused=1"));
}

#[cfg(unix)]
#[test]
fn watch_debounces_and_recovers_from_a_failed_edit() {
    use std::{
        io::{BufRead, BufReader},
        process::Stdio,
        sync::mpsc,
        thread,
        time::Duration,
    };
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    package(dir);
    let mut child = cli(
        dir,
        &[
            "watch",
            "--mode",
            "check",
            "--interval",
            "15",
            "--debounce",
            "100",
            "--count",
            "3",
            "--blood",
            "true",
        ],
    )
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("(exit") && tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut receive = || {
        rx.recv_timeout(Duration::from_secs(15))
            .unwrap_or_else(|e| {
                let _ = child.kill();
                panic!("watch: {e}")
            })
    };
    assert!(receive().contains("cycle 1 passed"));
    fs::create_dir(dir.join("target")).unwrap();
    fs::write(dir.join("target/ignore.bpp"), "fn {").unwrap();
    fs::write(dir.join("edit.bpp"), "fn helper() {}").unwrap();
    fs::write(dir.join("edit.bpp"), "fn helper() {").unwrap();
    assert!(receive().contains("cycle 2 failed"));
    fs::remove_file(dir.join("edit.bpp")).unwrap();
    assert!(receive().contains("cycle 3 passed"));
    assert!(child.wait().unwrap().success());
}

#[test]
#[ignore = "requires Blood 0.0.19"]
fn cache_invalidates_callers_deletions_and_repaired_type_errors() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    package(dir);
    ok(dir, &["run"]);
    ok(dir, &["run"]);
    fs::write(
        dir.join("helper.bloodpp"),
        "namespace app\nfn value() -> str => \"x\"\n",
    )
    .unwrap();
    let problem = output(dir, &["check"], false);
    assert!(String::from_utf8_lossy(&problem.stderr).contains("main.bpp"));
    fs::remove_file(dir.join("helper.bloodpp")).unwrap();
    output(dir, &["check"], false);
    fs::write(
        dir.join("other.bpp"),
        "namespace app\nfn value() -> u64 => 1\n",
    )
    .unwrap();
    ok(dir, &["run"]);
    fs::write(
        dir.join("other.bpp"),
        "namespace app\nfn value() -> u64 => 2\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.bpp"),
        "namespace app\npub fn main() { assert value() == 2 }\n",
    )
    .unwrap();
    ok(dir, &["run"]);
}

#[test]
#[ignore = "requires Blood 0.0.19"]
fn native_package_operations_persist_and_export_mixed_workspaces_offline() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    for name in ["math", "app"] {
        fs::create_dir(dir.join(name)).unwrap();
    }
    fs::write(
        dir.join("workspace.blood"),
        r#"Workspace { members: ["app","math"] }"#,
    )
    .unwrap();
    let manifest = dir.join("app/package.blood");
    let app = r#"Package { name: "app", entry: "app.main" }"#;
    fs::write(&manifest, app).unwrap();
    fs::write(
        dir.join("math/package.blood"),
        r#"Package { name: "math" }"#,
    )
    .unwrap();
    fs::write(
        dir.join("math/lib.bpp"),
        "namespace math\npub fn double(n: u64) -> u64 => n * 2\n",
    )
    .unwrap();
    fs::write(
        dir.join("app/main.bpp"),
        "namespace app\npub fn main() { assert math.double(3) == 6 }\n",
    )
    .unwrap();
    ok(
        dir,
        &[
            "pkg",
            "--project",
            "app",
            "add",
            "../math",
            "--offline",
            "--dry-run",
        ],
    );
    assert_eq!(fs::read_to_string(&manifest).unwrap(), app);
    ok(
        dir,
        &["pkg", "add", "../math", "--project", "app", "--offline"],
    );
    assert!(fs::read_to_string(&manifest).unwrap().contains("../math"));
    ok(dir, &["pkg", "lock", "--offline"]);
    assert!(dir.join("package.lock").is_file());
    ok(dir, &["pkg", "fetch", "--offline"]);
    ok(dir, &["pkg", "update", "--offline", "--dry-run"]);
    let info: serde_json::Value =
        serde_json::from_str(&ok(dir, &["pkg", "info", "math", "--json"])).unwrap();
    assert_eq!(info["name"], "math");
    assert!(ok(dir, &["pkg", "why", "math"]).contains("app -> math"));
    ok(dir, &["check"]);
    let dest = tempfile::tempdir().unwrap();
    let dest = dest.path().join("dist");
    ok(dir, &["pkg", "export", dest.to_str().unwrap()]);
    assert!(dest.join("math/lib.blood").is_file());
    ok(&dest, &["check"]);
    ok(dir, &["pkg", "-C", "app", "remove", "math"]);
    assert!(!fs::read_to_string(&manifest).unwrap().contains("../math"));
}

#[cfg(unix)]
#[test]
fn concurrent_commands_share_one_atomic_translation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    package(dir);
    let outputs = std::thread::scope(|group| {
        let jobs = (0..5)
            .map(|_| {
                group.spawn(|| output(dir, &["check", "--cache-stats", "--blood", "true"], true))
            })
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|j| String::from_utf8(j.join().unwrap().stderr).unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        outputs
            .iter()
            .filter(|s| s.contains("compiled=2 reused=0 written=3"))
            .count(),
        1,
        "{outputs:?}"
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|s| s.contains("compiled=0 reused=2 written=0"))
            .count(),
        4
    );
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn watch_builds_a_program_and_runs_tests_with_real_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    ok(dir, &["new", "demo"]);
    let text = ok(dir, &["watch", "demo", "--count", "1"]);
    assert!(text.contains("passed=1"), "{text}");
    let program = Command::new(dir.join("target/bloodpp/demo"))
        .output()
        .unwrap();
    assert_eq!(program.stdout, b"Hello, Blood++! count = 3\n");
    fs::write(
        dir.join("demo/bad.bpp"),
        "namespace demo\nfn broken() -> u64 => false\n",
    )
    .unwrap();
    let failure = output(
        dir,
        &["watch", "demo", "--mode", "check", "--count", "1"],
        false,
    );
    assert!(String::from_utf8_lossy(&failure.stderr).contains("type_mismatch"));
}

#[test]
#[ignore = "requires Blood 0.0.19 and native tools"]
fn scaffolded_workspace_resolves_local_bloodpp_packages() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    ok(dir, &["new", "calc-workspace", "--workspace"]);
    let ws = dir.join("calc-workspace");
    ok(&ws, &["new", "packages/math", "--lib"]);
    ok(&ws, &["new", "packages/app"]);
    assert!(
        fs::read_to_string(ws.join("workspace.blood"))
            .unwrap()
            .contains("toolchain")
    );
    assert!(
        !fs::read_to_string(ws.join("packages/math/package.blood"))
            .unwrap()
            .contains("toolchain")
    );
    ok(
        &ws,
        &["pkg", "-C", "packages/app", "add", "../math", "--offline"],
    );
    ok(&ws, &["check"]);
    assert!(ok(&ws, &["test"]).contains("passed=2"));
    ok(&ws, &["build", "--entry", "app.main", "-o", "target/app"]);
    ok(
        &ws,
        &["pkg", "-C", "packages/math", "export", "../math-blood"],
    );
    ok(dir, &["check", "math-blood"]);
}
