//! The system's media controls: what plays and how far it is, in the Xbox guide and on a phone's
//! remote, and their buttons as the app's keys.

use std::sync::{Arc, Mutex, PoisonError};

use pley_base::Key;
use pley_core::device::{Cover, NowPlaying, Place};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::core::Result;

use crate::window::Keys;

pub struct Controls {
    system: SystemMediaTransportControls,
    shown: Arc<Mutex<Shown>>,
}

#[derive(Default)]
struct Shown {
    what: Option<NowPlaying>,
    /// The cover fetched last, and its address: a book's chapters, an album's tracks share theirs.
    cover: Option<(String, RandomAccessStreamReference)>,
}

impl Controls {
    /// The controls of the calling thread's window, whose buttons are pressed on `keys`.
    pub fn new(keys: Keys) -> Result<Controls> {
        let system = SystemMediaTransportControls::GetForCurrentView()?;
        system.SetIsEnabled(false)?;
        let pressed = move |args: &SystemMediaTransportControlsButtonPressedEventArgs| {
            if let Some(key) = key_of(args.Button()?) {
                keys.press(key);
            }
            Ok(())
        };
        system.ButtonPressed(&TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, args| pressed(args.ok()?)))?;
        Ok(Controls { system, shown: Arc::default() })
    }

    /// Shows what plays, or nothing.
    pub fn show(&self, what: Option<&NowPlaying>) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.what.as_ref() == what {
            return;
        }
        let told = match what {
            Some(now) => self.tell(now, &shown),
            None => self.clear(),
        };
        if let Err(e) = told {
            log::warn!("the system's media controls say what was: {e}");
        }
        let fetched = |cover: &&Cover| shown.cover.as_ref().is_some_and(|(url, _)| *url == cover.url);
        let wanted = what.and_then(|now| now.cover.as_ref()).filter(|cover| !fetched(cover));
        let asked = wanted.filter(|w| shown.what.as_ref().and_then(|was| was.cover.as_ref()) != Some(w)).cloned();
        shown.what = what.cloned();
        drop(shown);
        if let Some(cover) = asked {
            self.fetch(cover);
        }
    }

    /// Shows how far what plays is.
    pub fn at(&self, place: Place) {
        let told = (|| {
            let line = SystemMediaTransportControlsTimelineProperties::new()?;
            let (start, end) = (span(0), span(place.of_ms));
            line.SetStartTime(start)?;
            line.SetMinSeekTime(start)?;
            line.SetEndTime(end)?;
            line.SetMaxSeekTime(end)?;
            line.SetPosition(span(place.at_ms.clamp(0, place.of_ms)))?;
            self.system.UpdateTimelineProperties(&line)
        })();
        if let Err(e) = told {
            log::warn!("the system's media controls say another place: {e}");
        }
    }

    /// Fetches a cover, and shows it if it is still that of what plays.
    fn fetch(&self, cover: Cover) {
        let (system, shown) = (self.system.clone(), self.shown.clone());
        let fetching = std::thread::Builder::new().name("pley-cover".into()).spawn(move || {
            let bytes = match cover.from.fetch(&cover.url) {
                Ok(bytes) => bytes,
                Err(e) => return log::debug!("the system's media controls show no cover: {e}"),
            };
            let made = picture(&bytes);
            let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
            if shown.what.as_ref().and_then(|now| now.cover.as_ref()) != Some(&cover) {
                return;
            }
            let told = made.and_then(|picture| {
                let text = system.DisplayUpdater()?;
                text.SetThumbnail(&picture)?;
                text.Update()?;
                shown.cover = Some((cover.url, picture));
                Ok(())
            });
            if let Err(e) = told {
                log::warn!("the system's media controls show no cover: {e}");
            }
        });
        if let Err(e) = fetching {
            log::warn!("the system's media controls show no cover: {e}");
        }
    }

    fn tell(&self, now: &NowPlaying, shown: &Shown) -> Result<()> {
        let s = &self.system;
        s.SetIsEnabled(true)?;
        s.SetIsPlayEnabled(true)?;
        s.SetIsPauseEnabled(true)?;
        s.SetIsStopEnabled(true)?;
        s.SetIsNextEnabled(now.next)?;
        s.SetIsPreviousEnabled(now.previous)?;
        s.SetIsFastForwardEnabled(now.skips)?;
        s.SetIsRewindEnabled(now.skips)?;
        s.SetPlaybackStatus(if now.paused { MediaPlaybackStatus::Paused } else { MediaPlaybackStatus::Playing })?;
        fn named(n: &NowPlaying) -> (bool, &str, &str, Option<&Cover>) {
            (n.music, &n.title, &n.subtitle, n.cover.as_ref())
        }
        if shown.what.as_ref().map(named) == Some(named(now)) {
            return Ok(());
        }
        let text = s.DisplayUpdater()?;
        text.ClearAll()?;
        if now.music {
            text.SetType(MediaPlaybackType::Music)?;
            text.MusicProperties()?.SetTitle(&now.title.as_str().into())?;
            text.MusicProperties()?.SetArtist(&now.subtitle.as_str().into())?;
        } else {
            text.SetType(MediaPlaybackType::Video)?;
            text.VideoProperties()?.SetTitle(&now.title.as_str().into())?;
            text.VideoProperties()?.SetSubtitle(&now.subtitle.as_str().into())?;
        }
        if let Some((url, picture)) = &shown.cover
            && now.cover.as_ref().is_some_and(|cover| cover.url == *url)
        {
            text.SetThumbnail(picture)?;
        }
        text.Update()
    }

    fn clear(&self) -> Result<()> {
        self.system.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
        self.system.DisplayUpdater()?.ClearAll()?;
        self.system.DisplayUpdater()?.Update()?;
        self.system.SetIsEnabled(false)
    }
}

/// A picture's file, as the system reads one.
fn picture(bytes: &[u8]) -> Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}

fn span(ms: i64) -> TimeSpan {
    TimeSpan { Duration: ms * 10_000 }
}

/// The app's key for a button.
fn key_of(button: Button) -> Option<Key> {
    Some(match button {
        Button::Play => Key::Play,
        Button::Pause => Key::Pause,
        Button::Stop => Key::Stop,
        Button::Next => Key::Next,
        Button::Previous => Key::Previous,
        Button::FastForward => Key::FastForward,
        Button::Rewind => Key::Rewind,
        Button::ChannelUp => Key::ChannelUp,
        Button::ChannelDown => Key::ChannelDown,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_shown_is_a_key() {
        for (button, key) in [
            (Button::Play, Key::Play),
            (Button::Pause, Key::Pause),
            (Button::Stop, Key::Stop),
            (Button::Next, Key::Next),
            (Button::Previous, Key::Previous),
            (Button::FastForward, Key::FastForward),
            (Button::Rewind, Key::Rewind),
        ] {
            assert_eq!(key_of(button), Some(key));
        }
        assert_eq!(key_of(Button::Record), None);
    }
}
