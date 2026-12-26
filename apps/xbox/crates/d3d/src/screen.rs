//! The device and the surface the interface is drawn on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use pley_base::RgbaImage;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISwapChain2,
};
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::{Interface, Result};

/// The longest a frame waits for the screen to take the last one: past it, something is wrong and
/// input matters more.
const LONGEST_WAIT_MS: u32 = 100;

/// What runs Direct3D.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    /// The console's GPU.
    Hardware,
    /// Windows' software renderer, for tests on a computer without a GPU.
    Software,
}

/// Where frames go.
enum Surface {
    /// The swap chain Windows composes over the video, and its handle to wait on for the time to
    /// draw the next frame.
    Chain { chain: IDXGISwapChain2, ready: HANDLE },
    /// A texture nobody sees, for tests.
    Texture(ID3D11Texture2D),
}

/// The device and the interface's surface, shared by the window, which presents it, and
/// [`crate::D3dGpu`], which draws on it. One thread uses it.
pub struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    surface: Surface,
    size: Cell<(u32, u32)>,
    target: RefCell<Option<ID3D11RenderTargetView>>,
    shows: Cell<bool>,
}

impl Screen {
    /// A surface of `size` pixels composed over what is behind it.
    pub fn new(size: (u32, u32)) -> Result<Rc<Screen>> {
        let (device, context) = device(Driver::Hardware)?;
        // SAFETY: Direct3D calls on objects made here, with descriptions that outlive the calls.
        let surface = unsafe {
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: CHAIN_FLAGS.0 as u32,
                ..Default::default()
            };
            let chain: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&device, &desc, None)?.cast()?;
            // One frame at a time: a press shows in the very next frame, not behind queued ones.
            chain.SetMaximumFrameLatency(1)?;
            let ready = chain.GetFrameLatencyWaitableObject();
            Surface::Chain { chain, ready }
        };
        let screen = Screen::over(device, context, surface, size);
        // The handle starts out signaled once: taken here, each wait then answers one frame shown.
        screen.wait();
        Ok(Rc::new(screen))
    }

    /// A surface nobody sees, for tests: [`Screen::read`] says what was drawn.
    pub fn offscreen(driver: Driver, size: (u32, u32)) -> Result<Rc<Screen>> {
        let (device, context) = device(driver)?;
        let texture = target_texture(&device, size)?;
        Ok(Rc::new(Screen::over(device, context, Surface::Texture(texture), size)))
    }

    fn over(device: ID3D11Device, context: ID3D11DeviceContext, surface: Surface, size: (u32, u32)) -> Screen {
        Screen { device, context, surface, size: Cell::new(size), target: RefCell::new(None), shows: Cell::new(true) }
    }

    pub(crate) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub(crate) fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// The swap chain, for the window to compose; none for a surface nobody sees.
    pub fn chain(&self) -> Option<&IDXGISwapChain2> {
        match &self.surface {
            Surface::Chain { chain, .. } => Some(chain),
            Surface::Texture(_) => None,
        }
    }

    /// The surface's size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size.get()
    }

    /// Whether the frame drawn last has anything in it: a frame without anything, as while a video
    /// plays alone, needn't be composed at all.
    pub fn shows(&self) -> bool {
        self.shows.get()
    }

    pub(crate) fn set_shows(&self, shows: bool) {
        self.shows.set(shows);
    }

    /// Gives the surface `size` pixels.
    pub(crate) fn resize(&self, size: (u32, u32)) -> Result<()> {
        if self.size.get() == size {
            return Ok(());
        }
        self.target.replace(None);
        match &self.surface {
            Surface::Chain { chain, .. } => {
                // SAFETY: nothing holds the old buffers: the target is gone, and what the context
                // still has bound is let go of.
                unsafe {
                    self.context.ClearState();
                    self.context.Flush();
                    chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, CHAIN_FLAGS)?;
                }
            }
            Surface::Texture(_) => return Ok(()),
        }
        self.size.set(size);
        Ok(())
    }

    /// The view the frame is drawn through, made once for the buffers a swap chain takes turns
    /// with.
    pub(crate) fn target(&self) -> Result<ID3D11RenderTargetView> {
        if let Some(view) = &*self.target.borrow() {
            return Ok(view.clone());
        }
        let texture = self.texture()?;
        let mut view = None;
        // SAFETY: a texture made to be drawn on.
        unsafe { self.device.CreateRenderTargetView(&texture, None, Some(&mut view))? };
        let view = view.expect("a view when the call succeeds");
        self.target.replace(Some(view.clone()));
        Ok(view)
    }

    fn texture(&self) -> Result<ID3D11Texture2D> {
        match &self.surface {
            // SAFETY: buffer 0 is always the one drawn next.
            Surface::Chain { chain, .. } => unsafe { chain.GetBuffer(0) },
            Surface::Texture(texture) => Ok(texture.clone()),
        }
    }

    /// Waits until the screen has taken the last frame, so the next is drawn from the newest input.
    pub fn wait(&self) {
        if let Surface::Chain { ready, .. } = &self.surface {
            // SAFETY: the swap chain's own handle, open as long as the screen is.
            unsafe { WaitForSingleObjectEx(*ready, LONGEST_WAIT_MS, false) };
        }
    }

    /// Shows the frame just drawn at the screen's next refresh.
    pub fn present(&self) -> Result<()> {
        if let Surface::Chain { chain, .. } = &self.surface {
            // SAFETY: the swap chain made here.
            unsafe { chain.Present(1, DXGI_PRESENT(0)).ok()? };
        }
        Ok(())
    }

    /// Lets go of memory the driver keeps for speed, before the console suspends the app, as it
    /// asks apps to.
    pub fn trim(&self) {
        if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
            // SAFETY: no work is being recorded: the app's one drawing thread calls this.
            unsafe {
                self.context.ClearState();
                dxgi.Trim();
            }
        }
    }

    /// The frame just drawn, top row first, with straight alpha: read before [`Screen::present`].
    pub fn read(&self) -> Result<RgbaImage> {
        let (width, height) = self.size();
        let mut image = RgbaImage::new(width, height);
        // SAFETY: a copy of the frame into a texture of the same size made to be read, whose rows
        // are read within the pitch Direct3D gives.
        unsafe {
            let frame = self.texture()?;
            let desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..target_desc((width, height))
            };
            let mut copy = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.expect("a texture when the call succeeds");
            self.context.CopyResource(&copy, &frame);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let row = width as usize * 4;
            for y in 0..height as usize {
                let from = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                let from = std::slice::from_raw_parts(from, row);
                straighten(from, &mut image.pixels[y * row..(y + 1) * row]);
            }
            self.context.Unmap(&copy, 0);
        }
        Ok(image)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let Surface::Chain { ready, .. } = &self.surface {
            // SAFETY: the handle was given to this process to close, once.
            let _ = unsafe { CloseHandle(*ready) };
        }
    }
}

const CHAIN_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

fn device(driver: Driver) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let kind = match driver {
        Driver::Hardware => D3D_DRIVER_TYPE_HARDWARE,
        Driver::Software => D3D_DRIVER_TYPE_WARP,
    };
    // The best the console gives apps: 11.0 on Series X and S, 10.1 on Xbox One.
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let (mut device, mut context) = (None, None);
    // SAFETY: out-pointers to live options.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((device.expect("a device when the call succeeds"), context.expect("a context when the call succeeds")))
}

fn target_desc(size: (u32, u32)) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

fn target_texture(device: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: a description that outlives the call.
    unsafe { device.CreateTexture2D(&target_desc(size), None, Some(&mut texture))? };
    Ok(texture.expect("a texture when the call succeeds"))
}

/// A row of premultiplied BGRA as straight RGBA.
fn straighten(from: &[u8], to: &mut [u8]) {
    for (d, s) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
        let [b, g, r, a] = *s;
        let un = |c: u8| match a {
            0 | 255 => c,
            _ => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        *d = [un(r), un(g), un(b), a];
    }
}
