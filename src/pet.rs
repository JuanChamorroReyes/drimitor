//! Animación del usuario sobre el juego: se mueve más rápido cuanto más exigido está el PC.

use crate::config::{self, Config};
use crate::overlay::{monitor_rect, place};
use crate::sensors::Sample;
use crate::{Shared, our_window, wide};
use eframe::egui;
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::imageops::{self, FilterType};
use image::{AnimationDecoder, Frames, ImageDecoder, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Copia propia, para no depender de que el original siga en su sitio.
pub const FILE: &str = "animacion.img";
/// Lado mayor, a escala 100 %.
pub const SIZES: std::ops::RangeInclusive<f32> = 40.0..=200.0;
const MAX_BYTES: u64 = 30 << 20;
const MAX_SIDE: u32 = 2000;
/// Las animaciones más largas se quedan con menos cuadros, sin cambiar su duración.
const MAX_FRAMES: usize = 150;
const MAX_TIME: Duration = Duration::from_secs(10);
/// Tamaño al que se guardan los cuadros en memoria.
const SIDE: u32 = 256;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Follow {
    #[default]
    Busiest,
    Cpu,
    Gpu,
}

impl Follow {
    pub const ALL: [(Follow, &str); 3] =
        [(Follow::Busiest, "Lo más exigido"), (Follow::Cpu, "CPU"), (Follow::Gpu, "GPU")];

    /// De 0 (en reposo) a 1 (a tope).
    pub fn load(self, s: &Sample) -> f32 {
        let (cpu, gpu) = (s.cpu_usage.unwrap_or(0.0), s.gpu.usage.unwrap_or(0.0));
        let v = match self {
            Follow::Busiest => cpu.max(gpu),
            Follow::Cpu => cpu,
            Follow::Gpu => gpu,
        };
        (v / 100.0).clamp(0.0, 1.0) as f32
    }
}

/// Velocidad y temblor (0 a 1) según la exigencia.
fn mood(load: f32) -> (f32, f32) {
    const SPEED: [(f32, f32); 4] = [(0.0, 0.6), (0.5, 1.0), (0.85, 1.7), (1.0, 2.6)];
    let i = SPEED[1..3].iter().take_while(|p| load > p.0).count();
    let ((a, from), (b, to)) = (SPEED[i], SPEED[i + 1]);
    let speed = from + (to - from) * ((load - a) / (b - a)).clamp(0.0, 1.0);
    (speed, ((load - 0.85) / 0.15).clamp(0.0, 1.0))
}

pub struct Animation {
    pub w: u32,
    pub h: u32,
    /// Cuadros con el color premultiplicado por su transparencia.
    frames: Vec<RgbaImage>,
    /// Segundo en el que termina cada cuadro.
    ends: Vec<f32>,
}

impl Animation {
    /// Ancho y alto cuando el lado mayor mide `side`.
    pub fn fit(&self, side: f32) -> [f32; 2] {
        let k = side / self.w.max(self.h) as f32;
        [self.w as f32 * k, self.h as f32 * k]
    }

    pub fn egui_image(&self, frame: usize) -> egui::ColorImage {
        egui::ColorImage::from_rgba_premultiplied([self.w as usize, self.h as usize], &self.frames[frame])
    }
}

const HEAVY: &str = "Esa animación es demasiado pesada. Prueba con una más corta o pequeña.";
const UNREADABLE: &str = "No se pudo leer esa imagen. Usa un GIF, PNG animado o WebP.";

pub fn decode(bytes: &[u8]) -> Result<Animation, &'static str> {
    let data = Cursor::new(bytes);
    let open = |d: &dyn Fn() -> (u32, u32)| {
        let (w, h) = d();
        if w == 0 || h == 0 { Err(UNREADABLE) } else if w.max(h) > MAX_SIDE { Err(HEAVY) } else { Ok(()) }
    };
    match image::guess_format(bytes) {
        Ok(ImageFormat::Gif) => {
            let d = GifDecoder::new(data).map_err(|_| UNREADABLE)?;
            open(&|| d.dimensions())?;
            collect(d.into_frames())
        }
        Ok(ImageFormat::Png) => {
            let d = PngDecoder::new(data).map_err(|_| UNREADABLE)?;
            open(&|| d.dimensions())?;
            if !d.is_apng().unwrap_or(false) {
                return Err(STILL);
            }
            collect(d.apng().map_err(|_| UNREADABLE)?.into_frames())
        }
        Ok(ImageFormat::WebP) => {
            let d = WebPDecoder::new(data).map_err(|_| UNREADABLE)?;
            open(&|| d.dimensions())?;
            if !d.has_animation() {
                return Err(STILL);
            }
            collect(d.into_frames())
        }
        _ => Err(UNREADABLE),
    }
}

