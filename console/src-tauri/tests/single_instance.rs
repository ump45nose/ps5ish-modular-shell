use modular_shell_console::single_instance::{acquire, Instance};
use std::{
    io,
    path::PathBuf,
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> io::Result<Self> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("repository root")
            .join(".spec/runs/stage-3");
        std::fs::create_dir_all(&root)?;
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let path = root.join(format!("single-instance-{}-{unique}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn cleanup(&self) -> io::Result<()> {
        match std::fs::remove_file(self.0.join("unexpected-write")) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        std::fs::remove_dir(&self.0)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}
#[test]
fn child_instance() {
    if std::env::var_os("MODULAR_SHELL_TEST_CHILD").is_none() {
        return;
    }
    match acquire().unwrap() {
        Instance::Secondary => (),
        Instance::Primary(_, _) => {
            std::fs::write(
                std::env::var_os("MODULAR_SHELL_TEST_SENTINEL").unwrap(),
                "unexpected write",
            )
            .unwrap();
            panic!("child obtained ownership");
        }
    }
}
#[test]
fn second_process_only_wakes_primary() {
    let (guard, wake) = match acquire().unwrap() {
        Instance::Primary(g, rx) => (g, rx),
        Instance::Secondary => panic!("already running"),
    };
    let test_dir = TestDirectory::new().expect("create isolated test directory");
    let marker = test_dir.0.join("unexpected-write");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_instance", "--nocapture"])
        .env("MODULAR_SHELL_TEST_CHILD", "1")
        .env("MODULAR_SHELL_TEST_SENTINEL", &marker)
        .status()
        .unwrap();
    let woke_primary = wake.recv_timeout(Duration::from_secs(5)).is_ok();
    let wrote_marker = marker.exists();
    drop(guard);
    test_dir.cleanup().expect("clean isolated test directory");
    assert!(status.success());
    assert!(woke_primary);
    assert!(!wrote_marker);
}
