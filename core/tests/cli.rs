use std::process::Command;

#[test]
fn check_reports_missing_or_invalid_onnx_runtime() {
    let path = std::env::temp_dir().join(format!("waytok-ort-{}.json", std::process::id()));
    let tasks = serde_json::json!([{
        "id":"demo","name":"test","display":"wayland-8","interval":500,
        "delay":0,"count":1,"edge":false,"actions":[{"kind":"wait","ms":100}],
        "trigger":{"kind":"yolo","path":"test.onnx","size":640,"confidence":60}
    }]);
    std::fs::write(&path, tasks.to_string()).unwrap();
    let check = |library: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_waytok-cli"))
            .env("WAYTOK_TASKS", &path)
            .env("ORT_DYLIB_PATH", library)
            .env_remove("XDG_RUNTIME_DIR")
            .args(["check", "demo"])
            .output()
            .unwrap()
    };
    let missing = check(&path.with_extension("missing.so"));
    let invalid = check(&path); // An existing file, but not a dynamic library.
    std::fs::remove_file(path).unwrap();
    assert!(!String::from_utf8_lossy(&missing.stderr).contains("panicked"));
    for output in [missing, invalid] {
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(error.contains("ORT_DYLIB_PATH"), "{error}");
    }
}

#[test]
fn list_and_ambiguous_name() {
    let path = std::env::temp_dir().join(format!("waytok-list-{}.json", std::process::id()));
    let make = |id| serde_json::json!({"id":id,"name":"重复","display":"wayland-8","interval":500,"delay":1000,"count":1,"edge":false,"trigger":{"kind":"point","x":1,"y":2},"actions":[{"kind":"wait","ms":100}]});
    std::fs::write(&path, serde_json::json!([make("a"), make("b")]).to_string()).unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_waytok-cli"))
            .env("WAYTOK_TASKS", &path)
            .args(args)
            .output()
            .unwrap()
    };
    let out = cli(&["list"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "a\t重复\twayland-8\nb\t重复\twayland-8\n"
    );
    let err = cli(&["check", "重复"]);
    assert_eq!(err.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&err.stderr).contains("重名"));
    std::fs::remove_file(path).unwrap();
}
