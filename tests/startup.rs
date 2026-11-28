use std::process::Command;

#[test]
fn reports_address_in_use() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = held.local_addr().unwrap().to_string();
    let out = Command::new(env!("CARGO_BIN_EXE_agentic-search"))
        .args([
            "--data",
            concat!(env!("CARGO_MANIFEST_DIR"), "/data/sample.jsonl"),
        ])
        .args(["--addr", &addr])
        .env("NO_COLOR", "1")
        .env("RUST_LOG", "info")
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    let errors: Vec<_> = stdout.lines().filter(|l| l.contains("ERROR")).collect();

    assert!(!out.status.success());
    assert_eq!(errors.len(), 1, "{stdout}");
    assert!(errors[0].contains("cannot listen"), "{}", errors[0]);
    assert!(errors[0].contains(&addr), "{}", errors[0]);
    assert!(errors[0].to_lowercase().contains("in use"), "{}", errors[0]);
    assert!(!stderr.contains("Os {"), "{stderr}");
}
