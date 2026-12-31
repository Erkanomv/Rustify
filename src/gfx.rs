//! Direct2D drawing. All units are CSS pixels, so the sizes in the views are the ones measured in Spotify.
use std::rc::Rc;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{GENERIC_WRITE, HMODULE, HWND};
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn grow(&self, d: f32) -> Rect {
        rect(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn inter(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    pub fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
        rect(cx - w / 2.0, cy - h / 2.0, w, h)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color(pub u32, pub f32);

impl Color {
    pub const fn a(self, a: f32) -> Color {
        Color(self.0, self.1 * a)
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let ch = |s: u32| {
            let (a, b) = ((self.0 >> s & 255) as f32, (o.0 >> s & 255) as f32);
            ((a + (b - a) * t).round() as u32) << s
        };
        Color(ch(16) | ch(8) | ch(0), self.1 + (o.1 - self.1) * t)
    }
    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: (self.0 >> 16 & 255) as f32 / 255.0, g: (self.0 >> 8 & 255) as f32 / 255.0, b: (self.0 & 255) as f32 / 255.0, a: self.1 }
    }
}

pub const WHITE: Color = Color(0xffffff, 1.0);
pub const BLACK: Color = Color(0x000000, 1.0);
pub const SUB: Color = Color(0xb3b3b3, 1.0);
pub const RUST: Color = Color(0xf57a3d, 1.0);
pub const BASE: Color = Color(0x121212, 1.0);
pub const RAISED: Color = Color(0x1f1f1f, 1.0);
pub const HILITE: Color = Color(0x2a2a2a, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum W {
    Regular,
    Bold,
    Black,
    /// The lyrics, in the font and weight chosen for them.
    Words,
    /// One of the fonts to choose from, by its place in `shown`.
    Shown(u8),
}

/// The soft shapes of the new look: how many bumps, and how deep they go.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Form {
    Cookie,
    Sun,
    Flower,
}

impl Form {
    fn waves(self) -> (f32, f32) {
        match self {
            Form::Cookie => (12.0, 0.045),
            Form::Sun => (8.0, 0.09),
            Form::Flower => (5.0, 0.17),
        }
    }
}

/// How far along its sides a soft corner reaches, for a radius of 1, and its three curves from one side to the other.
const REACH: f32 = 1.5287;
const BEND: [[(f32, f32); 3]; 3] = [
    [(0.0, 1.0885), (0.0, 0.8684), (0.0749, 0.6315)],
    [(0.1691, 0.3728), (0.3728, 0.1691), (0.6315, 0.0749)],
    [(0.8684, 0.0), (1.0885, 0.0), (REACH, 0.0)],
];

pub struct TextBlock {
    layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
    used: Cell<u64>,
    /// The same words out of focus, at half the size, and how far they reach beyond the sharp ones.
    fog: Fog,
}

type Fog = Rc<RefCell<Option<(ID2D1Bitmap1, f32)>>>;

/// A decoded picture, ready to go to the graphics card: premultiplied BGRA.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

struct Shadow {
    bmp: ID2D1Bitmap1,
    pad: f32,
}

struct Pic {
    bmp: ID2D1Bitmap1,
    bytes: usize,
    used: u64,
    born: std::time::Instant,
}

pub struct Gfx {
    factory: ID2D1Factory1,
    ctx: ID2D1DeviceContext,
    d3d: ID3D11Device,
    dxgi: IDXGIDevice,
    swap: Option<IDXGISwapChain2>,
    /// What puts the picture into the window, so parts of it can be see-through.
    glass: Option<(IDCompositionDevice, IDCompositionTarget, IDCompositionVisual)>,
    /// How round the window itself is; 0 for a usual one.
    pub window: f32,
    /// How blurred text and pictures are drawn, 0 to 1. Nothing is taken away, it's only out of focus.
    pub fog: f32,
    fogs: HashMap<String, ID2D1Bitmap1>,
    fogs_wanted: Vec<String>,
    fog_words: RefCell<Vec<(IDWriteTextLayout, f32, f32, Fog)>>,
    smooths: RefCell<HashMap<[i32; 5], ID2D1PathGeometry1>>,
    offscreen: Option<ID2D1Bitmap1>,
    dw: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    /// The fonts of this PC, one of them for the app and one for the lyrics. Nothing means Rustify's own.
    system: IDWriteFontCollection,
    faces: (String, String),
    /// Fonts that are shown to choose from, see `W::Shown`.
    shown: Vec<String>,
    heavy: DWRITE_FONT_WEIGHT,
    /// Which font steps in for letters Figtree doesn't have.
    others: IDWriteFontFallback,
    _loader: IDWriteInMemoryFontFileLoader,
    brush: ID2D1SolidColorBrush,
    stroke_style: ID2D1StrokeStyle1,
    texts: HashMap<(String, u32, W, u32, u8), std::rc::Rc<TextBlock>>,
    pics: HashMap<String, Pic>,
    icons: HashMap<&'static str, Vec<(ID2D1PathGeometry1, f32)>>,
    /// Colour fades and rounded corners, made once and used again.
    blends: RefCell<HashMap<Vec<(u32, u32, u32)>, ID2D1LinearGradientBrush>>,
    corner: RefCell<HashMap<(u32, bool), ID2D1GeometryRealization>>,
    shadows: HashMap<(i32, i32, i32, i32), Shadow>,
    shadows_wanted: Vec<(i32, i32, i32, i32)>,
    /// The blurred covers behind the lyrics: only this song's and the last one's.
    soft: Vec<(String, ID2D1Bitmap1)>,
    soft_wanted: Option<String>,
    /// How soft those are: 0 not at all, 1 the most.
    blur: f32,
    /// The picture of the film that shows, and which one is on it.
    film: Option<(ID2D1Bitmap1, (usize, usize))>,
    /// Text that moves: no snapping to pixels, neither whole lines nor single strokes.
    smooth: IDWriteRenderingParams3,
    gliding: Cell<bool>,
    frame: u64,
    pub scale: f32,
    pub size: (u32, u32),
    /// How much rounder small corners are than in the classic look.
    pub soft_look: bool,
    forms: RefCell<HashMap<Form, ID2D1PathGeometry1>>,
}

/// The fonts that come with Rustify, regular and bold. Figtree does all weights by itself.
static FONTS: [&[u8]; 11] = [
    include_bytes!("../assets/Figtree.ttf"),
    include_bytes!("../assets/fonts/Outfit-Regular.ttf"),
    include_bytes!("../assets/fonts/Outfit-Bold.ttf"),
    include_bytes!("../assets/fonts/WorkSans-Regular.ttf"),
    include_bytes!("../assets/fonts/WorkSans-Bold.ttf"),
    include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf"),
    include_bytes!("../assets/fonts/InstrumentSans-Bold.ttf"),
    include_bytes!("../assets/fonts/BricolageGrotesque-Regular.ttf"),
    include_bytes!("../assets/fonts/BricolageGrotesque-Bold.ttf"),
    include_bytes!("../assets/fonts/Lora-Regular.ttf"),
    include_bytes!("../assets/fonts/Lora-Bold.ttf"),
];
pub const OWN: [&str; 6] = ["Figtree", "Outfit", "Work Sans", "Instrument Sans", "Bricolage Grotesque", "Lora"];
/// Those that come with Windows and suit a player. The others Windows brings along aren't offered.
const GOOD: [&str; 4] = ["Segoe UI", "Bahnschrift", "Verdana", "Georgia"];
/// How the names of Windows' own fonts begin, so what's left was installed by someone.
const WINDOWS: [&str; 64] = [
    "Arial", "BIZ UD", "Bahnschrift", "Batang", "Calibri", "Cambria", "Candara", "Cascadia", "Comic Sans", "Consolas", "Constantia", "Corbel", "Courier", "DFKai", "DengXian", "Dotum", "Ebrima",
    "FangSong", "Franklin Gothic", "Gabriola", "Gadugi", "Georgia", "Gulim", "Gungsuh", "HoloLens", "Impact", "Ink Free", "Javanese", "KaiTi", "Leelawadee", "Lucida", "MS ", "MV Boli", "Malgun", "Marlett",
    "Meiryo", "Microsoft", "MingLiU", "Mongolian", "Myanmar", "NSimSun", "Nirmala", "PMingLiU", "Palatino", "Sans Serif Collection", "Segoe", "SimHei", "SimSun", "Sitka", "Sylfaen", "Symbol", "Tahoma",
    "Times New", "Trebuchet", "Urdu Typesetting", "Verdana", "Webdings", "Wingdings", "Yu Gothic", "Yu Mincho", "Aldhabi", "Andalus", "Traditional Arabic", "Simplified Arabic",
];
const PIC_BUDGET: usize = 48 << 20;

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let mut d3d = None;
            // the driver would start a thread per processor core, each with its own memory, for scenes far heavier than this
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            let hw = D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None);
            if hw.is_err() {
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None)?;
            }
            let d3d = d3d.unwrap();
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let ctx = factory.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE); // what Spotify's own text uses

            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let set = dw.CreateFontSetBuilder()?;
            for f in FONTS {
                set.AddFontFile(&loader.CreateInMemoryFontFileReference(&dw, f.as_ptr() as _, f.len() as u32, None)?)?;
            }
            let fonts = dw.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;

            let mut system = None;
            dw.GetSystemFontCollection(false, &mut system, false)?;
            let system: IDWriteFontCollection = system.ok_or_else(windows::core::Error::empty)?.cast()?;

            // Cyrillic, Greek and their neighbours in Segoe UI, whose strokes are as heavy as Figtree's; Windows chooses for the rest
            let b = dw.CreateFontFallbackBuilder()?;
            let ranges = [(0x0100, 0x058F), (0x1E00, 0x1FFF), (0x2DE0, 0x2DFF), (0xA640, 0xA69F)].map(|(first, last)| DWRITE_UNICODE_RANGE { first, last });
            b.AddMapping(&ranges, &[w!("Segoe UI").as_ptr()], None, None, None, 1.0)?;
            b.AddMappings(&dw.GetSystemFontFallback()?)?;
            let others = b.CreateFontFallback()?;

            let usual = dw.CreateRenderingParams()?;
            let smooth = dw.CreateCustomRenderingParams(usual.GetGamma(), usual.GetEnhancedContrast(), usual.GetEnhancedContrast(), 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE1_OUTLINE, DWRITE_GRID_FIT_MODE_DISABLED)?;
            let brush = ctx.CreateSolidColorBrush(&WHITE.d2d(), None)?;
            let stroke_style = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 { lineJoin: D2D1_LINE_JOIN_MITER, miterLimit: 10.0, ..Default::default() },
                None,
            )?;
            Ok(Gfx {
                factory,
                ctx,
                d3d,
                dxgi,
                swap: None,
                glass: None,
                window: 0.0,
                fog: 0.0,
                fogs: HashMap::new(),
                fogs_wanted: vec![],
                fog_words: RefCell::default(),
                smooths: RefCell::default(),
                offscreen: None,
                dw,
                fonts,
                system,
                faces: Default::default(),
                heavy: DWRITE_FONT_WEIGHT_BOLD,
                shown: vec![],
                blur: 0.5,
                _loader: loader,
                brush,
                stroke_style,
                texts: HashMap::new(),
                pics: HashMap::new(),
                icons: HashMap::new(),
                blends: RefCell::default(),
                corner: RefCell::default(),
                shadows: HashMap::new(),
                shadows_wanted: vec![],
                soft: vec![],
                soft_wanted: None,
                film: None,
                others,
                smooth,
                gliding: Cell::new(false),
                frame: 0,
                scale: 1.0,
                size: (0, 0),
                soft_look: false,
                forms: Default::default(),
            })
        }
    }

    // ---------- where the picture goes ----------

    /// Nobody sees the window: what can be made again goes.
    pub fn rest(&mut self) {
        self.texts.clear();
        self.smooths.borrow_mut().clear();
        unsafe {
            if let Ok(d) = self.ctx.GetDevice() {
                d.ClearResources(0);
            }
            if let Ok(d) = self.dxgi.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    pub fn attach(&mut self, hwnd: HWND, w: u32, h: u32) -> Result<()> {
        unsafe {
            let factory: IDXGIFactory2 = self.dxgi.GetAdapter()?.GetParent()?;
            let mut desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let layered = || -> Result<_> {
                let swap: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&self.d3d, &desc, None)?.cast()?;
                let d: IDCompositionDevice = DCompositionCreateDevice(&self.dxgi)?;
                let (t, v) = (d.CreateTargetForHwnd(hwnd, true)?, d.CreateVisual()?);
                v.SetContent(&swap)?;
                t.SetRoot(&v)?;
                d.Commit()?;
                Ok((swap, (d, t, v)))
            };
            let swap = match layered() {
                Ok((s, g)) => {
                    self.glass = Some(g);
                    s
                }
                Err(_) => {
                    // straight into the window, which then stays square
                    (desc.AlphaMode, desc.Scaling) = (DXGI_ALPHA_MODE_IGNORE, DXGI_SCALING_NONE);
                    factory.CreateSwapChainForHwnd(&self.d3d, hwnd, &desc, None, None)?.cast()?
                }
            };
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            self.dxgi.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?; // input shows up on the very next refresh
            self.swap = Some(swap);
            self.size = (w.max(1), h.max(1));
            self.bind()
        }
    }

    /// Lets go of the window, so a new graphics card can draw into it.
    pub fn detach(&mut self) {
        unsafe { self.ctx.SetTarget(None) };
        (self.glass, self.swap) = (None, None);
    }

    /// Whether the window can have round corners.
    pub fn sees_through(&self) -> bool {
        self.glass.is_some() || self.offscreen.is_some()
    }

    /// Takes the window's corners away, down to what's behind it.
    fn cut(&self) {
        let (w, h) = (self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale);
        self.outline(rect(0.0, 0.0, w, h), self.window, 1.0, WHITE.a(0.10));
        unsafe {
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.corners(rect(0.0, 0.0, w, h), self.window, Color(0, 0.0));
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    unsafe fn bind(&mut self) -> Result<()> {
        unsafe {
            let alpha_mode = if self.glass.is_some() { D2D1_ALPHA_MODE_PREMULTIPLIED } else { D2D1_ALPHA_MODE_IGNORE };
            let surface: IDXGISurface = self.swap.as_ref().unwrap().GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha_mode },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: ManuallyDrop::new(None),
            };
            let target = self.ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.ctx.SetTarget(&target);
            Ok(())
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        if self.swap.is_none() || (w, h) == self.size || w == 0 || h == 0 {
            return Ok(());
        }
        unsafe {
            self.ctx.SetTarget(None);
            self.swap.as_ref().unwrap().ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.size = (w, h);
            self.bind()
        }
    }

    /// Draw into memory instead of a window, for checking the look without showing anything.
    pub fn attach_offscreen(&mut self, w: u32, h: u32) -> Result<()> {
        let bmp = self.blank(w, h, D2D1_BITMAP_OPTIONS_TARGET)?;
        unsafe { self.ctx.SetTarget(&bmp) };
        self.offscreen = Some(bmp);
        self.size = (w, h);
        Ok(())
    }

    fn blank(&self, w: u32, h: u32, options: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: options,
            colorContext: ManuallyDrop::new(None),
        };
        unsafe { self.ctx.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props) }
    }

    pub fn save_png(&self, path: &str) -> Result<()> {
        unsafe {
            let (w, h) = self.size;
            let cpu = self.blank(w, h, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            cpu.CopyFromBitmap(None, self.offscreen.as_ref().unwrap(), None)?;
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let bytes = std::slice::from_raw_parts(map.bits, (map.pitch * h) as usize);
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let src = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, map.pitch, bytes)?;
            let stream = wic.CreateStream()?;
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            stream.InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.unwrap();
            frame.Initialize(None)?;
            frame.WriteSource(&src, std::ptr::null())?;
            frame.Commit()?;
            enc.Commit()?;
            cpu.Unmap()
        }
    }

    pub fn begin(&mut self) {
        self.frame += 1;
        unsafe {
            self.ctx.BeginDraw();
            for key in std::mem::take(&mut self.shadows_wanted) {
                if let Ok(s) = self.bake_shadow(key) {
                    self.shadows.insert(key, s);
                }
            }
            if let Some(key) = self.soft_wanted.take()
                && let (n, k) = ((48.0 / self.blur.max(0.01)).clamp(48.0, 640.0), self.blur)
                && let Ok(b) = self.bake_soft(&key, n as u32, 3.4 * (k * n / 48.0).min(1.0))
            {
                self.soft.insert(0, (key, b));
                self.soft.truncate(3);
            }
            for (layout, w, h, to) in self.fog_words.take() {
                if to.borrow().is_none() {
                    *to.borrow_mut() = self.bake_words(&layout, w, h).ok();
                }
            }
            if self.fogs.len() > 200 {
                self.fogs.clear();
            }
            for key in std::mem::take(&mut self.fogs_wanted) {
                if self.pics.contains_key(&key)
                    && let Ok(b) = self.bake_soft(&key, 32, 3.0)
                {
                    self.fogs.insert(key, b);
                }
            }
            self.ctx.SetDpi(96.0 * self.scale, 96.0 * self.scale);
            self.ctx.Clear(Some(&BLACK.d2d()));
        }
    }

    /// Finishes the frame. Ok(true) means a shadow was missing and one more frame completes the picture.
    pub fn end(&mut self) -> Result<bool> {
        if self.window > 0.0 && self.sees_through() {
            self.cut();
        }
        unsafe {
            self.ctx.EndDraw(None, None)?;
            if let Some(s) = &self.swap {
                let r = s.Present(1, DXGI_PRESENT(0));
                r.ok()?;
                if r.0 == 0x087A0001 {
                    std::thread::sleep(std::time::Duration::from_millis(60)); // "occluded": nobody can see it, so no need to hurry
                }
            }
        }
        if self.texts.len() > 3000 {
            let old = self.frame.saturating_sub(120);
            self.texts.retain(|_, t| t.used.get() > old);
        }
        let mut total: usize = self.pics.values().map(|p| p.bytes).sum();
        if total > PIC_BUDGET {
            let mut by_age: Vec<_> = self.pics.iter().map(|(k, p)| (p.used, k.clone())).collect();
            by_age.sort();
            for (used, k) in by_age {
                if total <= PIC_BUDGET * 3 / 4 || used + 2 > self.frame {
                    break;
                }
                total -= self.pics.remove(&k).map_or(0, |p| p.bytes);
            }
        }
        if self.smooths.borrow().len() > 80 {
            self.smooths.borrow_mut().clear();
        }
        if self.shadows.len() > 60 {
            self.shadows.clear();
        }
        Ok(!self.shadows_wanted.is_empty() || self.soft_wanted.is_some() || !self.fogs_wanted.is_empty() || !self.fog_words.borrow().is_empty())
    }

    // ---------- shapes ----------

    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c.d2d()) };
        &self.brush
    }

    /// Lines an edge up with the screen's real pixels, so panels and rows stay sharp at any zoom.
    pub fn snap(&self, r: Rect) -> Rect {
        let s = |v: f32| (v * self.scale).round() / self.scale;
        let (x, y) = (s(r.x), s(r.y));
        rect(x, y, s(r.right()) - x, s(r.bottom()) - y)
    }

    pub fn fill(&self, r: Rect, c: Color) {
        unsafe { self.ctx.FillRectangle(&self.snap(r).d2d(), self.paint(c)) }
    }

    /// The new look nests its corners the way Apple does: an inner corner has the outer one's radius less the gap between
    /// them, so both curves share a centre. From the outside in, always 8 apart: the window 26, panels 18, what lies in them 10;
    /// and on their own: rows and menus 14, the covers in them 6.
    fn soften(&self, radius: f32) -> f32 {
        match radius {
            r if !self.soft_look => r,
            8.0 => 18.0,
            6.0 => 14.0,
            4.0 => 6.0,
            r => r,
        }
    }

    pub fn round(&self, r: Rect, radius: f32, c: Color) {
        let radius = self.soften(radius);
        self.rounded(r, radius, self.paint(c), None);
    }

    /// In the new look, corners bend the way Apple draws them: the curve starts early and tightens softly, instead of
    /// a circle that begins all at once. Pills and small shapes stay circular, as there.
    fn rounded(&self, r: Rect, radius: f32, b: &ID2D1Brush, line: Option<f32>) {
        let soft = self.soft_look && radius >= 10.0 && r.w.min(r.h) >= 2.0 * REACH * radius;
        let path = soft.then(|| self.smooth_rect(r, radius)).flatten();
        let plain = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe {
            match (path, line) {
                (Some(p), None) => self.ctx.FillGeometry(&p, b, None),
                (Some(p), Some(w)) => self.ctx.DrawGeometry(&p, b, w, None),
                (None, None) => self.ctx.FillRoundedRectangle(&plain, b),
                (None, Some(w)) => self.ctx.DrawRoundedRectangle(&plain, b, w, None),
            }
        }
    }

    fn smooth_rect(&self, r: Rect, q: f32) -> Option<ID2D1PathGeometry1> {
        let key = [r.x, r.y, r.w, r.h, q].map(|v| (v * 16.0).round() as i32);
        if let Some(p) = self.smooths.borrow().get(&key) {
            return Some(p.clone());
        }
        let made = || -> Result<_> {
            unsafe {
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                // clockwise from the top left corner's lower end; every second corner is walked the other way round
                let at = [(r.x, r.y, 1.0, 1.0), (r.right(), r.y, -1.0, 1.0), (r.right(), r.bottom(), -1.0, -1.0), (r.x, r.bottom(), 1.0, -1.0)];
                for (i, (x, y, dx, dy)) in at.into_iter().enumerate() {
                    let p = |(a, b): (f32, f32)| {
                        let (a, b) = if i % 2 == 0 { (a, b) } else { (b, a) };
                        Vector2 { X: x + dx * a * q, Y: y + dy * b * q }
                    };
                    if i == 0 {
                        sink.BeginFigure(p((0.0, REACH)), D2D1_FIGURE_BEGIN_FILLED);
                    } else {
                        sink.AddLine(p((0.0, REACH)));
                    }
                    for b in BEND {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(b[0]), point2: p(b[1]), point3: p(b[2]) });
                    }
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                Ok(path)
            }
        };
        let p = made().ok()?;
        self.smooths.borrow_mut().insert(key, p.clone());
        Some(p)
    }

    pub fn outline(&self, r: Rect, radius: f32, width: f32, c: Color) {
        let radius = self.soften(radius);
        let r = r.grow(-width / 2.0);
        let radius = (radius - width / 2.0).max(0.0);
        self.rounded(r, radius, self.paint(c), Some(width));
    }

    pub fn circle(&self, cx: f32, cy: f32, radius: f32, c: Color) {
        unsafe { self.ctx.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius }, self.paint(c)) }
    }

    /// A gradient from the top of `r` to its bottom.
    pub fn gradient(&self, r: Rect, stops: &[(f32, Color)]) {
        let r = self.snap(r);
        self.blend(r, 0.0, (r.x, r.y), (r.x, r.bottom()), stops);
    }

    pub fn blend(&self, r: Rect, radius: f32, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        let radius = self.soften(radius);
        let Some(b) = self.mixed(stops) else { return };
        unsafe {
            b.SetStartPoint(Vector2 { X: from.0, Y: from.1 });
            b.SetEndPoint(Vector2 { X: to.0, Y: to.1 });
            if radius > 0.0 {
                self.rounded(r, radius, &b, None);
            } else {
                self.ctx.FillRectangle(&r.d2d(), &b);
            }
        }
    }

    fn mixed(&self, stops: &[(f32, Color)]) -> Option<ID2D1LinearGradientBrush> {
        let mut ready = self.blends.borrow_mut();
        if ready.len() > 64 {
            ready.clear();
        }
        let key = stops.iter().map(|(p, c)| (p.to_bits(), c.0, c.1.to_bits())).collect();
        match ready.entry(key) {
            Entry::Occupied(e) => Some(e.get().clone()),
            Entry::Vacant(e) => self.make_blend(stops).ok().map(|b| e.insert(b).clone()),
        }
    }

    fn make_blend(&self, stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
        let stops: Vec<_> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: c.d2d() }).collect();
        unsafe {
            let col = self.ctx.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_16BPC_FLOAT, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)?;
            self.ctx.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(), None, &col)
        }
    }

    /// A smooth line through `pts` with its colour fading out below it, down to `floor`.
    pub fn curve(&self, pts: &[(f32, f32)], floor: f32, c: Color) {
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else { return };
        let mut d = format!("M{} {}", first.0, first.1);
        for w in pts.windows(2) {
            let m = (w[0].0 + w[1].0) / 2.0;
            d += &format!(" C{m} {} {m} {} {} {}", w[0].1, w[1].1, w[1].0, w[1].1);
        }
        let top = pts.iter().fold(floor, |a, p| a.min(p.1));
        let stops = [(0.0, c.a(0.45)), (1.0, c.a(0.0))].map(|(p, c)| D2D1_GRADIENT_STOP { position: p, color: c.d2d() });
        unsafe {
            if let Ok(area) = self.path(&format!("{d} L{} {floor} L{} {floor} Z", last.0, first.0))
                && let Ok(col) = self.ctx.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)
                && let Ok(b) = self.ctx.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: top }, endPoint: Vector2 { X: 0.0, Y: floor } }, None, &col)
            {
                self.ctx.FillGeometry(&area, &b, None);
            }
            if let Ok(line) = self.path(&d) {
                self.ctx.DrawGeometry(&line, self.paint(c), 2.0, &self.stroke_style);
            }
        }
    }

    // ---------- soft shapes and waves, for the new look ----------

    /// One of the shapes with a radius of 100, made once.
    fn form(&self, f: Form) -> Option<ID2D1PathGeometry1> {
        if let Some(g) = self.forms.borrow().get(&f) {
            return Some(g.clone());
        }
        let (n, deep) = f.waves();
        let pts: Vec<_> = (0..360)
            .map(|i| {
                let t = (i as f32).to_radians();
                let r = 100.0 * (1.0 - deep + deep * (n * t).cos());
                (r * t.cos(), r * t.sin())
            })
            .collect();
        let g = self.closed(&pts).ok()?;
        self.forms.borrow_mut().insert(f, g.clone());
        Some(g)
    }

    fn closed(&self, pts: &[(f32, f32)]) -> Result<ID2D1PathGeometry1> {
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let sink = g.Open()?;
            let pts: Vec<_> = pts.iter().map(|p| Vector2 { X: p.0, Y: p.1 }).collect();
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(g)
        }
    }

    /// Where a shape sits: `radius` in points, turned by `turn` radians.
    fn placed(cx: f32, cy: f32, radius: f32, turn: f32) -> Matrix3x2 {
        let (s, c) = turn.sin_cos();
        let k = radius / 100.0;
        Matrix3x2 { M11: c * k, M12: s * k, M21: -s * k, M22: c * k, M31: cx, M32: cy }
    }

    pub fn shape(&self, f: Form, cx: f32, cy: f32, radius: f32, turn: f32, c: Color) {
        let Some(g) = self.form(f) else { return };
        unsafe {
            let mut old = Matrix3x2::default();
            self.ctx.GetTransform(&mut old);
            self.ctx.SetTransform(&Self::placed(cx, cy, radius, turn));
            self.ctx.FillGeometry(&g, self.paint(c), None);
            self.ctx.SetTransform(&old);
        }
    }

    /// A picture cut to a shape. The shape turns, the picture stays upright.
    pub fn shape_pic(&mut self, key: &str, f: Form, (cx, cy, radius): (f32, f32, f32), turn: f32, alpha: f32) -> bool {
        let Some(g) = self.form(f) else { return false };
        let Some(p) = self.pics.get_mut(key) else { return false };
        p.used = self.frame;
        unsafe {
            let sz = p.bmp.GetSize();
            // undoes the shape's own turn and size
            let k = 200.0 / sz.width.min(sz.height);
            let (s, c) = (-turn).sin_cos();
            let (hx, hy) = (sz.width * k / 2.0, sz.height * k / 2.0);
            let m = Matrix3x2 { M11: c * k, M12: s * k, M21: -s * k, M22: c * k, M31: -hx * c + hy * s, M32: -hx * s - hy * c };
            let bp = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
            let Ok(b) = self.ctx.CreateBitmapBrush(&p.bmp, Some(&bp), Some(&D2D1_BRUSH_PROPERTIES { opacity: alpha, transform: m })) else { return false };
            let mut old = Matrix3x2::default();
            self.ctx.GetTransform(&mut old);
            self.ctx.SetTransform(&Self::placed(cx, cy, radius, turn));
            self.ctx.FillGeometry(&g, &b, None);
            self.ctx.SetTransform(&old);
        }
        true
    }

    /// Until `unfade`, only what lies inside the shape shows. For transitions.
    pub fn mask(&self, f: Form, cx: f32, cy: f32, radius: f32, turn: f32) {
        let mut p = D2D1_LAYER_PARAMETERS1 {
            contentBounds: rect(cx - radius, cy - radius, 2.0 * radius, 2.0 * radius).d2d(),
            geometricMask: ManuallyDrop::new(self.form(f).and_then(|g| g.cast().ok())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Self::placed(cx, cy, radius, turn),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.ctx.PushLayer(&p, None);
            ManuallyDrop::drop(&mut p.geometricMask);
        }
    }

    /// Fills a closed outline given as points close to each other, from one colour at `top` to another at `bottom`.
    pub fn blob_fade(&self, pts: &[(f32, f32)], (top, a): (f32, Color), (bottom, b): (f32, Color)) {
        if let (Ok(g), Some(p)) = (self.closed(pts), self.upright((top, a), (bottom, b))) {
            unsafe { self.ctx.FillGeometry(&g, &p, None) }
        }
    }

    fn upright(&self, (top, a): (f32, Color), (bottom, b): (f32, Color)) -> Option<ID2D1LinearGradientBrush> {
        let p = self.mixed(&[(0.0, a), (1.0, b)])?;
        unsafe {
            p.SetStartPoint(Vector2 { X: 0.0, Y: top });
            p.SetEndPoint(Vector2 { X: 0.0, Y: bottom });
        }
        Some(p)
    }

    /// Many short lines with round ends in one go.
    pub fn sticks(&self, lines: &[[(f32, f32); 2]], width: f32, top: (f32, Color), bottom: (f32, Color)) {
        let made = || -> Result<_> {
            unsafe {
                let g = self.factory.CreatePathGeometry()?;
                let sink = g.Open()?;
                for [a, b] in lines {
                    sink.BeginFigure(Vector2 { X: a.0, Y: a.1 }, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(Vector2 { X: b.0, Y: b.1 });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                sink.Close()?;
                Ok(g)
            }
        };
        if let (Ok(g), Some(p)) = (made(), self.upright(top, bottom)) {
            unsafe { self.ctx.DrawGeometry(&g, &p, width, &self.stroke_style) }
        }
    }

    /// A line with round ends through all of these.
    pub fn line(&self, pts: &[(f32, f32)], width: f32, c: Color) {
        let at = |i: usize| Vector2 { X: pts[i].0, Y: pts[i].1 };
        let made = || -> Result<_> {
            unsafe {
                let g = self.factory.CreatePathGeometry()?;
                let sink = g.Open()?;
                sink.BeginFigure(at(0), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&(1..pts.len()).map(at).collect::<Vec<_>>());
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                Ok(g)
            }
        };
        if pts.len() > 1 && let Ok(g) = made() {
            unsafe { self.ctx.DrawGeometry(&g, self.paint(c), width, &self.stroke_style) };
        }
    }

    /// Part of a ring, beginning `from` the top, clockwise.
    pub fn arc(&self, cx: f32, cy: f32, radius: f32, from: f32, long: f32, width: f32, c: Color) {
        let n = (long.abs() * radius / 2.0).ceil().max(2.0) as usize;
        let pts: Vec<_> = (0..=n).map(|i| (from + long * i as f32 / n as f32).sin_cos()).map(|(s, k)| (cx + radius * s, cy - radius * k)).collect();
        self.line(&pts, width, c);
    }

    /// A line with round ends that swings `high` up and down.
    pub fn wave(&self, x0: f32, x1: f32, y: f32, high: f32, phase: f32, width: f32, c: Color) {
        const LONG: f32 = 22.0;
        if x1 - x0 < 0.5 {
            return;
        }
        let n = ((x1 - x0) / 1.5).ceil() as usize;
        let at = |i: usize| {
            let x = x0 + (x1 - x0) * i as f32 / n as f32;
            // flat where it begins and ends
            let edge = ((x - x0).min(x1 - x) / 8.0).min(1.0);
            Vector2 { X: x, Y: y + high * edge * ((x - x0) / LONG * std::f32::consts::TAU + phase).sin() }
        };
        unsafe {
            let made = || -> Result<_> {
                let g = self.factory.CreatePathGeometry()?;
                let sink = g.Open()?;
                sink.BeginFigure(at(0), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&(1..=n).map(at).collect::<Vec<_>>());
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                Ok(g)
            };
            if let Ok(g) = made() {
                self.ctx.DrawGeometry(&g, self.paint(c), width, &self.stroke_style);
            }
        }
    }

    pub fn clip(&self, r: Rect) {
        unsafe { self.ctx.PushAxisAlignedClip(&self.snap(r).d2d(), D2D1_ANTIALIAS_MODE_ALIASED) }
    }

    pub fn unclip(&self) {
        unsafe { self.ctx.PopAxisAlignedClip() }
    }

    /// Everything until `unfade` appears as one see-through picture. Costs a pass, so only for transitions.
    pub fn fade(&self, r: Rect, alpha: f32) {
        let p = D2D1_LAYER_PARAMETERS1 {
            contentBounds: r.d2d(),
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
            maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
            opacity: alpha.clamp(0.0, 1.0),
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe { self.ctx.PushLayer(&p, None) }
    }

    pub fn unfade(&self) {
        unsafe { self.ctx.PopLayer() }
    }

    /// Paints over a panel's four corners from outside, so whatever scrolled under them looks rounded.
    pub fn corners(&self, r: Rect, radius: f32, c: Color) {
        let radius = self.soften(radius);
        let mut ready = self.corner.borrow_mut();
        let soft = self.soft_look && radius >= 10.0;
        let shape = match ready.entry((radius.to_bits(), soft)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => match self.make_corner(radius, soft) {
                Ok(s) => e.insert(s),
                Err(_) => return,
            },
        };
        unsafe {
            let Ok(ctx) = self.ctx.cast::<ID2D1DeviceContext1>() else { return };
            let mut old = Matrix3x2::default();
            ctx.GetTransform(&mut old);
            for (x, y, dx, dy) in [(r.x, r.y, 1.0, 1.0), (r.right(), r.y, -1.0, 1.0), (r.right(), r.bottom(), -1.0, -1.0), (r.x, r.bottom(), 1.0, -1.0)] {
                ctx.SetTransform(&Matrix3x2 { M11: dx, M12: 0.0, M21: 0.0, M22: dy, M31: x, M32: y });
                ctx.DrawGeometryRealization(&*shape, self.paint(c));
            }
            ctx.SetTransform(&old);
        }
    }

    /// What's outside a rounded top left corner, ready to be drawn over and over.
    fn make_corner(&self, q: f32, soft: bool) -> Result<ID2D1GeometryRealization> {
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(Vector2 { X: 0.0, Y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
            let long = if soft { REACH * q } else { q };
            sink.AddLine(Vector2 { X: 0.0, Y: long });
            for b in BEND.into_iter().filter(|_| soft) {
                let [point1, point2, point3] = b.map(|p| Vector2 { X: p.0 * q, Y: p.1 * q });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1, point2, point3 });
            }
            if !soft {
                sink.AddArc(&D2D1_ARC_SEGMENT { point: Vector2 { X: q, Y: 0.0 }, size: D2D_SIZE_F { width: q, height: q }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: D2D1_ARC_SIZE_SMALL });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            self.ctx.cast::<ID2D1DeviceContext1>()?.CreateFilledGeometryRealization(&path, 0.05)
        }
    }

    // ---------- shadows: blurred once per size, then just copied ----------

    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, dy: f32, alpha: f32) {
        let k = |v: f32| (v * self.scale).round() as i32;
        let key = (k(r.w), k(r.h), k(self.soften(radius)), k(blur));
        if let Some(s) = self.shadows.get(&key) {
            let d = rect(r.x - s.pad, r.y - s.pad + dy, r.w + 2.0 * s.pad, r.h + 2.0 * s.pad);
            unsafe { self.ctx.DrawBitmap(&s.bmp, Some(&d.d2d()), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
        } else if !self.shadows_wanted.contains(&key) {
            self.shadows_wanted.push(key);
        }
    }

    unsafe fn bake_shadow(&self, (w, h, radius, blur): (i32, i32, i32, i32)) -> Result<Shadow> {
        unsafe {
            let (w, h, radius, blur) = (w as f32, h as f32, radius as f32, blur as f32);
            let pad = (blur * 1.5).ceil();
            let (bw, bh) = ((w + 2.0 * pad) as u32, (h + 2.0 * pad) as u32);
            let screen = self.ctx.GetTarget()?;
            self.ctx.SetDpi(96.0, 96.0);
            let shape = self.blank(bw, bh, D2D1_BITMAP_OPTIONS_TARGET)?;
            let out = self.blank(bw, bh, D2D1_BITMAP_OPTIONS_TARGET)?;
            self.ctx.SetTarget(&shape);
            self.ctx.Clear(None);
            self.round(rect(pad, pad, w, h), radius, BLACK);
            let fx = self.ctx.CreateEffect(&CLSID_D2D1Shadow)?;
            fx.SetInput(0, &shape, true);
            fx.SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(blur / 2.0).to_le_bytes())?;
            self.ctx.SetTarget(&out);
            self.ctx.Clear(None);
            self.ctx.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            self.ctx.SetTarget(&screen);
            Ok(Shadow { bmp: out, pad: pad / self.scale })
        }
    }

    // ---------- the colour field behind the lyrics ----------

    /// A cover blurred until only its colours are left, filling `r`. False until the picture is there.
    /// Whether the soft version of a picture is there. If only the picture is, the soft one follows with the next frame.
    pub fn has_soft(&mut self, key: &str) -> bool {
        let there = self.soft.iter().any(|s| s.0 == key);
        if !there && self.pics.contains_key(key) {
            self.soft_wanted = Some(key.to_owned());
        }
        there
    }

    /// Shows one picture of a film, `w` by `h` opaque BGRA points, filling `r`.
    pub fn film_pic(&mut self, data: &[u8], (w, h): (usize, usize), r: Rect, alpha: f32) {
        if self.film.as_ref().is_none_or(|f| f.1 != (w, h)) {
            self.film = self.blank(w as u32, h as u32, D2D1_BITMAP_OPTIONS_NONE).ok().map(|b| (b, (w, h)));
        }
        let Some((b, _)) = &self.film else { return };
        let k = (r.w / w as f32).max(r.h / h as f32) * 1.04;
        let to = Rect::centered(r.cx(), r.cy(), w as f32 * k, h as f32 * k);
        unsafe {
            let _ = b.CopyFromMemory(None, data.as_ptr() as _, w as u32 * 4);
            self.ctx.DrawBitmap(b, Some(&to.d2d()), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
    }

    pub fn soft_pic(&mut self, key: &str, r: Rect, alpha: f32) -> bool {
        let Some((_, b)) = self.soft.iter().find(|s| s.0 == key) else {
            if self.pics.contains_key(key) {
                self.soft_wanted = Some(key.to_owned());
            }
            return false;
        };
        unsafe { self.ctx.DrawBitmap(b, Some(&r.d2d()), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
        true
    }

    /// 96 dots across are plenty for something without edges, and it's done once per song.
    unsafe fn bake_words(&self, layout: &IDWriteTextLayout, w: f32, h: f32) -> Result<(ID2D1Bitmap1, f32)> {
        let blur = (h * 0.16).clamp(3.0, 11.0);
        let pad = (blur * 3.0).ceil();
        unsafe {
            let screen = self.ctx.GetTarget()?;
            self.ctx.SetDpi(96.0, 96.0);
            let size = |v: f32| ((v + 2.0 * pad) / 2.0).ceil() as u32;
            let sharp = self.blank(size(w), size(h), D2D1_BITMAP_OPTIONS_TARGET)?;
            let out = self.blank(size(w), size(h), D2D1_BITMAP_OPTIONS_TARGET)?;
            self.ctx.SetTarget(&sharp);
            self.ctx.Clear(None);
            self.ctx.SetTransform(&Matrix3x2 { M11: 0.5, M12: 0.0, M21: 0.0, M22: 0.5, M31: pad / 2.0, M32: pad / 2.0 });
            self.ctx.cast::<ID2D1RenderTarget>()?.DrawTextLayout(Vector2 { X: 0.0, Y: 0.0 }, layout, self.paint(WHITE), D2D1_DRAW_TEXT_OPTIONS_NONE);
            self.ctx.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 });
            self.ctx.Flush(None, None)?;
            let fx = self.ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            fx.SetInput(0, &sharp, true);
            fx.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(blur / 2.0).to_le_bytes())?;
            self.ctx.SetTarget(&out);
            self.ctx.Clear(None);
            self.ctx.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            self.ctx.SetTarget(&screen);
            Ok((out, pad))
        }
    }

    /// A picture as `n` by `n` points, blurred.
    unsafe fn bake_soft(&self, key: &str, n: u32, blur: f32) -> Result<ID2D1Bitmap1> {
        unsafe {
            let screen = self.ctx.GetTarget()?;
            self.ctx.SetDpi(96.0, 96.0);
            let small = self.blank(n, n, D2D1_BITMAP_OPTIONS_TARGET)?;
            let out = self.blank(n, n, D2D1_BITMAP_OPTIONS_TARGET)?;
            self.ctx.SetTarget(&small);
            self.ctx.DrawBitmap(&self.pics[key].bmp, Some(&rect(0.0, 0.0, n as f32, n as f32).d2d()), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
            self.ctx.Flush(None, None)?; // the blur reads it, so it has to be finished
            let fx = self.ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            fx.SetInput(0, &small, true);
            fx.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &blur.to_le_bytes())?;
            fx.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes())?;
            self.ctx.SetTarget(&out);
            self.ctx.Clear(Some(&BLACK.d2d()));
            self.ctx.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            self.ctx.SetTarget(&screen);
            Ok(out)
        }
    }

    // ---------- text ----------

    /// Lays out text once and keeps it. `lines` 1 ends with an ellipsis; 0 wraps freely.
    pub fn block(&mut self, s: &str, size: f32, weight: W, maxw: f32, lines: u8) -> std::rc::Rc<TextBlock> {
        let maxw = maxw.max(1.0);
        let key = (s.to_owned(), (size * 10.0) as u32, weight, (maxw * 4.0) as u32, lines);
        if let Some(t) = self.texts.get(&key) {
            t.used.set(self.frame);
            return t.clone();
        }
        let t = std::rc::Rc::new(self.make_block(s, size, weight, maxw, lines).expect("text layout"));
        self.texts.insert(key, t.clone());
        t
    }

    fn make_block(&self, s: &str, size: f32, weight: W, maxw: f32, lines: u8) -> Result<TextBlock> {
        unsafe {
            let dw = match weight {
                W::Regular | W::Shown(_) => DWRITE_FONT_WEIGHT_NORMAL,
                W::Bold => DWRITE_FONT_WEIGHT_BOLD,
                W::Black => DWRITE_FONT_WEIGHT_EXTRA_BOLD,
                W::Words => self.heavy,
            };
            let face = match weight {
                W::Words => self.faces.1.as_str(),
                W::Shown(i) => &self.shown[i as usize],
                _ => &self.faces.0,
            };
            let face = if face.is_empty() { OWN[0] } else { face };
            let own = OWN.contains(&face);
            let from: IDWriteFontCollection = if own { self.fonts.cast()? } else { self.system.clone() };
            let fmt = self.dw.CreateTextFormat(&windows::core::HSTRING::from(face), &from, dw, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            let text: Vec<u16> = s.encode_utf16().collect();
            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
            let make = |text: &[u16]| -> Result<IDWriteTextLayout> {
                let l = self.dw.CreateTextLayout(text, &fmt, maxw, 10_000.0)?;
                l.SetWordWrapping(if lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
                // Figtree sets a touch wider than Spotify's font: this brings line widths together
                let track = if face != OWN[0] { 0.0 } else if weight == W::Black { -0.035 } else if size >= 20.0 { -0.018 } else { -0.008 };
                l.cast::<IDWriteTextLayout2>()?.SetFontFallback(&self.others)?;
                l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, size * track, 0.0, all)?;
                Ok(l)
            };
            let mut layout = make(&text)?;
            if lines == 1 {
                let sign = self.dw.CreateEllipsisTrimmingSign(&fmt)?;
                layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
            } else if lines > 1 {
                // more lines than allowed: cut after the last one that fits and end it with an ellipsis
                let mut count = 0;
                let _ = layout.GetLineMetrics(None, &mut count);
                if count > lines as u32 {
                    let mut lm = vec![DWRITE_LINE_METRICS::default(); count as usize];
                    layout.GetLineMetrics(Some(&mut lm), &mut count)?;
                    let mut keep = lm[..lines as usize].iter().map(|l| l.length as usize).sum::<usize>();
                    loop {
                        while keep > 0 && (text[keep - 1] == 32 || (0xD800..0xDC00).contains(&text[keep - 1])) {
                            keep -= 1;
                        }
                        let mut cut = text[..keep].to_vec();
                        cut.push(0x2026);
                        layout = make(&cut)?;
                        let _ = layout.GetLineMetrics(None, &mut count);
                        if count <= lines as u32 || keep == 0 {
                            break;
                        }
                        keep -= 1;
                    }
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(TextBlock { layout, w: m.widthIncludingTrailingWhitespace.min(maxw), h: m.height, used: Cell::new(self.frame), fog: Fog::default() })
        }
    }

    /// Chooses the fonts: one for everything, one for the lyrics, and how heavy those are.
    pub fn set_fonts(&mut self, all: &str, words: &str, heavy: u8) {
        let heavy = [DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_EXTRA_BOLD][heavy.min(2) as usize];
        if (self.faces.0.as_str(), self.faces.1.as_str(), self.heavy) != (all, words, heavy) {
            (self.faces, self.heavy) = ((all.to_owned(), words.to_owned()), heavy);
            self.texts.clear();
        }
    }

    /// To write in a font that's only shown to choose from.
    pub fn show_face(&mut self, name: &str) -> W {
        let at = self.shown.iter().position(|n| n == name).unwrap_or_else(|| {
            self.shown.push(name.to_owned());
            self.shown.len() - 1
        });
        W::Shown(at.min(255) as u8)
    }

    /// How blurred the pictures behind the lyrics are.
    pub fn set_blur(&mut self, v: f32) {
        if self.blur != v {
            self.blur = v;
            self.soft.clear();
        }
    }

    /// The fonts to choose from: Rustify's own, a few good ones of Windows, and what was installed on this PC.
    pub fn families(&self) -> Vec<String> {
        let mut out: Vec<String> = unsafe {
            (0..self.system.GetFontFamilyCount())
                .filter_map(|i| {
                    let f = self.system.GetFontFamily(i).ok()?;
                    if f.GetFont(0).ok()?.IsSymbolFont().as_bool() {
                        return None;
                    }
                    let names = f.GetFamilyNames().ok()?;
                    let (mut at, mut there) = (0, Default::default());
                    let _ = names.FindLocaleName(w!("en-us"), &mut at, &mut there);
                    let at = if there.as_bool() { at } else { 0 };
                    let mut b = vec![0u16; names.GetStringLength(at).ok()? as usize + 1];
                    names.GetString(at, &mut b).ok()?;
                    Some(String::from_utf16_lossy(&b[..b.len() - 1]))
                })
                .collect()
        };
        let there: Vec<_> = GOOD.into_iter().filter(|g| out.iter().any(|n| n == g)).collect();
        out.retain(|n| !n.starts_with('@') && !OWN.contains(&n.as_str()) && !WINDOWS.iter().any(|w| n.starts_with(w)));
        out.sort_by_key(|n| n.to_lowercase());
        OWN.into_iter().chain(there).map(str::to_owned).chain(out).collect()
    }

    fn snapless(&self) -> D2D1_DRAW_TEXT_OPTIONS {
        if self.gliding.get() { D2D1_DRAW_TEXT_OPTIONS_NO_SNAP } else { D2D1_DRAW_TEXT_OPTIONS_NONE }
    }

    /// For text in motion. Otherwise every letter jumps to its nearest pixel on its own, which looks like shivering.
    pub fn glide(&self, on: bool) {
        self.gliding.set(on);
        unsafe {
            match on {
                true => self.ctx.SetTextRenderingParams(&self.smooth),
                false => self.ctx.SetTextRenderingParams(None),
            }
        }
    }

    pub fn draw_block(&self, t: &TextBlock, x: f32, y: f32, c: Color) {
        let mut c = c;
        if self.fog > 0.0 {
            match &*t.fog.borrow() {
                Some((b, pad)) => unsafe {
                    let sz = b.GetSize();
                    let to = rect(x - pad, y - pad, sz.width * 2.0, sz.height * 2.0);
                    self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED); // a mask can't be drawn otherwise
                    self.ctx.FillOpacityMask(b, self.paint(c.a(self.fog)), Some(&to.d2d()), None);
                    self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                },
                None => self.fog_words.borrow_mut().push((t.layout.clone(), t.w, t.h, t.fog.clone())),
            }
            if self.fog > 0.99 {
                return;
            }
            c = c.a(1.0 - self.fog);
        }
        unsafe {
            self.ctx.cast::<ID2D1RenderTarget>().unwrap().DrawTextLayout(Vector2 { X: x, Y: y }, &t.layout, self.paint(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | self.snapless())
        }
    }

    /// Text that fills with colour as it's sung: everything before letter `from` is done, and the part up to `to` is `f` of the way.
    /// Every letter is painted exactly once. Painting the lit ones over the others would thicken their edges.
    pub fn draw_sung(&self, t: &TextBlock, x: f32, y: f32, (from, to, f): (u32, u32, f32), done: Color, rest: Color) {
        let place = |at: u32, end: bool| unsafe {
            let (mut px, mut py, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            let _ = t.layout.HitTestTextPosition(at.saturating_sub(end as u32), end, &mut px, &mut py, &mut m);
            px
        };
        // the row of a wrapped line that's being sung: where it stands and how long it is
        let (mut rows, mut n) = ([DWRITE_LINE_METRICS::default(); 16], 0);
        let _ = unsafe { t.layout.GetLineMetrics(Some(&mut rows), &mut n) };
        let (mut end, mut top, mut h) = (0, 0.0, t.h);
        for r in &rows[..(n as usize).min(16)] {
            end += r.length;
            h = r.height;
            if from < end {
                break;
            }
            top += r.height;
        }
        let long = place(end.max(from + 1), true).max(1.0);
        let (x0, x1) = (place(from, false), place(to, true));
        // the soft edge starts before the row and ends behind it, and moves only forwards in between
        const SOFT: f32 = 22.0;
        let at = x0 + (x1 - x0).max(0.0) * f;
        let edge = x + at + SOFT * (at / long).min(1.0);
        let Some(b) = self.mixed(&[(0.0, done), (1.0, rest)]) else { return };
        let light = || unsafe {
            b.SetStartPoint(Vector2 { X: edge - SOFT, Y: 0.0 });
            b.SetEndPoint(Vector2 { X: edge, Y: 0.0 });
            self.ctx.cast::<ID2D1RenderTarget>().unwrap().DrawTextLayout(Vector2 { X: x, Y: y }, &t.layout, &b, self.snapless());
        };
        if n <= 1 {
            return light();
        }
        let part = |a: f32, b: f32| rect(x - 8.0, y + a, t.w + 32.0, b - a);
        if top > 0.0 {
            self.clip(part(-8.0, top));
            self.draw_block(t, x, y, done);
            self.unclip();
        }
        self.clip(part(top, top + h));
        light();
        self.unclip();
        if top + h + 1.0 < t.h {
            self.clip(part(top + h, t.h + 8.0));
            self.draw_block(t, x, y, rest);
            self.unclip();
        }
    }

    /// One line of text centred on `cy`, cut with an ellipsis at `maxw`. Returns its width.
    pub fn text(&mut self, s: &str, size: f32, weight: W, x: f32, cy: f32, maxw: f32, c: Color) -> f32 {
        if s.is_empty() || maxw <= 1.0 {
            return 0.0;
        }
        let t = self.block(s, size, weight, maxw, 1);
        self.draw_block(&t, x, cy - t.h / 2.0, c);
        t.w
    }

    pub fn text_right(&mut self, s: &str, size: f32, weight: W, right: f32, cy: f32, c: Color) {
        let w = self.width(s, size, weight);
        self.text(s, size, weight, right - w, cy, 1000.0, c);
    }

    pub fn text_mid(&mut self, s: &str, size: f32, weight: W, cx: f32, cy: f32, c: Color) {
        let w = self.width(s, size, weight);
        self.text(s, size, weight, cx - w / 2.0, cy, 1000.0, c);
    }

    pub fn width(&mut self, s: &str, size: f32, weight: W) -> f32 {
        self.block(s, size, weight, 1000.0, 1).w
    }

    // ---------- pictures ----------

    pub fn add_pic(&mut self, key: &str, p: &Pixels) {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        if p.data.len() < (p.w * p.h * 4) as usize {
            return;
        }
        unsafe {
            if let Ok(bmp) = self.ctx.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.data.as_ptr() as _), p.w * 4, &props) {
                self.pics.insert(key.to_owned(), Pic { bmp, bytes: p.data.len(), used: self.frame, born: std::time::Instant::now() });
            }
        }
    }

    pub fn has_pic(&self, key: &str) -> bool {
        self.pics.contains_key(key)
    }

    /// Draws a picture cropped to fill `r`. Returns how long ago it arrived, or None if it isn't here yet.
    pub fn pic(&mut self, key: &str, r: Rect, radius: f32, alpha: f32) -> Option<f32> {
        let radius = self.soften(radius);
        let p = self.pics.get_mut(key)?;
        p.used = self.frame;
        let born = p.born;
        unsafe {
            let sz = p.bmp.GetSize();
            let k = (r.w / sz.width).max(r.h / sz.height);
            let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.x + (r.w - sz.width * k) / 2.0, M32: r.y + (r.h - sz.height * k) / 2.0 };
            let bp = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
            let b = self.ctx.CreateBitmapBrush(&p.bmp, Some(&bp), Some(&D2D1_BRUSH_PROPERTIES { opacity: alpha, transform: m })).ok()?;
            self.rounded(r, radius, &b, None);
            if self.fog > 0.0 && alpha > 0.0 {
                match self.fogs.get(key) {
                    Some(f) => {
                        let k = r.w.max(r.h) / 32.0;
                        let m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.cx() - 16.0 * k, M32: r.cy() - 16.0 * k };
                        let b = self.ctx.CreateBitmapBrush(f, Some(&bp), Some(&D2D1_BRUSH_PROPERTIES { opacity: alpha * self.fog, transform: m })).ok()?;
                        self.rounded(r, radius, &b, None);
                    }
                    None => {
                        self.rounded(r, radius, self.paint(Color(0x282828, alpha * self.fog)), None);
                        self.fogs_wanted.push(key.to_owned());
                    }
                }
            }
        }
        Some(born.elapsed().as_secs_f32())
    }

    // ---------- icons ----------

    pub fn icon(&mut self, name: &'static str, r: Rect, c: Color) {
        let (grid, _) = crate::icons::find(name);
        if !self.icons.contains_key(name) {
            let parts = crate::icons::find(name).1.iter().filter_map(|(d, sw)| Some((self.path(d).ok()?, *sw))).collect();
            self.icons.insert(name, parts);
        }
        let k = r.w / grid;
        unsafe {
            let mut old = Matrix3x2::default();
            self.ctx.GetTransform(&mut old);
            self.ctx.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: r.x, M32: r.y });
            for (g, sw) in &self.icons[name] {
                if *sw == 0.0 {
                    self.ctx.FillGeometry(g, self.paint(c), None);
                } else {
                    self.ctx.DrawGeometry(g, self.paint(c), *sw, &self.stroke_style);
                }
            }
            self.ctx.SetTransform(&old);
        }
    }

    /// Reads the small part of SVG path syntax the icons use: M L H V C A Z, absolute.
    fn path(&self, d: &str) -> Result<ID2D1PathGeometry1> {
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
            let mut nums: Vec<f32> = vec![];
            let (mut cmd, mut open, mut at) = (' ', false, Vector2::default());
            let mut run = |cmd: char, n: &mut Vec<f32>| {
                let p = |i: usize| Vector2 { X: n[i], Y: n[i + 1] };
                match cmd {
                    'M' => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        at = p(0);
                        sink.BeginFigure(at, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    'L' => at = p(0),
                    'H' => at.X = n[0],
                    'V' => at.Y = n[0],
                    'C' => {
                        at = p(4);
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(0), point2: p(2), point3: p(4) });
                    }
                    'A' => {
                        at = p(5);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: at,
                            size: D2D_SIZE_F { width: n[0], height: n[1] },
                            rotationAngle: n[2],
                            arcSize: if n[3] != 0.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                            sweepDirection: if n[4] != 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        });
                    }
                    'Z' => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                    _ => {}
                }
                if matches!(cmd, 'L' | 'H' | 'V') {
                    sink.AddLine(at);
                }
                n.clear();
            };
            let need = |c: char| match c {
                'M' | 'L' => 2,
                'H' | 'V' => 1,
                'C' => 6,
                'A' => 7,
                _ => 0,
            };
            for tok in d.split_whitespace() {
                let first = tok.chars().next().unwrap();
                let rest = if first.is_ascii_alphabetic() {
                    cmd = first;
                    if cmd == 'Z' {
                        run('Z', &mut nums);
                    }
                    &tok[1..]
                } else {
                    tok
                };
                for v in rest.split(',').filter(|v| !v.is_empty()) {
                    nums.push(v.parse().unwrap_or(0.0));
                    if nums.len() == need(cmd) {
                        run(cmd, &mut nums);
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(g)
        }
    }
}

