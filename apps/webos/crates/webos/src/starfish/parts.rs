//! What this TV's firmware has of what the app's own player needs. Its files are only read:
//! opening LG's plugins runs them.

use std::path::Path;

/// The parts of the app's own player this firmware can serve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The decoder takes Dolby Vision's two layers.
    pub two_layers: bool,
    /// Sound goes to a receiver over eARC as the app gives it.
    pub truehd: bool,
}

/// LG's player, which makes its pipeline by a function it takes from the program first.
const PLAYER: &str = "usr/lib/libplayerAPIs.so.1";
const PIPELINE: (&str, &[u8]) = ("usr/lib/libpf-1.0.so.1", b"gst_pipeline_new");
const DECODER: (&str, &[u8]) = ("usr/lib/gstreamer-1.0/libgstlxvideodec.so", b"shvc-layer");
const SINK: (&str, &[u8]) = ("usr/lib/gstreamer-1.0/libgstlgaudiosink.so", b"pcm-bypass");
/// The decoder's own firmware, and what names the newer of its two generations.
const VDEC: (&str, &[u8]) = ("lib/firmware/vdec.bin", b"vx_codec");
/// The audio driver, and its list of what runs in it.
const AUDIO: &str = "dev/lg/audio_uimc";
const INSTANCES: &str = "proc/aaudio/instances";

/// Far more than any of these files.
const MOST: u64 = 64 << 20;

impl Parts {
    /// What the firmware under `root` has. `webos` is its version, `model` the set's name.
    pub fn of(root: &Path, webos: u32, model: &str) -> Parts {
        // webOS 23 is the first whose pipeline was seen to work so.
        if webos < 23 || !root.join(PLAYER).exists() || !holds(root, PIPELINE) {
            return Parts::default();
        }
        Parts {
            two_layers: webos >= 25 && holds(root, DECODER) && new_decoder(root, webos, model),
            truehd: writable(&root.join(AUDIO)) && root.join(INSTANCES).is_dir() && holds(root, SINK),
        }
    }
}

/// Whether the video decoder is of the generation the two layers are made for: every set's on
/// webOS 26, and the G4's and the G5's on webOS 25 already.
fn new_decoder(root: &Path, webos: u32, model: &str) -> bool {
    if root.join(VDEC.0).exists()
        && let Some(found) = find(&root.join(VDEC.0), VDEC.1)
    {
        return found;
    }
    webos >= 26 || ["G4", "G5"].iter().any(|series| model.to_ascii_uppercase().contains(series))
}

fn holds(root: &Path, (file, text): (&str, &[u8])) -> bool {
    find(&root.join(file), text).unwrap_or(false)
}

/// Whether `file` holds `text`; none when it can't be read.
fn find(file: &Path, text: &[u8]) -> Option<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(file).ok()?.take(MOST);
    let mut held = Vec::new();
    let mut read = vec![0; 256 << 10];
    loop {
        let count = file.read(&mut read).ok()?;
        if count == 0 {
            return Some(false);
        }
        held.extend_from_slice(&read[..count]);
        if memchr::memmem::find(&held, text).is_some() {
            return Some(true);
        }
        // What may be the beginning of it.
        held.drain(..held.len().saturating_sub(text.len()));
    }
}

/// Whether the app may write to `file`, asked without opening it.
#[cfg(unix)]
fn writable(file: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(file) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return false };
    // SAFETY: a path that lasts for the call.
    unsafe { libc::access(file.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn writable(file: &Path) -> bool {
    file.metadata().is_ok_and(|m| !m.permissions().readonly())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn tv(name: &str) -> PathBuf {
        let root = pley_core::device::scratch_dir(name);
        for (file, text) in [(PLAYER, &b"player"[..]), PIPELINE, DECODER, SINK, (AUDIO, b"")] {
            let at = root.join(file);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            // Over the edge of what is read at once.
            let mut held = vec![0; (256 << 10) - 5];
            held.extend_from_slice(text);
            fs::write(at, held).unwrap();
        }
        fs::create_dir_all(root.join(INSTANCES)).unwrap();
        root
    }

    #[test]
    fn a_new_oled_has_both_and_an_older_release_or_chip_less() {
        let root = tv("own-parts");
        let of = |webos, model| Parts::of(&root, webos, model);
        assert_eq!(of(26, "OLED77G6PUA"), Parts { two_layers: true, truehd: true });
        assert_eq!(of(25, "OLED65G4PUA"), Parts { two_layers: true, truehd: true });
        // Its decoder takes the two layers in another form.
        assert_eq!(of(25, "OLED65C3PUA"), Parts { two_layers: false, truehd: true });
        assert_eq!(of(24, "OLED65G4PUA"), Parts { two_layers: false, truehd: true });
        assert_eq!(of(22, "OLED65G2PUA"), Parts::default());
        // What the decoder's firmware says goes before the model's name.
        fs::create_dir_all(root.join("lib/firmware")).unwrap();
        fs::write(root.join(VDEC.0), b"..vx_codec..").unwrap();
        assert!(of(25, "OLED65C3PUA").two_layers);
        fs::write(root.join(VDEC.0), b"..").unwrap();
        assert!(!of(25, "OLED65G4PUA").two_layers);
    }

    #[test]
    fn a_set_with_another_makers_chip_has_neither() {
        let root = tv("own-parts-none");
        fs::write(root.join(DECODER.0), b"nothing of it").unwrap();
        fs::remove_file(root.join(AUDIO)).unwrap();
        assert_eq!(Parts::of(&root, 26, "43QNED80"), Parts::default());
        assert_eq!(Parts::of(&root.join("none"), 26, "OLED77G6PUA"), Parts::default());
    }
}
