//! Pley for LG TV's music pages: an artist, an album, an audiobook and Now Playing (the Android TV
//! app's `TvArtistScreen`, `TvAlbumScreen`, `TvBookScreen` and `TvNowPlayingScreen`), and the music
//! player that plays on while people browse ([`MusicPlayer`], held by the shell as its background
//! session, so the rail shows Now Playing while music has a queue).
//!
//! Pages open each other only through routes: an album's tiles open [`Route::Album`], its artist
//! link [`Route::Artist`], Play and Shuffle [`Route::NowPlaying`], as a book's Play does; a tile's
//! actions (long OK or the menu key) open over the page ([`pley_shell::AppCx::tile_actions`]).

mod album;
mod artist;
mod book;
mod book_page;
mod books;
mod late_engine;
mod now_playing;
mod pages;
mod player;
mod widgets;

pub use album::AlbumScreen;
pub use artist::ArtistScreen;
pub use book::BookScreen;
pub use books::{BookNow, book_now, play_book};
pub use now_playing::NowPlayingScreen;
pub use player::{Gathered, MusicPlayer, bring_back, cast, current_track, gather, gathered, music, play};

use pley_shell::{AppCx, Route, Screen};

/// The screen of `route` when it is one of this crate's pages: an artist, an album, a book, Now
/// Playing.
pub fn screen(route: &Route, _cx: &mut AppCx) -> Option<Box<dyn Screen>> {
    match route {
        Route::Artist { id } => Some(Box::new(ArtistScreen::new(*id))),
        Route::Album { id, track_id } => Some(Box::new(AlbumScreen::new(*id, *track_id))),
        Route::Book { id } => Some(Box::new(BookScreen::new(*id))),
        Route::NowPlaying => Some(Box::new(NowPlayingScreen::new())),
        _ => None,
    }
}