/// Decodes a JPEG/PNG and scales it to cover `px` pixels, so drawing it later costs nothing extra. Runs on worker threads.
pub fn decode(bytes: &[u8], px: u32) -> Result<Pixels> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let k = (px as f32 / w.min(h).max(1) as f32).min(1.0);
        let (nw, nh) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, nw, nh, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut data = vec![0u8; (nw * nh * 4) as usize];
        conv.CopyPixels(std::ptr::null(), nw * 4, &mut data)?;
        Ok(Pixels { w: nw, h: nh, data })
    }
}

/// The page colour Spotify takes from a cover: its strongest mid-tone, or grey for a colourless one.
pub fn tint(p: &Pixels) -> u32 {
    let mut bins = vec![[0f32; 4]; 25];
    for px in p.data.chunks_exact(4).step_by(3) {
        let (b, g, r) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        let hue = if mx - mn < 0.02 {
            0.0
        } else if mx == r {
            ((g - b) / (mx - mn)).rem_euclid(6.0)
        } else if mx == g {
            (b - r) / (mx - mn) + 2.0
        } else {
            (r - g) / (mx - mn) + 4.0
        };
        let grey = sat < 0.22 || mx < 0.12;
        let weight = if grey { 0.18 } else { sat * (1.0 - (mx - 0.65).abs()) };
        let bin = &mut bins[if grey { 24 } else { (hue * 4.0) as usize % 24 }];
        bin[0] += r * weight;
        bin[1] += g * weight;
        bin[2] += b * weight;
        bin[3] += weight;
    }
    let best = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    if best[3] == 0.0 {
        return 0x535353;
    }
    let (r, g, b) = (best[0] / best[3], best[1] / best[3], best[2] / best[3]);
    // bring it to the brightness Spotify uses, so white text on it stays readable
    let k = 0.60 / r.max(g).max(b).max(0.05);
    let ch = |v: f32| ((v * k).clamp(0.0, 1.0) * 255.0) as u32;
    if std::ptr::eq(best, &bins[24]) { 0x535353 } else { ch(r) << 16 | ch(g) << 8 | ch(b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How high each letter sits: letters are told apart by the dark columns between them.
    fn heights(g: &Gfx) -> Vec<f32> {
        unsafe {
            let (w, h) = g.size;
            let cpu = g.blank(w, h, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW).unwrap();
            cpu.CopyFromBitmap(None, g.offscreen.as_ref().unwrap(), None).unwrap();
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ).unwrap();
            let b = std::slice::from_raw_parts(map.bits, (map.pitch * h) as usize);
            let (mut out, mut sum, mut at) = (vec![], 0.0f32, 0.0f32);
            for x in 0..w as usize {
                let col: Vec<f32> = (0..h as usize).map(|y| b[y * map.pitch as usize + x * 4] as f32).collect();
                let light: f32 = col.iter().sum();
                if light < 30.0 {
                    if sum > 0.0 {
                        out.push(at / sum);
                    }
                    (sum, at) = (0.0, 0.0);
                    continue;
                }
                sum += light;
                at += col.iter().enumerate().map(|(y, v)| y as f32 * v).sum::<f32>();
            }
            out
        }
    }

    #[test]
    fn only_the_windows_corners_are_cut_away() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let mut g = Gfx::new().unwrap();
        g.attach_offscreen(300, 200).unwrap();
        for (radius, corner) in [(0.0, 255), (26.0, 0)] {
            (g.window, g.soft_look) = (radius, true);
            g.begin();
            g.end().unwrap();
            unsafe {
                let cpu = g.blank(300, 200, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW).unwrap();
                cpu.CopyFromBitmap(None, g.offscreen.as_ref().unwrap(), None).unwrap();
                let map = cpu.Map(D2D1_MAP_OPTIONS_READ).unwrap();
                let alpha = |x: usize, y: usize| *map.bits.add(y * map.pitch as usize + x * 4 + 3);
                for (x, y) in [(0, 0), (299, 0), (299, 199), (0, 199)] {
                    assert_eq!(alpha(x, y), corner);
                }
                for (x, y) in [(150, 0), (0, 100), (299, 100), (150, 199), (12, 12), (150, 100)] {
                    assert_eq!(alpha(x, y), 255, "{x},{y}");
                }
            }
        }
    }

    #[test]
    fn moving_letters_move_together() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let mut g = Gfx::new().unwrap();
        g.attach_offscreen(560, 80).unwrap();
        let mut at = |y: f32, on: bool| {
            g.begin();
            g.glide(on);
            let t = g.block("H a m b u r g e f o n s t", 36.0, W::Bold, 550.0, 0);
            g.draw_block(&t, 4.0, y, WHITE);
            g.end().unwrap();
            heights(&g)
        };
        for on in [false, true] {
            let still = at(10.0, on);
            let mut worst = 0.0f32;
            for step in [0.25, 0.5, 0.75] {
                let moved = at(10.0 + step, on);
                assert_eq!(moved.len(), still.len());
                worst = still.iter().zip(&moved).map(|(a, b)| (b - a - step).abs()).fold(worst, f32::max);
            }
            println!("gliding {on}: letters are off by up to {worst:.2} px");
            assert!(!on || worst < 0.2);
        }
    }
}
