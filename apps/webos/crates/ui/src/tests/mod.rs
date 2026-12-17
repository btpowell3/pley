//! Behavior tests through the public API, frame by frame with the headless harness.

mod animation;
mod drawing;
mod keys;
mod moves;
mod pointer;

use pley_base::{Key, Rect};

use crate::testing::{Harness, Step};
use crate::{Group, Id, Ui};

/// A poster tile in a row whose tiles start at `y`: 108 × 162 from the gutter, 14 apart.
fn tile(slot: usize, y: f32) -> Rect {
    Rect::new(96.0 + slot as f32 * 122.0, y, 108.0, 162.0)
}

/// A row group named `name` whose tiles are keyed by `keys`, in slots from the gutter.
fn row(ui: &mut Ui, name: &str, y: f32, keys: impl IntoIterator<Item = usize>, group: Group) {
    let id = ui.id(name);
    ui.group(id, group, |ui| {
        for (slot, key) in keys.into_iter().enumerate() {
            let t = ui.id(key);
            ui.focusable(t, tile(slot, y));
        }
    });
}

/// The id of tile `key` in the row `name` drawn at the top level.
fn t(name: &str, key: usize) -> Id {
    Id::new(name).with(key)
}

fn press(h: &mut Harness, key: Key, draw: &mut dyn FnMut(&mut Ui)) -> Option<Id> {
    h.step(Step::Press(key), draw).focused
}

#[test]
fn audio_guidance_pauses_between_parts_as_their_language_ends_a_sentence() {
    let cases: [(&[&str], &str); 5] = [
        // Chinese and Japanese end with 。 and no space; one that has its stop keeps it.
        (
            &["ドライブがありません", "USBドライブを接続してください。"],
            "ドライブがありません。USBドライブを接続してください。",
        ),
        (&["読み込めません。", "もう一度お試しください。"], "読み込めません。もう一度お試しください。"),
        (&["没有驱动器！", "请插入 USB 驱动器。"], "没有驱动器！请插入 USB 驱动器。"),
        // Korean, written with spaces, pauses with a dot, as English does.
        (&["드라이브가 없습니다", "USB 드라이브를 연결하세요."], "드라이브가 없습니다. USB 드라이브를 연결하세요."),
        (&["No drive", "Plug in a USB drive.", "Done!", "Next"], "No drive. Plug in a USB drive. Done! Next"),
    ];
    for (parts, heard) in cases {
        let mut h = Harness::new();
        h.state.set_speaking(true);
        h.idle(&mut |ui: &mut Ui| {
            for part in parts {
                ui.announce(*part);
            }
        });
        assert_eq!(h.state.take_speech().as_deref(), Some(heard));
    }
}
