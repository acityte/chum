//! The see-through picture over the desktop, drawn on the graphics card.
//!
//! Everything here is created when the game opens and dropped when it hides,
//! so a hidden Chum holds no graphics memory.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1CreateDevice,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain2,
};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::{Interface, Result, w};
use windows_numerics::Matrix3x2;

use crate::sprite::Sprite;
use crate::swim::Swim;

/// Where the mouth is in the shark drawing, as a share of its width and height.
const MOUTH: [f32; 2] = [0.92, 0.55];
/// How far the tail sways, in pixels of the drawing.
const SWAY: f32 = 3.0;

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};

pub struct Stage {
    // Fields drop from top to bottom: drawing objects first, the device last.
    context: ID2D1DeviceContext,
    shark: ID2D1Bitmap1,
    shark_size: [f32; 2],
    brush: ID2D1SolidColorBrush,
    text: IDWriteTextFormat,
    ready: FrameReady,
    chain: IDXGISwapChain2,
    _visual: IDCompositionVisual,
    _target: IDCompositionTarget,
    _composition: IDCompositionDevice,
    size: [f32; 2],
    /// Screen pixels per pixel of the drawing.
    pub scale: f32,
}

/// Signals when Windows is ready for the next frame.
struct FrameReady(HANDLE);

impl Drop for FrameReady {
    fn drop(&mut self) {
        // SAFETY: the handle came from the swap chain and is closed once, here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Stage {
    pub fn new(window: HWND, monitor: HMONITOR, width: u32, height: u32) -> Result<Self> {
        // SAFETY: plain COM calls with valid arguments; every result is checked.
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let device = create_device(adapter_of(&factory, monitor).as_ref())?;
            let dxgi: IDXGIDevice = device.cast()?;

            let chain: IDXGISwapChain2 = factory
                .CreateSwapChainForComposition(
                    &device,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: width,
                        Height: height,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                        Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                        ..Default::default()
                    },
                    None,
                )?
                .cast()?;
            // One frame in the queue at most, so the shark stays close to the mouse.
            chain.SetMaximumFrameLatency(1)?;
            let ready = FrameReady(chain.GetFrameLatencyWaitableObject());

            let context = D2D1CreateDevice(&dxgi, None)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let buffer: IDXGISurface = chain.GetBuffer(0)?;
            let screen = context.CreateBitmapFromDxgiSurface(
                &buffer,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: FORMAT,
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            context.SetTarget(&screen);

            let drawing = crate::sprite::shark();
            let shark = load(&context, &drawing)?;
            let brush = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let scale = (height as f32 / 288.0).round().max(2.0);
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let text = write.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                scale * 4.0,
                w!("en-us"),
            )?;
            text.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            text.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            Ok(Self {
                context,
                shark,
                shark_size: [drawing.width as f32, drawing.height as f32],
                brush,
                text,
                ready,
                chain,
                _visual: visual,
                _target: target,
                _composition: composition,
                size: [width as f32, height as f32],
                scale,
            })
        }
    }

    /// Waits until Windows wants the next frame. Returns false if it took too long,
    /// for example because the screen is off.
    pub fn wait(&self) -> bool {
        // SAFETY: the handle is open for as long as `self` lives.
        unsafe { WaitForSingleObject(self.ready.0, 100) == WAIT_OBJECT_0 }
    }

    /// Draws one frame and hands it to Windows. An error means the graphics card
    /// was reset or unplugged; the stage must be created again.
    pub fn draw(&self, swim: &Swim, hint: Option<(&str, f32)>) -> Result<()> {
        // SAFETY: the context and its bitmaps belong together and are alive.
        unsafe {
            self.context.BeginDraw();
            self.context.Clear(None);
            self.draw_shark(swim);
            if let Some((hint, opacity)) = hint {
                self.draw_hint(hint, opacity);
            }
            self.context.EndDraw(None, None)?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    unsafe fn draw_shark(&self, swim: &Swim) {
        let [width, height] = self.shark_size;
        // The drawing hangs on its mouth: that point sits on `swim.mouth`.
        let place = Matrix3x2::translation(-width * MOUTH[0], -height * MOUTH[1])
            * Matrix3x2 {
                m11: self.scale,
                m22: self.scale * swim.roll,
                ..Default::default()
            }
            * Matrix3x2::rotation(swim.angle)
            * Matrix3x2::translation(swim.mouth[0], swim.mouth[1]);
        unsafe {
            self.context.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.context.SetTransform(&place);
            // One strip per column. Moving the strips up and down bends the body.
            for column in 0..width as u32 {
                let x = column as f32;
                let y = swim.sway(x / width) * SWAY;
                self.context.DrawBitmap(
                    &self.shark,
                    Some(&D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + 1.0,
                        bottom: y + height,
                    }),
                    1.0,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    Some(&D2D_RECT_F {
                        left: x,
                        top: 0.0,
                        right: x + 1.0,
                        bottom: height,
                    }),
                    None,
                );
            }
            self.context.SetTransform(&Matrix3x2::identity());
        }
    }

    unsafe fn draw_hint(&self, hint: &str, opacity: f32) {
        let hint: Vec<u16> = hint.encode_utf16().collect();
        let unit = self.scale * 4.0;
        // Consolas letters are 0.55 of the font size wide.
        let half = hint.len() as f32 * unit * 0.275 + unit;
        let middle = self.size[0] / 2.0;
        let area = D2D_RECT_F {
            left: (middle - half).round(),
            top: unit * 2.0,
            right: (middle + half).round(),
            bottom: unit * 4.0,
        };
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                r: 0.075,
                g: 0.1,
                b: 0.18,
                a: 0.92 * opacity,
            });
            self.context.FillRectangle(&area, &self.brush);
            self.brush.SetColor(&D2D1_COLOR_F {
                r: 0.91,
                g: 0.94,
                b: 0.96,
                a: opacity,
            });
            self.context.DrawText(
                &hint,
                &self.text,
                &area,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

/// The graphics card this screen is plugged into. Drawing there avoids a copy
/// between cards on laptops that have two.
unsafe fn adapter_of(factory: &IDXGIFactory2, monitor: HMONITOR) -> Option<IDXGIAdapter1> {
    unsafe {
        (0..)
            .map_while(|index| factory.EnumAdapters1(index).ok())
            .find(|adapter| {
                (0..)
                    .map_while(|index| adapter.EnumOutputs(index).ok())
                    .any(|output| output.GetDesc().is_ok_and(|desc| desc.Monitor == monitor))
            })
    }
}

unsafe fn create_device(adapter: Option<&IDXGIAdapter1>) -> Result<ID3D11Device> {
    let adapter: Option<IDXGIAdapter> = adapter.map(Interface::cast).transpose()?;
    // Windows wants "unknown" when the caller names the card.
    let kind = if adapter.is_some() {
        D3D_DRIVER_TYPE_UNKNOWN
    } else {
        D3D_DRIVER_TYPE_HARDWARE
    };
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            adapter.as_ref(),
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("Windows returned success"))
}

unsafe fn load(context: &ID2D1DeviceContext, sprite: &Sprite) -> Result<ID2D1Bitmap1> {
    unsafe {
        context.CreateBitmap(
            D2D_SIZE_U {
                width: sprite.width,
                height: sprite.height,
            },
            Some(sprite.pixels.as_ptr().cast()),
            sprite.width * 4,
            &D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: FORMAT,
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                ..Default::default()
            },
        )
    }
}
