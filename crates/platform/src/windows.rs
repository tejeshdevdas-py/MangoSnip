//! Native-pixel capture on a per-monitor DPI-aware worker thread.
use std::ptr::{null, null_mut};

use editor::{Frame, FrameSet, Rect};
use image::RgbaImage;
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, GetLastError, LPARAM, RECT, SetLastError},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush,
        GetDC, HBITMAP, HDC, HGDIOBJ, HMONITOR, NOMIRRORBITMAP, ReleaseDC, SRCCOPY, SelectObject,
    },
    UI::HiDpi::{
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        SetThreadDpiAwarenessContext,
    },
};

use crate::CaptureError;

const MAX_DISPLAYS: usize = 64;
const MAX_PIXELS: u64 = 128 * 1024 * 1024; // 512 MiB of RGBA across the desktop

pub(crate) fn capture() -> Result<FrameSet, CaptureError> {
    let desktop = Desktop::open()?;
    let displays = layout()?;
    validate_layout(&displays)?;
    let result = capture_frames(desktop.screen, &displays);
    // A disconnect may itself cause the blit to fail. Check the layout even
    // on that path so a stale request is cancelled consistently.
    if layout()? != displays {
        return Err(CaptureError::Cancelled);
    }
    result
}

fn capture_frames(screen: HDC, displays: &[Display]) -> Result<FrameSet, CaptureError> {
    // Allocate before reading the screen and convert after the last blit to
    // minimize time between displays. No overlay exists until this completes.
    let bitmaps = displays
        .iter()
        .map(|&display| Dib::new(screen, display))
        .collect::<Result<Vec<_>, _>>()?;
    for (bitmap, display) in bitmaps.iter().zip(displays) {
        bitmap.copy_from(screen, display.left, display.top)?;
    }
    let mut frames = Vec::with_capacity(displays.len());
    for (bitmap, display) in bitmaps.into_iter().zip(displays) {
        let bounds = Rect::new(display.left, display.top, display.right, display.bottom);
        frames.push(Frame::new(bounds, bitmap.into_rgba()?)?);
    }
    Ok(FrameSet::new(frames)?)
}

fn last_error(operation: &str) -> CaptureError {
    // SAFETY: the error code belongs to the calling thread.
    match unsafe { GetLastError() } {
        ERROR_ACCESS_DENIED => CaptureError::Denied,
        ERROR_CANCELLED => CaptureError::Cancelled,
        0 => CaptureError::Failed(format!("{operation} failed")),
        code => CaptureError::Failed(format!("{operation} failed with Windows error {code}")),
    }
}

struct Desktop {
    previous_dpi: DPI_AWARENESS_CONTEXT,
    screen: HDC,
}

