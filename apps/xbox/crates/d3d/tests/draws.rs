//! Frames drawn by Direct3D on a surface nobody sees, read back: with Windows' software renderer,
//! so they run on a computer without a GPU too.

use std::rc::Rc;
use std::sync::Arc;

use pley_base::{Cmd, Color, DisplayList, Fetch, FetchError, Rect, RgbaImage, Waker};
use pley_d3d::{D3dGpu, Driver, Screen};
use pley_gfx::{ImageCache, ImageCacheConfig, NoGlyphs, Renderer};

const SIZE: (u32, u32) = (320, 180);

struct Nothing;

impl Fetch for Nothing {
    fn fetch(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Err(FetchError::Missing)
    }
}

struct Rig {
    screen: Rc<Screen>,
    renderer: Renderer,
    images: ImageCache,
}

impl Rig {
    fn new() -> Rig {
        let screen = Screen::offscreen(Driver::Software, SIZE).expect("Windows' software renderer");
        let gpu = D3dGpu::new(screen.clone()).expect("the shaders load");
        let renderer = Renderer::new(Box::new(gpu), Arc::new(NoGlyphs), SIZE, 1.0).expect("a renderer");
        let images = ImageCache::new(Arc::new(Nothing), Waker::noop(), ImageCacheConfig::default());
        Rig { screen, renderer, images }
    }

    fn draw(&mut self, list: &DisplayList) -> RgbaImage {
        self.renderer.render(list, &mut self.images);
        self.screen.read().expect("the frame reads back")
    }
}

fn at(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * image.width + x) * 4) as usize;
    image.pixels[i..i + 4].try_into().unwrap()
}

/// Colors a rounding apart are the same.
fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

const RED: Color = Color { r: 255, g: 0, b: 0, a: 255 };
const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
const CLEAR: Color = Color { r: 0, g: 0, b: 0, a: 0 };

/// A picture whose left half is green and right half blue.
fn halves() -> Arc<RgbaImage> {
    let mut image = RgbaImage::new(8, 8);
    for (i, p) in image.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *p = if i % 8 < 4 { [0, 255, 0, 255] } else { [0, 0, 255, 255] };
    }
    Arc::new(image)
}

#[test]
fn fills_land_on_their_pixels_and_blend_by_coverage() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(BLACK);
    list.push(Cmd::Fill { rect: Rect::new(10.0, 20.0, 30.0, 40.0), color: RED, radius: 0.0 });
    let half = Color { a: 128, ..RED };
    list.push(Cmd::Fill { rect: Rect::new(100.0, 20.0, 30.0, 40.0), color: half, radius: 0.0 });
    let frame = rig.draw(&list);
    assert_eq!(at(&frame, 10, 20), [255, 0, 0, 255]);
    assert_eq!(at(&frame, 39, 59), [255, 0, 0, 255]);
    assert_eq!(at(&frame, 9, 20), [0, 0, 0, 255]);
    assert_eq!(at(&frame, 40, 59), [0, 0, 0, 255]);
    assert_eq!(at(&frame, 39, 60), [0, 0, 0, 255]);
    assert!(near(at(&frame, 110, 30), [128, 0, 0, 255]), "{:?}", at(&frame, 110, 30));
}

