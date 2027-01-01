use base64::{Engine, engine::general_purpose::STANDARD};
use waytok_core::{model::Trigger, vision::Detector};

#[test]
#[ignore = "Requires ORT_DYLIB_PATH"]
fn runs_synthetic_onnx() {
    // A constant [1,5,8] float output with one detection at (80,60).
    let bytes=STANDARD.decode("CAg69AESBFRlc3QqsAEIAQgFCAgQAUIDb3V0SqABAACgQgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAHBCAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAoEEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAgQQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAADNzEw/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAFoeCgJpbhIYChYIARISCgIIAQoCCAMKAwigAQoDCKABYhkKA291dBISChAIARIMCgIIAQoCCAUKAggIQgIQDQ==").unwrap();
    let path = std::env::temp_dir().join(format!("waytok-test-{}.onnx", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let model = Detector::new(&Trigger::Yolo {
        path: path.to_string_lossy().into(),
        class: None,
        confidence: 60,
        size: 160,
        region: None,
    });
    std::fs::remove_file(path).unwrap();
    let hit = model
        .unwrap()
        .find(&image::RgbImage::new(320, 160))
        .unwrap()
        .unwrap();
    assert_eq!((hit.x, hit.y), (160, 40));
}