const STILL: &str = "Esa imagen no tiene movimiento. Elige un GIF, PNG o WebP animado.";

fn collect(source: Frames<'_>) -> Result<Animation, &'static str> {
    let start = Instant::now();
    let (mut frames, mut ends, mut time): (Vec<RgbaImage>, Vec<f32>, f32) = (vec![], vec![], 0.0);
    // Uno de cada `every` cuadros se conserva; los demás solo alargan el anterior.
    let mut every = 1;
    for (i, frame) in source.enumerate() {
        if start.elapsed() > MAX_TIME {
            return Err(HEAVY);
        }
        // Un final dañado no impide usar lo que ya se leyó.
        let Ok(frame) = frame else { break };
        let (ms, per) = frame.delay().numer_denom_ms();
        let seconds = ms as f32 / per.max(1) as f32 / 1000.0;
        // Igual que los navegadores: una espera casi nula significa «sin indicar».
        time += if seconds <= 0.011 { 0.1 } else { seconds.min(10.0) };
        if i % every != 0 {
            *ends.last_mut().unwrap() = time;
            continue;
        }
        let mut img = frame.into_buffer();
        for p in img.pixels_mut() {
            let a = p.0[3] as u16;
            for c in &mut p.0[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
        let big = img.width().max(img.height());
        if big > SIDE {
            let to = |v: u32| (v * SIDE / big).max(1);
            img = imageops::resize(&img, to(img.width()), to(img.height()), FilterType::Triangle);
        }
        frames.push(img);
        ends.push(time);
        if frames.len() > MAX_FRAMES {
            let mut n = 0;
            frames.retain(|_| { n += 1; n % 2 == 1 });
            ends = ends.chunks(2).map(|c| c[c.len() - 1]).collect();
            every *= 2;
        }
    }
    match frames.first() {
        None => Err(UNREADABLE),
        Some(_) if frames.len() == 1 => Err(STILL),
        Some(f) => Ok(Animation { w: f.width(), h: f.height(), frames, ends }),
    }
}

/// Por dónde va la reproducción.
#[derive(Default)]
pub struct Player {
    time: f32,
    clock: f32,
    load: f32,
    last: Option<Instant>,
}

pub struct Step {
    pub frame: usize,
    /// Desplazamiento por el temblor, de -1 a 1.
    pub shake: [f32; 2],
    pub next: Duration,
}

impl Player {
    /// Avanza hasta ahora con la exigencia dada.
    pub fn step(&mut self, a: &Animation, load: f32) -> Step {
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |l| (now - l).as_secs_f32().min(0.5));
        self.last = Some(now);
        self.advance(a, load, dt)
    }

    fn advance(&mut self, a: &Animation, load: f32, dt: f32) -> Step {
        // El ánimo cambia poco a poco, aunque el uso dé saltos.
        self.load += (load - self.load) * (1.0 - (-dt / 0.8).exp());
        let (speed, shake) = mood(self.load);
        let total = a.ends[a.ends.len() - 1];
        self.time = (self.time + dt * speed) % total;
        self.clock = (self.clock + dt) % 1000.0;
        let frame = a.ends.partition_point(|e| *e <= self.time).min(a.ends.len() - 1);
        let wait = ((a.ends[frame] - self.time) / speed).clamp(0.015, if shake > 0.0 { 0.033 } else { 0.25 });
        let t = self.clock;
        Step {
            frame,
            shake: [(t * 53.0).sin() * shake, (t * 71.0).cos() * shake],
            next: Duration::from_secs_f32(wait),
        }
    }
}

#[derive(Default)]
pub struct State {
    pub animation: Option<Arc<Animation>>,
    pub busy: bool,
    pub error: Option<&'static str>,
}

fn file() -> Option<PathBuf> {
    Some(config::dir()?.join(FILE))
}

fn read(path: &Path) -> Result<Vec<u8>, &'static str> {
    let mut bytes = vec![];
    let f = std::fs::File::open(path).map_err(|_| UNREADABLE)?;
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_BYTES { Err(HEAVY) } else { Ok(bytes) }
}

/// Usa la imagen de `path`, o pregunta cuál si no se indica.
pub fn choose(shared: &Arc<Shared>, path: Option<PathBuf>) {
    {
        let mut st = shared.pet.lock().unwrap();
        if st.busy {
            return;
        }
        (st.busy, st.error) = (true, None);
    }
    let shared = shared.clone();
    std::thread::spawn(move || {
        let result = path.or_else(ask).map(|p| {
            let bytes = read(&p)?;
            let a = decode(&bytes)?;
            if config::write(FILE, &bytes) { Ok(a) } else { Err("No se pudo guardar la animación.") }
        });
        let ok = matches!(result, Some(Ok(_)));
        {
            let mut st = shared.pet.lock().unwrap();
            st.busy = false;
            match result {
                Some(Ok(a)) => st.animation = Some(Arc::new(a)),
                Some(Err(e)) => st.error = Some(e),
                None => {}
            }
        }
        if ok {
            let cfg = {
                let mut c = shared.config.lock().unwrap();
                c.pet = true;
                c.clone()
            };
            cfg.save();
        }
        if let Some(ctx) = shared.ctx.get() {
            ctx.request_repaint();
        }
    });
}

pub fn forget(shared: &Shared) {
    *shared.pet.lock().unwrap() = State::default();
    if let Some(f) = file() {
        let _ = std::fs::remove_file(f);
    }
}

/// Ventana de Windows para elegir un archivo.
fn ask() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut name = vec![0u16; 4096];
    let filter = wide("Animaciones (GIF, PNG, WebP)\0*.gif;*.png;*.apng;*.webp\0");
    let title = wide("Elige una animación");
    let ok = unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = our_window(&wide(crate::TITLE));
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = name.as_mut_ptr();
        o.nMaxFile = name.len() as u32;
        o.lpstrTitle = title.as_ptr();
        o.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        GetOpenFileNameW(&mut o) != 0
    };
    let len = name.iter().position(|c| *c == 0)?;
    ok.then(|| std::ffi::OsString::from_wide(&name[..len]).into())
}

