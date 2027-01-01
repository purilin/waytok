use std::{thread::sleep, time::Duration};
use waytok_core::{
    desktop,
    model::{Action, Button, MouseTarget, Task, Trigger},
    runner::Runner,
};

#[test]
#[ignore = "Requires two isolated Sway instances, run via CI"]
fn isolated_sessions() {
    assert_eq!(std::env::var("WAYTOK_HEADLESS_TEST").as_deref(), Ok("yes"));
    let sessions = desktop::displays().unwrap();
    assert_eq!(sessions.len(), 2, "{sessions:?}");
    for (d, width) in sessions.into_iter().zip([800, 1024]) {
        assert!(d.online && d.mouse && d.keyboard, "{d:?}");
        let name = d.name;
        let frame = desktop::capture(&name).unwrap();
        assert_eq!(frame.width(), width);
        let t = Task {
            id: "test".into(),
            name: "headless".into(),
            display: name.clone(),
            trigger: Trigger::Point { x: 80, y: 100 },
            actions: vec![
                Action::Mouse {
                    x: 0,
                    y: 0,
                    name: None,
                    button: Button::Left,
                    target: MouseTarget::Hit,
                    dx: 0,
                    dy: 0,
                    hold: 0,
                },
                Action::Key {
                    name: None,
                    chord: "Return".into(),
                },
                Action::Text {
                    name: None,
                    text: "hello".into(),
                },
                Action::Command {
                    name: None,
                    script: format!(
                        "test \"$WAYLAND_DISPLAY:$WAYTOK_X:$WAYTOK_Y\" = {name}:80:100"
                    ),
                },
            ],
            interval: 100,
            delay: 0,
            count: 2,
            edge: false,
        };
        let r = Runner::default();
        let mut delayed = t.clone();
        delayed.delay = 30000;
        r.start(delayed).unwrap();
        assert!(r.start(t.clone()).is_err());
        assert!(Runner::default().start(t.clone()).is_err());
        r.stop();
        for _ in 0..100 {
            if !r.status().running {
                break;
            }
            sleep(Duration::from_millis(10));
        }
        assert_eq!(r.status().phase, "已停止");
        assert_eq!(r.status().cycles, 0);
        r.start(t).unwrap();
        for _ in 0..200 {
            if !r.status().running {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        let s = r.status();
        assert_eq!(s.phase, "已完成", "{:?}", s.logs);
        assert_eq!(s.fired, 2);
    }
}
