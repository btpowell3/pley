//! An audiobook in the app's music player, as a book's page asks for it: playing its parts, and
//! which of them plays now.

use pley_core::model::BookQueue;
use pley_shell::{AppCx, CastTracks};

use crate::player;

/// The part of a book in the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookNow {
    /// The part.
    pub part: i64,
    /// It plays, or is about to.
    pub playing: bool,
    /// Where it is, in ms.
    pub position_ms: i64,
}

/// Plays a book's parts in their order, from the part and place the queue starts at, at the speed
/// books play at; false without a server to play from. What the listing left out of its parts, the
/// book says.
pub fn play_book(cx: &mut AppCx, book: BookQueue) -> bool {
    let BookQueue { title, poster_url, mut parts, start, from_ms, .. } = book;
    for part in &mut parts {
        part.parent_title.get_or_insert_with(|| title.clone());
        part.poster_url = part.poster_url.take().or_else(|| poster_url.clone());
    }
    player::cast(cx, CastTracks { tracks: parts, at: start, shuffle: false, start_ms: from_ms })
}

/// The book's part in the player; none while it has music or nothing, or once it heard the end of
/// what it had.
pub fn book_now(cx: &mut AppCx) -> Option<BookNow> {
    let m = player::music(cx)?;
    let now = m.now_playing().filter(|n| n.track.kind.book() && !n.ended)?;
    Some(BookNow { part: now.track.id, playing: m.marks_playing(), position_ms: m.position_ms() })
}
