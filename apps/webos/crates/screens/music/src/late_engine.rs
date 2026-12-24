//! The device's player, made once there is something to play: what waits from the app's last run asks
//! nothing of the TV as the app starts.

use std::sync::Arc;

use pley_base::Rect;
use pley_core::Device;
use pley_core::media::{EngineEvent, EngineStats, LoadRequest, NullEngine, PlayerEngine};

/// The device's player from the first load on; until then, one that plays nothing.
pub struct LateEngine {
    /// The device, until its player is made.
    device: Option<Arc<dyn Device>>,
    engine: Box<dyn PlayerEngine>,
}

impl LateEngine {
    pub fn new(device: Arc<dyn Device>) -> LateEngine {
        LateEngine { device: Some(device), engine: Box::new(NullEngine::default()) }
    }
}

impl PlayerEngine for LateEngine {
    fn load(&mut self, req: LoadRequest) {
        if let Some(device) = self.device.take() {
            self.engine = device.engine();
        }
        self.engine.load(req);
    }

    fn play(&mut self) {
        self.engine.play();
    }

    fn pause(&mut self) {
        self.engine.pause();
    }

    fn seek(&mut self, position_ms: u64) {
        self.engine.seek(position_ms);
    }

    fn set_rate(&mut self, rate: f32) -> bool {
        self.engine.set_rate(rate)
    }

    fn select_audio(&mut self, ordinal: usize) -> bool {
        self.engine.select_audio(ordinal)
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        self.engine.set_video_rect(rect);
    }

    fn unload(&mut self) {
        self.engine.unload();
    }

    fn queue_next(&mut self, next: Option<LoadRequest>) -> bool {
        self.engine.queue_next(next)
    }

    fn set_audio_delay(&mut self, ms: i32) -> bool {
        self.engine.set_audio_delay(ms)
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        self.engine.events()
    }

    fn position_ms(&self) -> u64 {
        self.engine.position_ms()
    }

    fn reported_ms(&self) -> Option<u64> {
        self.engine.reported_ms()
    }

    fn stats(&self) -> EngineStats {
        self.engine.stats()
    }

    fn has_video(&self) -> Option<bool> {
        self.engine.has_video()
    }

    fn network_bps(&self) -> Option<u64> {
        self.engine.network_bps()
    }
}
