//! Changing how a home base reads, from a device. In a file of its own: it changes the settings,
//! which the other tests read.

use papyrus_server::{Options, Server};
use serde_json::{Value, json};

mod common;

#[test]
fn a_device_sets_how_the_home_base_reads() {
    common::stand_in_reader();
    let dir = std::env::temp_dir().join(format!("papyrus-reading-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let server = Server::start(Options { root: dir.join("lib"), address: Some("127.0.0.1".parse().unwrap()), port: 0, upkeep: false }).unwrap();
    let base = format!("http://{}", server.addr());
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let status = || agent.get(format!("{base}/v1/status")).call().unwrap().body_mut().read_json::<Value>().unwrap();
    let put = |body: Value| {
        let mut r = agent.put(format!("{base}/v1/reading")).send_json(body).unwrap();
        (r.status().as_u16(), r.body_mut().read_json::<Value>().unwrap_or(Value::Null))
    };
    let was = papyrus_core::Config::load();
    assert_eq!(status()["reading_settable"], true);
    assert_eq!(put(json!({ "model": "claude-opus-5-5", "effort": "high", "show_figures": true })).0, 200);
    let now = status();
    assert_eq!((&now["model"], &now["effort"], &now["show_figures"]), (&json!("claude-opus-5-5"), &json!("high"), &json!(true)));
    assert_eq!(papyrus_core::Config::load().claude_path, was.claude_path, "the other settings stay");
    for (model, effort) in [("--dangerously-skip-permissions", "high"), ("a b", "high"), ("opus", "extreme")] {
        assert_eq!(put(json!({ "model": model, "effort": effort, "show_figures": false })).0, 400, "{model} {effort}");
    }
    assert_eq!(papyrus_core::Config::load().model, "claude-opus-5-5");
    let home = papyrus_core::homebase::HomeBase::new(&base).unwrap();
    home.set_reading(&papyrus_core::homebase::Reading { harness: String::new(), model: "sonnet".into(), effort: "low".into(), show_figures: false }).unwrap();
    assert_eq!((&status()["model"], &status()["reader"]), (&json!("sonnet"), &json!("Claude (latest Sonnet, low effort)")));

    // Another reader, if it is there.
    let config = papyrus_core::Config::change(|c| {
        c.pi_path = dir.join("no-such-pi").display().to_string();
        c.codex_path = was.claude_path.clone();
    });
    config.unwrap();
    let installed = |name: &str| status()["readers"].as_array().unwrap().iter().find(|r| r["harness"] == name).unwrap()["installed"].clone();
    assert_eq!((installed("claude"), installed("pi"), installed("codex")), (json!(true), json!(false), json!(true)));
    let pick = |harness: &str| put(json!({ "harness": harness, "model": "", "effort": "low", "show_figures": false })).0;
    assert_eq!((pick("pi"), pick("nonsense")), (400, 400));
    assert_eq!(status()["harness"], "claude", "a refused change changes nothing");
    assert_eq!(pick("codex"), 200);
    assert_eq!(status()["reader"], "Codex (its default model, low thinking)");
    assert_eq!(papyrus_core::Config::load().model, "sonnet", "Claude's model waits for its return");
    assert_eq!(put(json!({ "model": "gpt-test", "effort": "low", "show_figures": false })).0, 200);
    assert_eq!((&status()["harness"], &status()["model"]), (&json!("codex"), &json!("gpt-test")), "an older device leaves the reader");

    // Settings with a slip in them are not replaced.
    let path = papyrus_core::config_path();
    let good = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, "{ \"model\": \"opus\", }").unwrap();
    let r = put(json!({ "model": "opus", "effort": "low", "show_figures": false }));
    let left = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, good).unwrap();
    assert_eq!(r.0, 500);
    assert!(left.ends_with(", }"));
    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