impl Desktop {
    fn open() -> Result<Self, CaptureError> {
        // SAFETY: only changes this thread. The guard restores it even on GetDC failure.
        unsafe {
            let previous_dpi =
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if previous_dpi.is_null() {
                return Err(CaptureError::Unavailable(
                    "Per-monitor DPI awareness is unavailable".into(),
                ));
            }
            SetLastError(0);
            let desktop = Self {
                previous_dpi,
                screen: GetDC(null_mut()),
            };
            if desktop.screen.is_null() {
                return Err(last_error("GetDC"));
            }
            Ok(desktop)
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: the screen DC and DPI context were acquired on this thread.
        unsafe {
            if !self.screen.is_null() {
                ReleaseDC(null_mut(), self.screen);
            }
            SetThreadDpiAwarenessContext(self.previous_dpi);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Display {
    id: usize,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Display {
    fn size(self) -> Result<(i32, i32), CaptureError> {
        let width = self.right.saturating_sub(self.left);
        let height = self.bottom.saturating_sub(self.top);
        if !(1..=32768).contains(&width)
            || !(1..=32768).contains(&height)
            || width as u64 * height as u64 > MAX_PIXELS
        {
            return Err(CaptureError::Unavailable(
                "Invalid or oversized monitor".into(),
            ));
        }
        Ok((width, height))
    }
}

fn validate_layout(displays: &[Display]) -> Result<(), CaptureError> {
    if displays.is_empty() {
        return Err(CaptureError::Unavailable("No display is connected".into()));
    }
    let mut total = 0u64;
    for &display in displays {
        let (width, height) = display.size()?;
        total += width as u64 * height as u64;
        if total > MAX_PIXELS {
            return Err(CaptureError::Unavailable(
                "Desktop is too large to capture".into(),
            ));
        }
    }
    Ok(())
}

fn layout() -> Result<Vec<Display>, CaptureError> {
    unsafe extern "system" fn collect(id: HMONITOR, _: HDC, rect: *mut RECT, data: LPARAM) -> i32 {
        // SAFETY: enumeration is synchronous and passes our exclusive Vec pointer
        // and a valid virtual-screen rectangle for the duration of this call.
        let displays = unsafe { &mut *(data as *mut Vec<Display>) };
        if displays.len() >= MAX_DISPLAYS || rect.is_null() {
            return 0;
        }
        let RECT {
            left,
            top,
            right,
            bottom,
        } = unsafe { *rect };
        displays.push(Display {
            id: id as usize,
            left,
            top,
            right,
            bottom,
        });
        1
    }
    // Reserve all slots so the callback never allocates across the FFI boundary.
    let mut displays = Vec::with_capacity(MAX_DISPLAYS);
    let data = (&raw mut displays) as LPARAM;
    // SAFETY: null DC and clipping region request full virtual-screen coordinates.
    unsafe {
        SetLastError(0);
        if EnumDisplayMonitors(null_mut(), null(), Some(collect), data) == 0 {
            return Err(last_error("EnumDisplayMonitors"));
        }
    }
    displays.sort_unstable();
    Ok(displays)
}

/// A top-down, 32-bit bitmap selected into its own memory DC.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Dib {
    fn new(source: HDC, display: Display) -> Result<Self, CaptureError> {
        let (width, height) = display.size()?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the source DC is live or null. Windows owns the DIB allocation
        // until DeleteObject. Drop handles each partially constructed state.
        unsafe {
            SetLastError(0);
            let mut dib = Self {
                dc: CreateCompatibleDC(source),
                bitmap: null_mut(),
                previous: null_mut(),
                bits: null_mut(),
                width,
                height,
            };
            if dib.dc.is_null() {
                return Err(last_error("CreateCompatibleDC"));
            }
            let mut bits = null_mut();
            dib.bitmap = CreateDIBSection(dib.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.bitmap.is_null() || bits.is_null() {
                return Err(last_error("CreateDIBSection"));
            }
            dib.bits = bits.cast();
            dib.previous = SelectObject(dib.dc, dib.bitmap);
            if dib.previous.is_null() {
                return Err(last_error("SelectObject"));
            }
            Ok(dib)
        }
    }

    fn copy_from(&self, source: HDC, x: i32, y: i32) -> Result<(), CaptureError> {
        // SAFETY: source and target DCs remain live and the transfer exactly
        // covers the target bitmap. Source origins can be negative.
        unsafe {
            SetLastError(0);
            if BitBlt(
                self.dc,
                0,
                0,
                self.width,
                self.height,
                source,
                x,
                y,
                SRCCOPY | CAPTUREBLT | NOMIRRORBITMAP,
            ) == 0
            {
                return Err(last_error("BitBlt"));
            }
        }
        Ok(())
    }

    fn into_rgba(self) -> Result<RgbaImage, CaptureError> {
        let count = self.width as usize * self.height as usize;
        // SAFETY: GdiFlush synchronizes access to the DIB. A 32-bit BI_RGB
        // row has exactly width * 4 bytes, already DWORD-aligned. The bitmap
        // owns the storage until the conversion finishes.
        let bgrx = unsafe {
            if GdiFlush() == 0 {
                return Err(CaptureError::Failed(
                    "GDI could not finish the capture".into(),
                ));
            }
            std::slice::from_raw_parts(self.bits.cast::<[u8; 4]>(), count)
        };
        RgbaImage::from_raw(self.width as u32, self.height as u32, opaque_rgba(bgrx)?)
            .ok_or_else(|| CaptureError::Failed("Invalid bitmap dimensions".into()))
    }
}

fn opaque_rgba(bgrx: &[[u8; 4]]) -> Result<Vec<u8>, CaptureError> {
    let count = bgrx.len();
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(count)
        .map_err(|_| CaptureError::Failed("Insufficient memory for the screenshot".into()))?;
    // Swizzle during the copy. Read BBGGRRXX as a word, discard GDI's reserved
    // byte, then store FFBBGGRR in little-endian order (R, G, B, 255).
    let convert = |p| ((u32::from_be_bytes(p) >> 8) | 0xff00_0000).to_le_bytes();
    // At 1080p and above, split the first write to the output pages across
    // at most four cores. Smaller images don't justify starting extra threads.
    if count >= 2_000_000
        && let Ok(cores) = std::thread::available_parallelism()
        && cores.get() > 1
    {
        let chunk = count.div_ceil(cores.get().min(4));
        let target = &mut pixels.spare_capacity_mut()[..count];
        let copy = |dst: &mut [std::mem::MaybeUninit<[u8; 4]>], src: &[[u8; 4]]| {
            assert_eq!(dst.len(), src.len());
            for (dst, &src) in dst.iter_mut().zip(src) {
                dst.write(convert(src));
            }
        };
        let copied = std::thread::scope(|scope| -> std::io::Result<()> {
            let mut chunks = target.chunks_mut(chunk).zip(bgrx.chunks(chunk));
            let (own, source) = chunks.next().unwrap();
            for (dst, src) in chunks {
                std::thread::Builder::new().spawn_scoped(scope, move || copy(dst, src))?;
            }
            copy(own, source);
            Ok(())
        });
        if copied.is_ok() {
            // SAFETY: equal-sized slices split at identical offsets. Every
            // worker finished and wrote all of its disjoint output chunk.
            unsafe { pixels.set_len(count) };
            return Ok(pixels.into_flattened());
        }
        // Failure to start a worker leaves length zero. Retry the whole
        // conversion on this thread after all successful workers joined.
    }
    pixels.extend(bgrx.iter().copied().map(convert));
    Ok(pixels.into_flattened())
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: restore the stock bitmap and destroy the owning memory DC
        // before freeing the DIB. No other DC selects this bitmap.
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.dc, self.previous);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_entire_layout_before_allocating() {
        let left = Display {
            id: 1,
            left: -3840,
            top: -1080,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(left.size().unwrap(), (3840, 2160));
        assert!(validate_layout(&[left]).is_ok());
        assert!(validate_layout(&[]).is_err());
        assert!(
            validate_layout(&[Display {
                right: -3840,
                ..left
            }])
            .is_err()
        );
        assert!(
            validate_layout(&[Display {
                left: i32::MIN,
                right: i32::MAX,
                ..left
            }])
            .is_err()
        );
        let huge = Display {
            left: 0,
            top: 0,
            right: 8192,
            bottom: 8192,
            ..left
        };
        assert!(validate_layout(&[huge]).is_ok());
        assert!(validate_layout(&[huge, huge, huge]).is_err());
    }

    #[test]
    fn permission_errors_do_not_affect_later_attempts() {
        // SAFETY: the last error is thread-local and cleared before this test exits.
        unsafe {
            SetLastError(ERROR_ACCESS_DENIED);
            assert!(matches!(last_error("BitBlt"), CaptureError::Denied));
            SetLastError(ERROR_CANCELLED);
            assert!(matches!(last_error("BitBlt"), CaptureError::Cancelled));
            SetLastError(0);
            assert!(matches!(last_error("BitBlt"), CaptureError::Failed(_)));
        }
    }

    #[test]
    fn converts_every_reserved_value_and_odd_pixel_counts() {
        let mut source: Vec<_> = (0..=u8::MAX).map(|x| [x, x ^ 0x55, !x, x]).collect();
        source.push([0x00, 0x80, 0xff, 0x00]);
        let expected: Vec<_> = source
            .iter()
            .flat_map(|&[b, g, r, _]| [r, g, b, 255])
            .collect();
        assert_eq!(opaque_rgba(&source).unwrap(), expected);
    }

    #[test]
    fn large_conversion_preserves_every_pixel_across_uneven_chunks() {
        let source: Vec<_> = (0..2_000_003_u32)
            .map(|i| i.wrapping_mul(3_981_218_125).to_le_bytes())
            .collect();
        let actual = opaque_rgba(&source).unwrap();
        assert_eq!(actual.len(), 4 * source.len());
        for (&[b, g, r, _], pixel) in source.iter().zip(actual.as_chunks::<4>().0) {
            assert_eq!(*pixel, [r, g, b, 255]);
        }
    }

    #[test]
    fn memory_dc_copies_top_down_opaque_rgba() {
        // Neither DC acquires the desktop. Every source pixel is synthetic.
        let area = Display {
            id: 1,
            left: 0,
            top: 0,
            right: 2,
            bottom: 2,
        };
        let source = Dib::new(null_mut(), area).unwrap();
        let data = [1u8, 2, 3, 0, 4, 5, 6, 9, 7, 8, 9, 255, 0, 33, 99, 2];
        // SAFETY: this 2x2 32-bit DIB is 16 bytes with no pending writes.
        unsafe {
            source
                .bits
                .copy_from_nonoverlapping(data.as_ptr(), data.len())
        };
        let target = Dib::new(source.dc, area).unwrap();
        target.copy_from(source.dc, 0, 0).unwrap();
        let pixels = target.into_rgba().unwrap();
        assert_eq!(pixels.dimensions(), (2, 2));
        assert_eq!(
            pixels.into_raw(),
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 99, 33, 0, 255]
        );
    }

    #[test]
    #[ignore = "Reads the interactive Windows desktop once into memory. Run only with consent."]
    fn live_desktop_capture() {
        let _frames = capture().expect("Windows desktop capture failed");
    }
}