/// Cuadros ya a su tamaño en pantalla, listos para Windows.
struct Scaled {
    from: Arc<Animation>,
    w: i32,
    h: i32,
    frames: Vec<Vec<u32>>,
}

impl Scaled {
    fn new(from: &Arc<Animation>, w: i32, h: i32) -> Self {
        // Los dibujos pequeños de píxeles se amplían sin difuminarse.
        let filter = if w as u32 >= from.w * 3 / 2 { FilterType::Nearest } else { FilterType::Triangle };
        let frames = from.frames.iter().map(|f| {
            let bgra = |p: &image::Rgba<u8>| u32::from_be_bytes([p.0[3], p.0[0], p.0[1], p.0[2]]);
            imageops::resize(f, w as u32, h as u32, filter).pixels().map(bgra).collect()
        });
        Self { from: from.clone(), w, h, frames: frames.collect() }
    }
}

unsafe fn paint(hwnd: HWND, s: &Scaled, frame: usize, pos: POINT) {
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: s.w,
            biHeight: -s.h,
            biPlanes: 1,
            biBitCount: 32,
            ..std::mem::zeroed()
        };
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bmp.is_null() {
            let pixels = &s.frames[frame];
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
            let old = SelectObject(dc, bmp);
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let (size, origin) = (SIZE { cx: s.w, cy: s.h }, POINT { x: 0, y: 0 });
            UpdateLayeredWindow(hwnd, screen, &pos, &size, dc, &origin, 0, &bf, ULW_ALPHA);
            SelectObject(dc, old);
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
    }
}

