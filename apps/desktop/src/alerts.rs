//! System notifications: when Claude finishes a reading while you're in another app, the
//! system says so, and clicking it opens the paper.

use crate::state::App;
use rune::Waker;

/// Listen for clicks on our notifications. Call once at launch.
pub fn setup(s: &mut App, wake: Waker) {
    s.alerts_on = true;
    let clicks = s.alert_clicks.clone();
    rune_notify::on_click(move |c| {
        if let Some(key) = c.get("paper") {
            clicks.lock().unwrap().push(key.to_owned());
            wake();
        }
    });
}

/// Post one, unless Papyrus is in front: there the status bar already says it.
pub fn post(s: &App, heading: &str, title: &str, key: &str) {
    if !s.alerts_on || !rune_notify::available() || rune_notify::app_focused() {
        return;
    }
    let n = rune_notify::Notification::new(format!("paper-{key}"), heading).body(title).info("paper", key).group("readings");
    rune_notify::post(&n);
}

impl App {
    /// Open a paper whose notification was clicked, and bring the window forward.
    pub fn take_alert_clicks(&mut self) -> bool {
        let keys: Vec<String> = std::mem::take(&mut *self.alert_clicks.lock().unwrap());
        let Some(key) = keys.last() else { return false };
        self.open_key(key);
        rune_notify::bring_to_front();
        true
    }
}
