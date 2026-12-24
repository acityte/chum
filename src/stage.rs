//! The see-through picture over the desktop, drawn on the graphics card.
//!
//! Everything here is created when the game opens and dropped when it hides,
//! so a hidden Chum holds no graphics memory.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_SPRITE_OPTIONS_NONE, D2D1CreateDevice,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1DeviceContext3, ID2D1SolidColorBrush, ID2D1SpriteBatch,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
    D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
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
use windows_numerics::{Matrix3x2, Vector2};

use crate::debris::Speck;
use crate::ocean::Picture;
use crate::pose::Pose;
use crate::sprite::Sheet;

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};

/// Colors behind text.
const PLATE: [f32; 3] = [0.075, 0.1, 0.18];
const WARNING: [f32; 3] = [0.62, 0.12, 0.17];
const PRACTICE: [f32; 3] = [0.05, 0.36, 0.36];
/// Colors of text.
const TEXT: [f32; 3] = [0.91, 0.94, 0.96];
const SOFT: [f32; 3] = [0.70, 0.80, 0.87];

/// Rises from a meal.
pub struct Pop<'a> {
    pub text: &'a str,
    pub at: [f32; 2],
    pub opacity: f32,
    /// For a big meal.
    pub big: bool,
}

/// The score card.
pub struct Card {
    pub title: &'static str,
    pub number: String,
    pub details: String,
    /// Right after a meal the number lights up, from 1 to 0.
    pub flash: f32,
    pub practice: bool,
}

