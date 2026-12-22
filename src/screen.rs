//! Small pictures of the screen.
//!
//! Windows hands over what is on the screen as a picture on the graphics card. That makes it smaller there: on a 4K
//! screen every 16 x 16 pixels become one. Only the small picture comes to the processor. Windows also tells when
//! nothing has changed, and then there is nothing to do at all.

use std::time::Duration;

use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_MODE_ROTATION,
    DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1,
    IDXGIFactory1, IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::core::Interface;

use crate::ambient::Picture;
use crate::color::Rgb;
use crate::monitor::Monitor;

/// The small picture has at least this many rows, which is ten for each row of fields.
const ROWS: u32 = 90;

/// A monitor whose pictures this program gets.
pub struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pictures: IDXGIOutputDuplication,
    /// Whether the latest picture has not been given back yet.
    holding: bool,
    shrinker: Option<Shrinker>,
    white: f32,
}

/// Why there are no pictures.
pub enum Trouble {
    /// Windows does not show the desktop to anybody at the moment, because the PC is locked or asks for permission.
    Hidden,
    /// Something else is on the screen now, such as another resolution, and a new start is needed.
    Changed,
    Other(String),
}

impl Trouble {
    /// What to say about it. The first two are nothing to talk about.
    pub fn text(self) -> Option<String> {
        match self {
            Self::Hidden | Self::Changed => None,
            Self::Other(text) => Some(text),
        }
    }
}

impl From<windows::core::Error> for Trouble {
    fn from(error: windows::core::Error) -> Self {
        match error.code() {
            E_ACCESSDENIED | DXGI_ERROR_ACCESS_LOST => Self::Changed,
            _ => Self::Other(format!("Could not copy the screen: {}", error.message())),
        }
    }
}

impl Screen {
    pub fn new(monitor: &Monitor) -> Result<Self, Trouble> {
        // All that follows would fail too, but it takes a lot more time.
        if !is_desktop_visible() {
            return Err(Trouble::Hidden);
        }
        // Windows only hands over the pixels as they are to threads that know about its scaling.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let found = find(monitor)?;
        let (adapter, output) = found.ok_or_else(|| Trouble::Other(format!("{} shows no picture", monitor.name)))?;
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (Some(device), Some(context)) = (device, context) else {
            return Err(Trouble::Other("The graphics card gave no device".into()));
        };
        // The screen has the second kind of pixels in HDR.
        let formats = [DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT];
        let pictures = unsafe { output.DuplicateOutput1(&device, 0, &formats)? };
        Ok(Self { device, context, pictures, holding: false, shrinker: None, white: monitor.white })
    }

    /// Takes the next picture, or returns `false` if nothing changes on the screen for so long.
    pub fn next(&mut self, patience: Duration, small: &mut Picture) -> Result<bool, Trouble> {
        // Until it is given back, Windows does not work on another one.
        if std::mem::take(&mut self.holding) {
            unsafe { self.pictures.ReleaseFrame()? };
        }
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut picture: Option<IDXGIResource> = None;
        match unsafe { self.pictures.AcquireNextFrame(patience.as_millis() as u32, &mut info, &mut picture) } {
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
            result => result?,
        }
        self.holding = true;
        // Without a time only the mouse pointer moved, and that is not in the picture.
        let Some(picture) = picture.filter(|_| info.LastPresentTime != 0) else { return Ok(false) };
        let picture: ID3D11Texture2D = picture.cast()?;

        let shrinker = match &mut self.shrinker {
            Some(shrinker) => shrinker,
            none => {
                let rotation = unsafe { self.pictures.GetDesc() }.Rotation;
                none.insert(Shrinker::new(&self.device, &picture, rotation, self.white)?)
            }
        };
        shrinker.shrink(&self.context, &picture, small)?;
        Ok(true)
    }
}

/// Whether the user's desktop is on the screen, and not the one where Windows asks for a password or for permission.
fn is_desktop_visible() -> bool {
    unsafe {
        let desktop = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS);
        desktop.map(|desktop| _ = CloseDesktop(desktop)).is_ok()
    }
}

