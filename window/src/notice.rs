//! How macOS tells the user something, by where they may be and by who else would hear it.

use std::time::Duration;

use crate::system;

/// A Mac that nobody touched for so long makes no sound: its user is asleep, or in another room.
const EMPTY_ROOM: Duration = Duration::from_mins(30);

/// Shows a notification for this window: which one it is, a title and what there is to say. False if it doesn't, as the
/// screen is being recorded, or shared: nobody can take it back from there.
pub fn show(pane: u32, title: &str, subtitle: &str, body: &str) -> bool {
    if system::is_screen_watched() {
        return false;
    }
    let loud = !system::is_heard() && system::untouched() < EMPTY_ROOM;
    system::notify(&pane.to_string(), title, subtitle, body, loud);
    true
}