/// Everything in one frame, from back to front.
pub struct Scene<'a> {
    pub fish: Vec<Pose>,
    pub specks: &'a [Speck],
    /// Text, the place of its middle, and whether it is a warning.
    pub labels: Vec<(&'a str, [f32; 2], bool)>,
    pub shark: Pose,
    /// Text at the top and how solid it is, from 0 to 1.
    pub hint: Option<(&'a str, f32)>,
    /// A warning at the top. It takes the place of the hint.
    pub warning: Option<&'a str>,
    pub card: Option<Card>,
    /// A number that rises from a meal, its place, and how solid it is.
    pub pop: Option<Pop<'a>>,
    /// How far the picture is moved, because something heavy hit.
    pub shake: [f32; 2],
}

pub struct Stage {
    // Fields drop from top to bottom: drawing objects first, the device last.
    context: ID2D1DeviceContext3,
    /// All drawings on one bitmap, and where each one is.
    drawings: ID2D1Bitmap1,
    sheet: Sheet,
    /// The ocean behind everything. Without it the desktop shows.
    ocean: Option<ID2D1Bitmap1>,
    /// The columns of everything that swims.
    strips: ID2D1SpriteBatch,
    brush: ID2D1SolidColorBrush,
    huge: Tags,
    big: Tags,
    small: Tags,
    ready: FrameReady,
    chain: IDXGISwapChain2,
    _visual: IDCompositionVisual,
    _target: IDCompositionTarget,
    _composition: IDCompositionDevice,
    device: ID3D11Device,
    pub size: [f32; 2],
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
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
                .cast::<ID2D1DeviceContext3>()?;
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
            // Sprite batches need this.
            context.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);

            let sheet = Sheet::new();
            let drawings = load(&context, sheet.width, sheet.height, &sheet.pixels)?;
            let strips = context.CreateSpriteBatch()?;
            let brush = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let scale = (height as f32 / 288.0).round().max(2.0);
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let huge = Tags::new(&write, scale * 9.0)?;
            let big = Tags::new(&write, scale * 4.0)?;
            let small = Tags::new(&write, scale * 3.0)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;

            Ok(Self {
                context,
                drawings,
                sheet,
                ocean: None,
                strips,
                brush,
                huge,
                big,
                small,
                ready,
                chain,
                _visual: visual,
                _target: target,
                _composition: composition,
                device,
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

    /// True when the graphics card was reset or unplugged. Windows may then stop asking
    /// for frames, so drawing alone would not notice.
    pub fn is_lost(&self) -> bool {
        // SAFETY: the device is alive for as long as `self` lives.
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }

    /// Takes over the latest picture of the ocean, or takes the ocean away.
    pub fn show_ocean(&mut self, ocean: Option<&Picture>) -> Result<()> {
        let Some(ocean) = ocean else {
            self.ocean = None;
            return Ok(());
        };
        // SAFETY: the picture has 4 bytes per dot and Windows copies it.
        unsafe {
            match &self.ocean {
                Some(bitmap) => {
                    bitmap.CopyFromMemory(None, ocean.pixels.as_ptr().cast(), ocean.width * 4)
                }
                None => {
                    let picture = load(&self.context, ocean.width, ocean.height, &ocean.pixels)?;
                    self.ocean = Some(picture);
                    Ok(())
                }
            }
        }
    }

    /// Draws one frame and hands it to Windows. An error means the graphics card
    /// was reset or unplugged; the stage must be created again.
    pub fn draw(&self, scene: &Scene) -> Result<()> {
        // SAFETY: the context and its bitmaps belong together and are alive.
        unsafe {
            self.context.BeginDraw();
            self.context.Clear(None);
            // It stays still when the picture shakes, or the desktop would show at its edge.
            if let Some(ocean) = &self.ocean {
                let size = ocean.GetSize();
                self.context.DrawBitmap(
                    ocean,
                    Some(&D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: size.width * self.scale,
                        bottom: size.height * self.scale,
                    }),
                    1.0,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                    None,
                );
            }
            // Whole pixels, so that the drawings stay sharp.
            let [x, y] = scene.shake.map(f32::round);
            self.context.SetTransform(&Matrix3x2::translation(x, y));
            let fish = self.lay_out(scene)?;
            self.draw_strips(0, fish.start);
            for (label, at, warning) in &scene.labels {
                let plate = if *warning { WARNING } else { PLATE };
                self.draw_tag(label, &self.small, *at, plate, 1.0)?;
            }
            // The shark swims in front of everything but what flies out of its mouth.
            self.draw_strips(fish.start, fish.end);
            for speck in scene.specks {
                self.draw_speck(speck);
            }
            self.context.SetTransform(&Matrix3x2::identity());
            if let Some(card) = &scene.card {
                self.draw_card(card)?;
            }
            if let Some(pop) = &scene.pop {
                let tags = if pop.big { &self.huge } else { &self.big };
                self.draw_tag(pop.text, tags, pop.at, PLATE, pop.opacity)?;
            }
            let top = [self.size[0] / 2.0, self.scale * 12.0];
            if let Some(warning) = scene.warning {
                self.draw_tag(warning, &self.big, top, WARNING, 1.0)?;
            } else if let Some((hint, opacity)) = scene.hint {
                self.draw_tag(hint, &self.big, top, PLATE, opacity)?;
            }
            self.context.EndDraw(None, None)?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Cuts every drawing into strips, one per column, and gives each strip its place.
    /// Moving the strips up and down bends the body. Returns the strips of the shark.
    unsafe fn lay_out(&self, scene: &Scene) -> Result<Range<u32>> {
        let mut from: Vec<D2D_RECT_U> = Vec::new();
        let mut to: Vec<D2D_RECT_F> = Vec::new();
        let mut turned: Vec<Matrix3x2> = Vec::new();
        let mut shark = 0;
        for pose in scene.fish.iter().chain([&scene.shark]) {
            shark = from.len() as u32;
            let [left, top, width, height] = self.sheet.place(pose.art);
            let size = [width as f32, height as f32];
            let matrix = pose.matrix(size, self.scale);
            for column in 0..width {
                let x = column as f32;
                let y = pose.bend(x, size[0]);
                let [above, below] = pose.bulge(x, size[0]);
                from.push(D2D_RECT_U {
                    left: left + column,
                    top,
                    right: left + column + 1,
                    bottom: top + height,
                });
                to.push(D2D_RECT_F {
                    left: x,
                    top: y - above * size[1],
                    right: x + 1.0,
                    bottom: y + (1.0 + below) * size[1],
                });
                turned.push(matrix);
            }
        }
        let count = from.len() as u32;
        // SAFETY: the three lists are equally long and Windows copies them.
        unsafe {
            self.strips.Clear();
            self.strips.AddSprites(
                count,
                to.as_ptr(),
                Some(from.as_ptr()),
                None,
                Some(turned.as_ptr()),
                size_of::<D2D_RECT_F>() as u32,
                size_of::<D2D_RECT_U>() as u32,
                0,
                size_of::<Matrix3x2>() as u32,
            )?;
        }
        Ok(shark..count)
    }

    unsafe fn draw_strips(&self, start: u32, end: u32) {
        if start == end {
            return;
        }
        unsafe {
            self.context.DrawSpriteBatch(
                &self.strips,
                start,
                end - start,
                &self.drawings,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                D2D1_SPRITE_OPTIONS_NONE,
            );
        }
    }

    unsafe fn draw_speck(&self, speck: &Speck) {
        let [r, g, b] = speck.color;
        let [left, top] = speck.at.map(f32::round);
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                r,
                g,
                b,
                a: speck.opacity(),
            });
            self.context.FillRectangle(
                &D2D_RECT_F {
                    left,
                    top,
                    right: left + speck.side,
                    bottom: top + speck.side,
                },
                &self.brush,
            );
        }
    }

    /// Text on a dark plate, with its middle at `at`.
    unsafe fn draw_tag(
        &self,
        text: &str,
        tags: &Tags,
        at: [f32; 2],
        [r, g, b]: [f32; 3],
        opacity: f32,
    ) -> Result<()> {
        let Tag { layout, size } = tags.get(text)?;
        unsafe {
            let left = (at[0] - size[0] / 2.0).round();
            let top = (at[1] - size[1] / 2.0).round();
            let [side, above] = [tags.font_size * 0.6, tags.font_size * 0.17];
            self.brush.SetColor(&D2D1_COLOR_F {
                r,
                g,
                b,
                a: 0.92 * opacity,
            });
            self.context.FillRectangle(
                &D2D_RECT_F {
                    left: (left - side).round(),
                    top: (top - above).round(),
                    right: (left + size[0] + side).round(),
                    bottom: (top + size[1] + above).round(),
                },
                &self.brush,
            );
            self.draw_text(&layout, [left, top], TEXT, opacity);
        }
        Ok(())
    }

    unsafe fn draw_text(
        &self,
        layout: &IDWriteTextLayout,
        [x, y]: [f32; 2],
        [r, g, b]: [f32; 3],
        a: f32,
    ) {
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a });
            self.context.DrawTextLayout(
                Vector2 { x, y },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    /// The score, in the lower left corner.
    unsafe fn draw_card(&self, card: &Card) -> Result<()> {
        let gold = |from: f32, to: f32| from + (to - from) * card.flash;
        let number = [gold(0.91, 1.0), gold(0.94, 0.80), gold(0.96, 0.30)];
        let lines = [
            (self.small.get(card.title)?, SOFT),
            (self.huge.get(&card.number)?, number),
            (self.small.get(&card.details)?, SOFT),
        ];
        let edge = self.scale * 3.0;
        let width = lines
            .iter()
            .map(|(tag, _)| tag.size[0])
            .fold(self.scale * 40.0, f32::max);
        let height: f32 = lines.iter().map(|(tag, _)| tag.size[1]).sum();
        let left = self.scale * 5.0;
        let mut top = (self.size[1] - self.scale * 5.0 - height - 2.0 * edge).round();
        unsafe {
            let [r, g, b] = if card.practice { PRACTICE } else { PLATE };
            self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a: 0.92 });
            self.context.FillRectangle(
                &D2D_RECT_F {
                    left,
                    top,
                    right: (left + width + 2.0 * edge).round(),
                    bottom: (top + height + 2.0 * edge).round(),
                },
                &self.brush,
            );
            top += edge;
            for (tag, color) in lines {
                self.draw_text(&tag.layout, [left + edge, top.round()], color, 1.0);
                top += tag.size[1];
            }
        }
        Ok(())
    }
}