/// The monitor for DirectX, and the graphics card that it is connected to.
fn find(monitor: &Monitor) -> windows::core::Result<Option<(IDXGIAdapter1, IDXGIOutput5)>> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    for adapter in (0..).map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok()) {
        for output in (0..).map_while(|index| unsafe { adapter.EnumOutputs(index) }.ok()) {
            let name = unsafe { output.GetDesc()? }.DeviceName;
            if name.starts_with(&monitor.device.encode_utf16().chain([0]).collect::<Vec<u16>>()) {
                return Ok(Some((adapter, output.cast()?)));
            }
        }
    }
    Ok(None)
}

/// Makes pictures smaller.
struct Shrinker {
    /// The whole picture on the graphics card, followed by ones of half the size, a quarter and so on.
    sizes: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    /// Which of these is small enough.
    level: u32,
    /// A copy of that one, which the processor can read.
    small: ID3D11Texture2D,
    width: usize,
    height: usize,
    pixels: Pixels,
    rotation: DXGI_MODE_ROTATION,
}

impl Shrinker {
    fn new(
        device: &ID3D11Device,
        picture: &ID3D11Texture2D,
        rotation: DXGI_MODE_ROTATION,
        white: f32,
    ) -> windows::core::Result<Self> {
        let mut whole = D3D11_TEXTURE2D_DESC::default();
        unsafe { picture.GetDesc(&mut whole) };
        let level = (0..).take_while(|level| whole.Width.min(whole.Height) >> level >= ROWS).last().unwrap_or(0);
        let texture = |description: D3D11_TEXTURE2D_DESC| {
            let mut texture = None;
            unsafe { device.CreateTexture2D(&description, None, Some(&mut texture))? };
            Ok::<_, windows::core::Error>(texture.expect("there is a texture if there was no error"))
        };
        let sizes = texture(D3D11_TEXTURE2D_DESC {
            Width: whole.Width,
            Height: whole.Height,
            MipLevels: level + 1,
            ArraySize: 1,
            Format: whole.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        })?;
        let mut view = None;
        unsafe { device.CreateShaderResourceView(&sizes, None, Some(&mut view))? };
        let (width, height) = (whole.Width >> level, whole.Height >> level);
        let small = texture(D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: whole.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        })?;
        Ok(Self {
            sizes,
            view: view.expect("there is a view if there was no error"),
            level,
            small,
            width: width as usize,
            height: height as usize,
            pixels: Pixels::new(whole.Format, white),
            rotation,
        })
    }

    fn shrink(
        &self,
        context: &ID3D11DeviceContext,
        picture: &ID3D11Texture2D,
        result: &mut Picture,
    ) -> windows::core::Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            context.CopySubresourceRegion(&self.sizes, 0, 0, 0, 0, picture, 0, None);
            context.GenerateMips(&self.view);
            context.CopySubresourceRegion(&self.small, 0, 0, 0, 0, &self.sizes, self.level, None);
            // This waits for the graphics card.
            context.Map(&self.small, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let size = mapped.RowPitch as usize * (self.height - 1) + self.width * self.pixels.size();
            let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), size);
            let rows = bytes.chunks(mapped.RowPitch as usize);
            result.pixels.clear();
            for row in rows {
                self.pixels.read(&row[..self.width * self.pixels.size()], &mut result.pixels);
            }
            context.Unmap(&self.small, 0);
        }
        (result.width, result.height) = (self.width, self.height);
        turn(result, self.rotation);
        Ok(())
    }
}

/// What a pixel of the screen looks like in memory.
enum Pixels {
    /// Blue, green, red and an unused byte.
    Bytes,
    /// Red, green, blue and an unused number of 16 bits, which are proportional to the light. This has the channel's
    /// value on an ordinary screen for every such number.
    Light(Box<[u8]>),
}