#[test]
fn over_the_video_alpha_is_the_interfaces_own() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(CLEAR);
    let frame = rig.draw(&list);
    assert!(!rig.screen.shows(), "a frame with nothing in it");
    assert_eq!(at(&frame, 5, 5), [0, 0, 0, 0]);
    list.push(Cmd::Fill { rect: Rect::new(0.0, 0.0, 320.0, 90.0), color: Color { a: 128, ..RED }, radius: 0.0 });
    let frame = rig.draw(&list);
    assert!(rig.screen.shows());
    assert!(near(at(&frame, 5, 5), [255, 0, 0, 128]), "{:?}", at(&frame, 5, 5));
    assert_eq!(at(&frame, 5, 95), [0, 0, 0, 0]);
    // A hole for the video in an opaque page.
    let mut list = DisplayList::new(BLACK);
    list.push(Cmd::Punch { rect: Rect::new(40.0, 40.0, 80.0, 60.0) });
    list.push(Cmd::Fill { rect: Rect::new(0.0, 0.0, 10.0, 10.0), color: RED, radius: 0.0 });
    let frame = rig.draw(&list);
    assert_eq!(at(&frame, 60, 60), [0, 0, 0, 0]);
    assert_eq!(at(&frame, 5, 5), [255, 0, 0, 255], "what follows a hole blends again");
    assert!(rig.screen.shows());
}

#[test]
fn a_page_faded_out_shows_nothing() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(CLEAR);
    list.push(Cmd::PushOpacity(0.0));
    list.push(Cmd::Fill { rect: Rect::new(0.0, 0.0, 320.0, 90.0), color: RED, radius: 0.0 });
    list.push(Cmd::PopOpacity);
    rig.draw(&list);
    assert!(!rig.screen.shows());
}

#[test]
fn pictures_are_the_right_way_up_and_round_their_corners() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(BLACK);
    let rect = Rect::new(20.0, 20.0, 80.0, 80.0);
    list.push(Cmd::Raw { rect, image: halves(), key: 1, radius: 0.0, opacity: 1.0 });
    let rounded = Rect::new(120.0, 20.0, 80.0, 80.0);
    list.push(Cmd::Raw { rect: rounded, image: halves(), key: 1, radius: 20.0, opacity: 0.5 });
    for _ in 0..2 {
        let frame = rig.draw(&list);
        assert_eq!(at(&frame, 21, 21), [0, 255, 0, 255]);
        assert_eq!(at(&frame, 98, 98), [0, 0, 255, 255]);
        assert_eq!(at(&frame, 121, 21), [0, 0, 0, 255], "outside the rounded corner");
        assert!(near(at(&frame, 190, 60), [0, 0, 128, 255]), "{:?}", at(&frame, 190, 60));
    }
}

#[test]
fn after_a_reset_of_the_gpu_the_next_frame_is_the_same() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(BLACK);
    list.push(Cmd::Fill { rect: Rect::new(10.0, 20.0, 30.0, 40.0), color: RED, radius: 8.0 });
    let rect = Rect::new(120.0, 20.0, 80.0, 80.0);
    list.push(Cmd::Raw { rect, image: halves(), key: 1, radius: 20.0, opacity: 1.0 });
    let before = rig.draw(&list);
    assert_eq!(at(&before, 140, 60), [0, 255, 0, 255]);

    rig.screen = Screen::offscreen(Driver::Software, SIZE).unwrap();
    let gpu = D3dGpu::new(rig.screen.clone()).unwrap();
    rig.renderer.remake(Box::new(gpu), &mut rig.images).unwrap();
    assert!(rig.draw(&list).pixels == before.pixels);
}

#[test]
fn the_surface_takes_more_quads_than_a_draw_call() {
    let mut rig = Rig::new();
    let mut list = DisplayList::new(BLACK);
    for i in 0..20_000u32 {
        let rect = Rect::new((i % 320) as f32, (i / 320) as f32, 1.0, 1.0);
        list.push(Cmd::Fill { rect, color: RED, radius: 0.0 });
    }
    let stats = rig.renderer.render(&list, &mut rig.images);
    assert_eq!((stats.quads, stats.draw_calls), (20_000, 2));
    let frame = rig.screen.read().unwrap();
    assert_eq!(at(&frame, 0, 0), [255, 0, 0, 255]);
    assert_eq!(at(&frame, 19_999 % 320, 19_999 / 320), [255, 0, 0, 255]);
    assert_eq!(at(&frame, 0, 100), [0, 0, 0, 255]);
}
