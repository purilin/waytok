use std::process::Command;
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