/// Texts of one size. Finding the place of every letter is slow, so it happens
/// once per text and not once per frame.
struct Tags {
    write: IDWriteFactory,
    format: IDWriteTextFormat,
    font_size: f32,
    known: RefCell<HashMap<String, Tag>>,
}

#[derive(Clone)]
struct Tag {
    layout: IDWriteTextLayout,
    size: [f32; 2],
}

impl Tags {
    fn new(write: &IDWriteFactory, font_size: f32) -> Result<Self> {
        // SAFETY: plain COM calls with valid arguments.
        let format = unsafe {
            let format = write.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format
        };
        Ok(Self {
            write: write.clone(),
            format,
            font_size,
            known: RefCell::default(),
        })
    }

    fn get(&self, text: &str) -> Result<Tag> {
        let mut known = self.known.borrow_mut();
        if let Some(tag) = known.get(text) {
            return Ok(tag.clone());
        }
        // Labels change with the memory of their program. Drop the old ones now and then.
        if known.len() > 200 {
            known.clear();
        }
        let letters: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: Windows copies the text; `metrics` is valid for the call.
        let tag = unsafe {
            let layout = self
                .write
                .CreateTextLayout(&letters, &self.format, 0.0, 0.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Tag {
                layout,
                size: [metrics.width, metrics.height],
            }
        };
        known.insert(text.to_owned(), tag.clone());
        Ok(tag)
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
            // Without helper threads the driver needs less than half the CPU time here.
            D3D11_CREATE_DEVICE_BGRA_SUPPORT
                | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("Windows returned success"))
}

/// `pixels` are in premultiplied BGRA.
unsafe fn load(
    context: &ID2D1DeviceContext,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<ID2D1Bitmap1> {
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    unsafe {
        context.CreateBitmap(
            D2D_SIZE_U { width, height },
            Some(pixels.as_ptr().cast()),
            width * 4,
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
