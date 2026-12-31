use std::net::{Ipv4Addr, TcpListener};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_powerz-link");

struct TestServer(Child);

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn command_output_is_redirectable() {
    let version = Command::new(EXE).arg("-V").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        format!("PowerZ Link {}", env!("CARGO_PKG_VERSION"))
    );
    let help = Command::new(EXE).arg("--help").output().unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("powerz-link [命令]") && text.contains("--read-only"));
    assert_eq!(text.contains("文件.pzl"), cfg!(feature = "gui"));
    let error = Command::new(EXE).args(["run", "-p", "0"]).output().unwrap();
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("端口不能为 0")
    );
}

#[test]
fn same_binary_serves_and_reports_status() {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
        .to_string();
    let mut server = TestServer(
        Command::new(EXE)
            .args([
                "run",
                "-r",
                "-b",
                "127.0.0.1",
                "-p",
                &port,
                "-D",
                "-i",
                "powerz-link-integration-test",
                "-m",
                "hid",
                "-n",
                "Loopback",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        assert!(server.0.try_wait().unwrap().is_none());
        let output = Command::new(EXE)
            .args(["stat", "-b", "127.0.0.1", "-p", &port])
            .output()
            .unwrap();
        if output.status.success() {
            assert!(
                String::from_utf8(output.stdout)
                    .unwrap()
                    .contains("Loopback")
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