impl Pixels {
    fn new(format: DXGI_FORMAT, white: f32) -> Self {
        if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
            Self::Light((0..=u16::MAX).map(|bits| channel(half(bits) / white)).collect())
        } else {
            Self::Bytes
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::Bytes => 4,
            Self::Light(_) => 8,
        }
    }

    fn read(&self, row: &[u8], pixels: &mut Vec<Rgb>) {
        match self {
            Self::Bytes => pixels.extend(row.as_chunks().0.iter().map(|&[b, g, r, _]| Rgb([r, g, b]))),
            Self::Light(channels) => pixels.extend(row.as_chunks::<8>().0.iter().map(|pixel| {
                let channel = |at: usize| channels[usize::from(u16::from_le_bytes([pixel[at], pixel[at + 1]]))];
                Rgb([channel(0), channel(2), channel(4)])
            })),
        }
    }
}

/// A number of 16 bits.
fn half(bits: u16) -> f32 {
    let (exponent, fraction) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023) / 1024.0);
    let size = match exponent {
        0 => fraction * 2f32.powi(-14),
        31 => f32::INFINITY,
        _ => (1.0 + fraction) * 2f32.powi(exponent - 15),
    };
    if bits >> 15 == 0 { size } else { -size }
}

/// The value from 0 to 255 for an amount of light from 0 to 1, by the curve that ordinary screens have.
fn channel(light: f32) -> u8 {
    let light = light.clamp(0.0, 1.0);
    let value = if light <= 0.003_130_8 { 12.92 * light } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
    (255.0 * value).round() as u8
}

/// Turns a picture upright. Windows gives it as the monitor shows it, also if that is on its side.
fn turn(picture: &mut Picture, rotation: DXGI_MODE_ROTATION) {
    let (width, height) = (picture.width, picture.height);
    let (new_width, new_height) = match rotation {
        DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270 => (height, width),
        DXGI_MODE_ROTATION_ROTATE180 => (width, height),
        _ => return,
    };
    let pixel = |x: usize, y: usize| {
        let (x, y) = match rotation {
            DXGI_MODE_ROTATION_ROTATE90 => (y, height - 1 - x),
            DXGI_MODE_ROTATION_ROTATE180 => (width - 1 - x, height - 1 - y),
            _ => (width - 1 - y, x),
        };
        picture.pixels[y * width + x]
    };
    let pixels = (0..new_height).flat_map(|y| (0..new_width).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect();
    *picture = Picture { width: new_width, height: new_height, pixels };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_becomes_ordinary_colors() {
        assert_eq!([0x0000, 0x3c00, 0x3800, 0xbc00, 0x4900].map(half), [0.0, 1.0, 0.5, -1.0, 10.0]);
        assert_eq!([-1.0, 0.0, 0.5, 1.0, 20.0].map(channel), [0, 0, 188, 255, 255]);
        // White at 240 nits is three times what HDR calls 1.
        let Pixels::Light(channels) = Pixels::new(DXGI_FORMAT_R16G16B16A16_FLOAT, 3.0) else { panic!() };
        assert_eq!(channels[0x4200], 255);
        assert_eq!(channels[0x3e00], 188);
    }

    #[test]
    fn pictures_are_turned_upright() {
        // Three wide and two high.
        let picture = |numbers: &[u8], width, height| {
            let pixels = numbers.iter().map(|number| Rgb([*number; 3])).collect();
            Picture { width, height, pixels }
        };
        let turned = |rotation| {
            let mut picture = picture(&[1, 2, 3, 4, 5, 6], 3, 2);
            turn(&mut picture, rotation);
            picture
        };
        assert_eq!(turned(DXGI_MODE_ROTATION(1)), picture(&[1, 2, 3, 4, 5, 6], 3, 2));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE90), picture(&[4, 1, 5, 2, 6, 3], 2, 3));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE180), picture(&[6, 5, 4, 3, 2, 1], 3, 2));
        assert_eq!(turned(DXGI_MODE_ROTATION_ROTATE270), picture(&[3, 6, 2, 5, 1, 4], 2, 3));
    }
}