pub fn run(shared: Arc<Shared>) {
    if let Some(a) = file().and_then(|f| read(&f).ok()).and_then(|b| decode(&b).ok()) {
        shared.pet.lock().unwrap().animation = Some(Arc::new(a));
    }
    unsafe {
        let class = wide("DrimitorPet");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1,
            null_mut(), null_mut(), wc.hInstance, null(),
        );
        if hwnd.is_null() {
            return;
        }
        let mut player = Player::default();
        let mut scaled: Option<Scaled> = None;
        let mut drawn = None;
        let mut raised = Instant::now();
        let (mut load, mut read_at) = (0.0, None::<Instant>);
        let mut msg: MSG = std::mem::zeroed();
        loop {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            let mon = shared.screen.load(Relaxed) as HMONITOR;
            let Config { pet, pet_pos, pet_size, pet_follow, .. } = shared.config.lock().unwrap().clone();
            let animation = if pet && !mon.is_null() { shared.pet.lock().unwrap().animation.clone() } else { None };
            let Some(a) = animation else {
                if drawn.take().is_some() {
                    ShowWindow(hwnd, SW_HIDE);
                    (scaled, player) = (None, Player::default());
                }
                MsgWaitForMultipleObjects(0, null(), 0, 250, QS_ALLINPUT);
                continue;
            };
            if read_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) {
                load = pet_follow.load(&shared.state.lock().unwrap().now);
                read_at = Some(Instant::now());
            }
            let (mut dx, mut dy) = (96, 96);
            GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let k = dx as f32 / 96.0;
            let [w, h] = a.fit(pet_size * k).map(|v| v.round().max(1.0) as i32);
            if scaled.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.from, &a) || (s.w, s.h) != (w, h)) {
                scaled = Some(Scaled::new(&a, w, h));
                drawn = None;
            }
            let step = player.step(&a, load);
            let mut pos = place(monitor_rect(mon), (w, h), pet_pos, k);
            pos.x += (step.shake[0] * 3.0 * k).round() as i32;
            pos.y += (step.shake[1] * 3.0 * k).round() as i32;
            let key = (step.frame, pos.x, pos.y);
            if drawn != Some(key) && let Some(s) = &scaled {
                let first = drawn.is_none();
                paint(hwnd, s, step.frame, pos);
                drawn = Some(key);
                // Reafirma la posición de vez en cuando, como el overlay.
                if first || raised.elapsed() > Duration::from_millis(250) {
                    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
                    raised = Instant::now();
                }
            }
            MsgWaitForMultipleObjects(0, null(), 0, step.next.as_millis() as u32, QS_ALLINPUT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba};

    /// GIF con fondo transparente y un cuadro rojo que avanza.
    fn gif(frames: u32, side: u32, ms: u32) -> Vec<u8> {
        let mut out = vec![];
        let mut e = GifEncoder::new(&mut out);
        for i in 0..frames {
            let red = |x: u32, _| if x == i % side { Rgba([255, 0, 0, 255]) } else { Rgba([0; 4]) };
            let img = RgbaImage::from_fn(side, side, red);
            e.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
        }
        drop(e);
        out
    }

    #[test]
    fn gif_keeps_transparency_and_timing() {
        let a = decode(&gif(4, 8, 50)).unwrap();
        assert_eq!((a.w, a.h, a.frames.len()), (8, 8, 4));
        assert!((a.ends[3] - 0.2).abs() < 1e-3);
        assert_eq!(a.frames[2].get_pixel(2, 0).0, [255, 0, 0, 255]);
        assert_eq!(a.frames[2].get_pixel(3, 0).0, [0; 4]);
        let s = Scaled::new(&Arc::new(a), 16, 16);
        assert_eq!((s.frames[1][2], s.frames[1][0]), (0xFFFF_0000, 0));
    }

    #[test]
    fn long_or_large_animations_are_reduced() {
        let a = decode(&gif(400, 8, 20)).unwrap();
        assert!(a.frames.len() <= MAX_FRAMES && a.frames.len() == a.ends.len());
        assert!((a.ends[a.ends.len() - 1] - 8.0).abs() < 0.01, "{:?}", a.ends.last());
        assert!(a.ends.windows(2).all(|w| w[0] < w[1]));
        let a = decode(&gif(2, 600, 50)).unwrap();
        assert_eq!((a.w, a.h), (SIDE, SIDE));
    }

    #[test]
    fn bad_files_are_rejected() {
        assert_eq!(decode(b"no es una imagen").err(), Some(UNREADABLE));
        assert_eq!(decode(&gif(1, 8, 50)).err(), Some(STILL));
        assert_eq!(decode(include_bytes!("../assets/logo-small.png")).err(), Some(STILL));
        // Cortado en cualquier punto, nunca falla de otra forma.
        let whole = gif(3, 8, 50);
        for n in 0..whole.len() {
            let _ = decode(&whole[..n]);
        }
    }

    #[test]
    fn faster_when_busier() {
        let a = decode(&gif(8, 8, 50)).unwrap();
        let run = |load| {
            let mut p = Player { load, ..Default::default() };
            let (mut changes, mut last, mut shaken) = (0, 0, false);
            for _ in 0..600 {
                let s = p.advance(&a, load, 0.005);
                changes += (s.frame != last) as u32;
                last = s.frame;
                shaken |= s.shake != [0.0; 2];
            }
            (changes, shaken)
        };
        let [calm, normal, busy, full] = [0.0, 0.5, 0.8, 1.0].map(run);
        // 3 segundos a 20 cuadros por segundo.
        assert!((58..=61).contains(&normal.0), "{normal:?}");
        assert!(calm.0 < normal.0 && normal.0 < busy.0 && busy.0 < full.0);
        assert_eq!([calm.1, normal.1, busy.1, full.1], [false, false, false, true]);
    }
}
