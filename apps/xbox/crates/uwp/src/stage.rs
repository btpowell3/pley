//! What Windows composes on the screen: black, the video's picture, then the interface over it.

use std::cell::Cell;

use pley_base::{CANVAS, Rect};
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionStretch, CompositionTarget, Compositor, ContainerVisual, ICompositionSurface, SpriteVisual,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain2;
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::core::{Interface, Result};
use windows_numerics::{Vector2, Vector3};

/// The whole of what holds a visual.
const ALL: Vector2 = Vector2 { X: 1.0, Y: 1.0 };

/// The screen's layers. The thread of the window uses it.
pub struct Stage {
    /// Holds the tree on the window; gone, nothing shows.
    _target: CompositionTarget,
    picture: Picture,
    interface: SpriteVisual,
    interface_shows: Cell<bool>,
}

impl Stage {
    /// The layers of this thread's window, the interface's drawn by `chain`.
    pub fn new(chain: &IDXGISwapChain2) -> Result<Stage> {
        let compositor = Compositor::new()?;
        let root: ContainerVisual = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(ALL)?;
        let back = compositor.CreateSpriteVisual()?;
        back.SetRelativeSizeAdjustment(ALL)?;
        back.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 255, R: 0, G: 0, B: 0 })?)?;
        back.SetIsVisible(false)?;
        let video = compositor.CreateSpriteVisual()?;
        video.SetRelativeSizeAdjustment(ALL)?;
        video.SetIsVisible(false)?;
        let interface = compositor.CreateSpriteVisual()?;
        interface.SetRelativeSizeAdjustment(ALL)?;
        let layers = root.Children()?;
        layers.InsertAtTop(&back)?;
        layers.InsertAtTop(&video)?;
        layers.InsertAtTop(&interface)?;
        let target = compositor.CreateTargetForCurrentView()?;
        target.SetRoot(&root)?;
        let picture = Picture { compositor, back, video };
        let stage = Stage { _target: target, picture, interface, interface_shows: Cell::new(true) };
        stage.draw_interface(chain)?;
        Ok(stage)
    }

    /// Has `chain` draw the interface's layer from now on.
    pub fn draw_interface(&self, chain: &IDXGISwapChain2) -> Result<()> {
        let compositor = &self.picture.compositor;
        // SAFETY: a swap chain made for composition.
        let surface = unsafe { compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(chain)? };
        self.interface.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&surface)?)
    }

    /// The video's layer, for the player.
    pub fn picture(&self) -> Picture {
        self.picture.clone()
    }

    /// Whether the interface has anything to show. Without it, a video playing alone is the only
    /// layer, and the console can send it to the display without composing.
    pub fn show_interface(&self, on: bool) -> Result<()> {
        if self.interface_shows.replace(on) != on {
            self.interface.SetIsVisible(on)?;
        }
        Ok(())
    }

    pub fn interface_shown(&self) -> bool {
        self.interface_shows.get()
    }
}

/// The video's layer, and the black around it. Any thread may use it: the composition's objects
/// take calls from all.
#[derive(Clone)]
pub struct Picture {
    compositor: Compositor,
    back: SpriteVisual,
    video: SpriteVisual,
}

impl Picture {
    /// A layer on no window, for a player that isn't seen.
    #[doc(hidden)]
    pub fn unseen(compositor: Compositor) -> Result<Picture> {
        let (back, video) = (compositor.CreateSpriteVisual()?, compositor.CreateSpriteVisual()?);
        Ok(Picture { compositor, back, video })
    }

    #[doc(hidden)]
    pub fn layer(&self) -> &SpriteVisual {
        &self.video
    }

    pub fn compositor(&self) -> &Compositor {
        &self.compositor
    }

    /// Puts what `surface` shows on the layer, over all of it.
    pub fn draw(&self, surface: &ICompositionSurface) -> Result<()> {
        let brush = self.compositor.CreateSurfaceBrushWithSurface(surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        self.video.SetBrush(&brush)
    }

    /// Shows or hides the video and the black around it.
    pub fn show(&self, on: bool) -> Result<()> {
        self.back.SetIsVisible(on)?;
        self.video.SetIsVisible(on)
    }

    /// Puts the video at `rect`, in dp of the 960×540 canvas.
    pub fn place(&self, rect: Rect) -> Result<()> {
        self.video.SetRelativeOffsetAdjustment(Vector3 { X: rect.x / CANVAS.w, Y: rect.y / CANVAS.h, Z: 0.0 })?;
        self.video.SetRelativeSizeAdjustment(Vector2 { X: rect.w / CANVAS.w, Y: rect.h / CANVAS.h })
    }
}
