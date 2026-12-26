//! One of the system's players, and the surface its pictures go on.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use pley_demux::Ticks;
use windows::Foundation::{Size, TimeSpan, TypedEventHandler};
use windows::Media::Playback::{
    CurrentMediaPlaybackItemChangedEventArgs, MediaPlaybackItem, MediaPlaybackItemChangedReason,
    MediaPlaybackItemErrorCode, MediaPlaybackItemFailedEventArgs, MediaPlaybackList, MediaPlaybackSession,
    MediaPlaybackState, MediaPlayer, MediaPlayerError, MediaPlayerFailedEventArgs, MediaPlayerSurface,
};
use windows::UI::Composition::{Compositor, ICompositionSurface};
use windows::core::{HRESULT, IInspectable, Ref, Result};

/// What the system's player tells.
#[derive(Debug)]
pub enum Event {
    Opened,
    Failed(MediaPlayerError, HRESULT, String),
    Ended,
    Jumped,
    /// It went on to the next song of its row.
    WentOn,
    /// This song of its row can't be played, be it the one that is on or the next.
    SongFailed(MediaPlaybackItem, MediaPlayerError, HRESULT),
}

/// Numbers the sources of all players.
static SOURCE: AtomicU64 = AtomicU64::new(1);
/// The number events have that a source tells after it was left.
const LEFT: u64 = 0;

pub struct Seat {
    pub player: MediaPlayer,
    pub playing: MediaPlaybackSession,
    surface: Option<MediaPlayerSurface>,
    /// In what size its pictures are made, in pixels.
    size: Option<(u32, u32)>,
    /// The songs it plays without a gap: the one that is on, and the next.
    row: Option<MediaPlaybackList>,
    tell: Arc<dyn Fn(Event) + Send + Sync>,
    /// Its source's number, for its events to be told from those of the last one.
    source: Arc<AtomicU64>,
}

