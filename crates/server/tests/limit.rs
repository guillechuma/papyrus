//! A Claude plan's usage limit, met while reading. In a file of its own: its stand-in reader
//! refuses until told otherwise.

use papyrus_core::{Library, Status, queue::{Event, Job, Outcome, Queue}};

mod common;

#[test]
fn papers_wait_for_the_limit_to_reset_and_are_then_read() {
    let config = common::stand_in_reader();
    // The reader, refusing as Claude Code does while a file is there.
    let script = config.with_file_name("claude");
    let used_up = config.with_file_name("used-up");
    let good = std::fs::read_to_string(&script).unwrap();
    let refusal = r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your session limit · resets 3:45pm"}"#;
    std::fs::write(&script, good.replacen("cat > /dev/null\n", &format!("cat > /dev/null\nif [ -e '{}' ]; then\ncat <<'EOF'\n{refusal}\nEOF\nexit 1\nfi\n", used_up.display()), 1)).unwrap();
    std::fs::write(&used_up, "").unwrap();

    let root = std::env::temp_dir().join(format!("papyrus-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lib = Library::open(&root).unwrap();
    let ids: Vec<i64> = ["one", "two"]
        .iter()
        .map(|name| {
            let pdf = root.join(format!("{name}.pdf"));
            std::fs::write(&pdf, common::pdf_saying(name)).unwrap();
            lib.add(&pdf.display().to_string()).unwrap().0
        })
        .collect();
    let queue = Queue::new();
    for id in &ids {
        queue.push(Job::Process(*id));
    }
    let (tx, events) = std::sync::mpsc::channel();
    let (q, r) = (queue.clone(), root.clone());
    std::thread::spawn(move || papyrus_core::queue::run(&r, &q, &mut |e| drop(tx.send(e))));
    let next = || loop {
        match events.recv_timeout(std::time::Duration::from_secs(60)).unwrap() {
            Event::Progress(..) => {}
            e => return e,
        }
    };

    assert_eq!(next(), Event::Held(ids[0], "You've hit your session limit · resets 3:45pm".into()));
    let view = queue.view();
    assert_eq!(view.waiting, ids, "both still wait, in order");
    assert!(view.held.is_some() && view.done.is_empty());
    assert!(lib.queue_state(&view).held.is_some(), "devices are told");
    assert_eq!(lib.db.paper(ids[0]).unwrap().status, Status::Queued, "not failed");

    std::fs::remove_file(&used_up).unwrap();
    queue.set_paused(false);
    assert_eq!(next(), Event::Finished(ids[0], Outcome::Read));
    assert!(queue.view().held.is_none());
    assert_eq!(next(), Event::Finished(ids[1], Outcome::Read));
    let _ = std::fs::remove_dir_all(&root);
}
