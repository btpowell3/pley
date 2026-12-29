//! LG's pipeline with what this player adds to it: a decoder that takes both layers, and the
//! sound's own way to a receiver.

use super::catch;
use super::earc::Receiver;
use super::gst::{Gst, Ref};
use super::layers::TwoLayers;
use super::payload::{self, Film, ns};
use super::player::{Listener, Pipeline, Plan, Unit};
use super::read::Stream;
use super::sys::{Fed, Starfish};

/// A pipeline of LG's, open.
pub struct LgPipeline {
    // Dropped in this order: what hangs on the pipeline goes before it.
    receiver: Option<Receiver>,
    layers: Option<TwoLayers>,
    made: Option<Ref>,
    starfish: Starfish,
    plan: Plan,
}

/// Opens a pipeline for `plan`, for the app `app_id`; `said` hears what it says.
pub fn open(app_id: &str, plan: &Plan, said: Listener) -> Result<Box<dyn Pipeline>, String> {
    let adds = plan.own.fel || plan.own.truehd;
    let mut starfish = Starfish::new()?;
    if adds {
        // Now, not once the pipeline runs: opening libraries takes a while.
        Gst::get()?;
        catch::start();
    }
    let film = Film {
        app_id,
        window: plan.window.as_deref(),
        video: &plan.video,
        sound: plan.sound.as_ref().filter(|_| !plan.own.truehd),
        dolby_vision: plan.video.dovi.is_some(),
        start: plan.start,
    };
    let payload = payload::load(&film).ok_or("a picture or a sound LG's pipeline doesn't take")?;
    if !starfish.load(&payload, said) {
        catch::stop();
        return Err("LG's pipeline didn't open".into());
    }
    Ok(Box::new(LgPipeline { receiver: None, layers: None, made: None, starfish, plan: plan.clone() }))
}

impl Pipeline for LgPipeline {
    fn loaded(&mut self) -> Result<(), String> {
        let own = self.plan.own;
        if !own.fel && !own.truehd {
            return Ok(());
        }
        let made = catch::take()?;
        let gst = Gst::get()?;
        if own.fel {
            let size = (self.plan.video.width, self.plan.video.height);
            self.layers = Some(TwoLayers::new(gst, &made, size)?);
        }
        if own.truehd {
            self.receiver = Some(Receiver::new(gst, &made).map_err(|e| format!("audio output: {e}"))?);
        }
        self.made = Some(made);
        Ok(())
    }

    fn feed(&mut self, stream: Stream, unit: &Unit) -> Fed {
        match (stream, &mut self.receiver) {
            (Stream::Audio, Some(receiver)) => receiver.feed(unit),
            _ => self.starfish.feed(stream as u8 + 1, ns(unit.pts), &unit.data),
        }
    }

    fn ready(&self) -> bool {
        self.receiver.as_ref().is_none_or(Receiver::ready)
    }

    fn play(&mut self) {
        self.starfish.play();
    }

    fn pause(&mut self) {
        self.starfish.pause();
        if let Some(receiver) = &mut self.receiver {
            receiver.pause();
        }
    }

    fn seek(&mut self, to: pley_demux::Ticks) -> bool {
        if let Some(receiver) = &mut self.receiver {
            receiver.jump();
        }
        self.starfish.seek(ns(to) / 1_000_000)
    }

    fn end(&mut self) {
        self.starfish.end();
    }

    fn end_sound(&mut self) {
        if let Some(receiver) = &mut self.receiver {
            receiver.end();
        }
    }

    fn tend(&mut self) -> Result<(), String> {
        self.receiver.as_mut().map_or(Ok(()), Receiver::tend)
    }
}

impl Drop for LgPipeline {
    fn drop(&mut self) {
        catch::stop();
    }
}
