//! One immediate context on the message thread. Rebuild the whole device
//! graph on Present failure, including independent renderer resources.
use crate::win::Handle;
use windows::{
    Win32::{
        Foundation::{E_POINTER, HMODULE, HWND},
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Error, Interface, Result},
};

pub fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| Error::from_hresult(E_POINTER))
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    factory: IDXGIFactory2,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        // SAFETY: Valid interface IDs. Enumeration gives us an owned reference.
        let preferred: Result<IDXGIAdapter> = unsafe {
            CreateDXGIFactory1::<IDXGIFactory6>()
                .and_then(|f| f.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER))
        };
        match preferred.and_then(|a| Self::create(Some(&a), D3D_DRIVER_TYPE_UNKNOWN)) {
            Ok(gpu) => return Ok(gpu),
            Err(e) => crate::log!("minimum-power adapter unavailable, trying default: {e}"),
        }
        match Self::create(None, D3D_DRIVER_TYPE_HARDWARE) {
            Ok(gpu) => Ok(gpu),
            Err(e) => {
                crate::log!("default hardware unavailable, using WARP: {e}");
                Self::create(None, D3D_DRIVER_TYPE_WARP)
            }
        }
    }

    fn create(adapter: Option<&IDXGIAdapter>, driver: D3D_DRIVER_TYPE) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: Adapter is supplied only for UNKNOWN. All output slots
        // are local. Our shaders are model 5.0, which level 11.0 brings.
        unsafe {
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = required(device)?;
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            let factory = adapter.GetParent()?;
            if let Ok(desc) = adapter.GetDesc() {
                crate::log!("D3D11 {}", String::from_utf16_lossy(&desc.Description).trim_end_matches('\0'));
            }
            Ok(Self { device, context: required(context)?, factory })
        }
    }

    pub fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let mut view = None;
        // SAFETY: Bound render texture on this device, default view, valid output.
        unsafe {
            self.device.CreateRenderTargetView(texture, None, Some(&mut view))?;
        }
        required(view)
    }

    pub fn surface(&self, hwnd: HWND, width: u32, height: u32) -> Result<Surface> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Scaling: DXGI_SCALING_STRETCH,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };
        // SAFETY: hwnd is our live window, the factory owns the device's
        // adapter. The wait handle is obtained once and closed once by Handle.
        unsafe {
            let chain: IDXGISwapChain3 =
                self.factory.CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)?.cast()?;
            self.factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            chain.SetMaximumFrameLatency(1)?;
            let wait = Handle::new(chain.GetFrameLatencyWaitableObject())?;
            // SDR sRGB/Rec.709, including on advanced-colour desktops. This
            // is also the default for an 8-bit UNORM swap chain.
            if let Err(e) = chain.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709) {
                crate::log!("using default SDR color space: {e}");
            }
            let target = self.view(&chain.GetBuffer(0)?)?;
            Ok(Surface { target, wait, chain })
        }
    }

    pub fn check(&self) -> Result<()> {
        // A removed adapter may stop signalling frame-latency events,
        // preventing the next Present from reporting the error.
        // SAFETY: Live COM reference on its owning thread.
        unsafe { self.device.GetDeviceRemovedReason() }
    }

    pub fn flush(&self) {
        // SAFETY: Called on the sole context thread after dropping old views.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

pub struct Surface {
    pub target: ID3D11RenderTargetView,
    pub wait: Handle,
    chain: IDXGISwapChain3,
}

impl Surface {
    pub fn overlay(&self, scale: f32) -> Result<crosswave_ui::Overlay> {
        // SAFETY: Buffer zero is the current drawable surface of our never-resized flip chain.
        let surface: IDXGISurface = unsafe { self.chain.GetBuffer(0)? };
        crosswave_ui::Overlay::new(&surface, scale)
    }

    pub fn present(&self) -> Result<()> {
        // SAFETY: On the owning UI thread, following a latency-object wait.
        unsafe { self.chain.Present(1, DXGI_PRESENT(0)).ok() }
    }

    /// How many refreshes of the display and how many of our images it has shown so far.
    pub fn seen(&self) -> Option<(u32, u32)> {
        let mut seen = DXGI_FRAME_STATISTICS::default();
        // SAFETY: A live chain and a valid output. It fails for a while after a change of the display.
        unsafe { self.chain.GetFrameStatistics(&mut seen) }.ok()?;
        Some((seen.PresentRefreshCount, seen.PresentCount))
    }
}