impl Seat {
    /// A player as loud as `volume`, whose events go to `tell` with their source's number.
    pub fn new(volume: f64, tell: impl Fn(u64, Event) + Send + Sync + 'static) -> Result<Seat> {
        let player = MediaPlayer::new()?;
        // The app answers the controller's media keys and the system's own controls itself.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetAutoPlay(false)?;
        player.SetVolume(volume)?;
        let playing = player.PlaybackSession()?;
        let source = Arc::<AtomicU64>::default();
        let told = source.clone();
        let tell: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| tell(told.load(Ordering::SeqCst), event));
        let (opened, ended, jumped, failed) = (tell.clone(), tell.clone(), tell.clone(), tell.clone());
        player.MediaOpened(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |_, _| {
            opened(Event::Opened);
            Ok(())
        }))?;
        player.MediaEnded(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |_, _| {
            ended(Event::Ended);
            Ok(())
        }))?;
        playing.SeekCompleted(&TypedEventHandler::<MediaPlaybackSession, IInspectable>::new(move |_, _| {
            jumped(Event::Jumped);
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::<MediaPlayer, MediaPlayerFailedEventArgs>::new(move |_, args| {
            let args = args.ok()?;
            let code = args.ExtendedErrorCode().unwrap_or_default();
            failed(Event::Failed(
                args.Error()?,
                code,
                format!("{} ({code:?})", args.ErrorMessage().unwrap_or_default()),
            ));
            Ok(())
        }))?;
        Ok(Seat { player, playing, surface: None, size: None, row: None, tell, source })
    }

    /// Opens `item`, the picture of the last one staying until its first.
    pub fn open(&mut self, item: &MediaPlaybackItem) -> Result<()> {
        self.row = None;
        self.source.store(SOURCE.fetch_add(1, Ordering::SeqCst), Ordering::SeqCst);
        self.player.SetSource(item)
    }

    /// Opens a song, which others may follow without a gap.
    pub fn open_row(&mut self, item: &MediaPlaybackItem) -> Result<()> {
        let row = MediaPlaybackList::new()?;
        row.Items()?.Append(item)?;
        let tell = self.tell.clone();
        row.CurrentItemChanged(&TypedEventHandler::new(
            move |_, args: Ref<CurrentMediaPlaybackItemChangedEventArgs>| {
                if args.ok()?.Reason()? == MediaPlaybackItemChangedReason::EndOfStream {
                    tell(Event::WentOn);
                }
                Ok(())
            },
        ))?;
        let tell = self.tell.clone();
        // The player itself says nothing of a song in a row.
        row.ItemFailed(&TypedEventHandler::new(move |_, args: Ref<MediaPlaybackItemFailedEventArgs>| {
            let args = args.ok()?;
            let error = args.Error()?;
            let kind = match error.ErrorCode()? {
                MediaPlaybackItemErrorCode::NetworkError => MediaPlayerError::NetworkError,
                MediaPlaybackItemErrorCode::SourceNotSupportedError => MediaPlayerError::SourceNotSupported,
                _ => MediaPlayerError::DecodingError,
            };
            tell(Event::SongFailed(args.Item()?, kind, error.ExtendedError()?));
            Ok(())
        }))?;
        self.source.store(SOURCE.fetch_add(1, Ordering::SeqCst), Ordering::SeqCst);
        self.player.SetSource(&row)?;
        self.row = Some(row);
        Ok(())
    }

    /// Has `item` follow the song that is on. False when that one is alone.
    pub fn follow(&self, item: &MediaPlaybackItem) -> Result<bool> {
        let Some(row) = &self.row else { return Ok(false) };
        let items = row.Items()?;
        // What played already goes now, not as the one after it starts.
        while items.Size()? > 1 {
            items.RemoveAt(0)?;
        }
        items.Append(item)?;
        Ok(true)
    }

    /// Nothing is to follow the song that is on.
    pub fn end_row(&self, next: &MediaPlaybackItem) {
        let taken = |row: &MediaPlaybackList| -> Result<()> {
            let (items, mut at) = (row.Items()?, 0);
            if items.IndexOf(next, &mut at)? { items.RemoveAt(at) } else { Ok(()) }
        };
        if let Some(Err(e)) = self.row.as_ref().map(taken) {
            log::warn!("the next song isn't taken back: {e}");
        }
    }

    /// Whether `item` is the song that is on.
    pub fn is_at(&self, item: &MediaPlaybackItem) -> bool {
        self.row.as_ref().and_then(|row| row.CurrentItem().ok()).is_some_and(|on| on == *item)
    }

    /// Whether it is paused, be it by the system.
    pub fn is_paused(&self) -> bool {
        self.playing.PlaybackState() == Ok(MediaPlaybackState::Paused)
    }

    /// Whether the source numbered `source` is the one it has: not the last one, once it was left.
    pub fn has(&self, source: u64) -> bool {
        source != LEFT && self.source.load(Ordering::SeqCst) == source
    }

    /// Stops, the picture staying. Its events are nobody's any more.
    pub fn leave(&self) {
        self.source.store(LEFT, Ordering::SeqCst);
        let _ = self.player.Pause();
    }

    /// Lets go of its source, and with it of the decoder and the picture.
    pub fn clear(&mut self) {
        self.leave();
        self.row = None;
        if let Err(e) = self.player.SetSource(None) {
            log::warn!("the last video isn't let go: {e}");
        }
    }

    pub fn close(self) {
        self.leave();
        let _ = self.player.Close();
    }

    /// Where it is, and whether it runs.
    pub fn place(&self) -> Option<(Ticks, bool)> {
        let state = self.playing.PlaybackState().ok()?;
        Some((self.playing.Position().ok()?.Duration, state == MediaPlaybackState::Playing))
    }

    pub fn jump(&self, to: Ticks) {
        if let Err(e) = self.playing.SetPosition(TimeSpan { Duration: to }) {
            log::warn!("the player doesn't jump: {e}");
        }
    }

    /// What its pictures are drawn on.
    pub fn surface(&mut self, compositor: &Compositor) -> Result<ICompositionSurface> {
        let surface = match self.surface.take() {
            Some(surface) => surface,
            None => self.player.GetSurface(compositor)?,
        };
        self.surface.insert(surface).CompositionSurface()
    }

    /// Makes its pictures in this many pixels.
    pub fn fit(&mut self, size: (u32, u32)) {
        if self.size.replace(size) != Some(size)
            && let Err(e) = self.player.SetSurfaceSize(Size { Width: size.0 as f32, Height: size.1 as f32 })
        {
            log::warn!("the picture's size isn't set: {e}");
        }
    }
}
