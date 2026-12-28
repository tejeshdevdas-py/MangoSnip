use super::{PrintError, PrintOutcome, RenderedCrop, fit};
use std::{io, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_CANCELLED, ERROR_PRINT_CANCELLED, GlobalFree, SetLastError},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps,
            HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetBrushOrgEx,
            SetStretchBltMode, StretchDIBits, VERTRES,
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
        UI::Controls::Dialogs::{
            CommDlgExtendedError, PD_HIDEPRINTTOFILE, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC,
            PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
        },
    },
    core::w,
};

struct Dialog(PRINTDLGW);

impl Drop for Dialog {
    fn drop(&mut self) {
        // SAFETY: PrintDlgW transfers these allocations and the requested DC to us.
        unsafe {
            if !self.0.hDC.is_null() {
                DeleteDC(self.0.hDC);
            }
            for handle in [self.0.hDevMode, self.0.hDevNames] {
                if !handle.is_null() {
                    GlobalFree(handle);
                }
            }
        }
    }
}

fn failure(stage: &str) -> Result<PrintOutcome, PrintError> {
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_CANCELLED | ERROR_PRINT_CANCELLED) => Ok(PrintOutcome::Cancelled),
        Some(0) => Err(PrintError(format!("Printer failed to {stage}."))),
        _ => Err(PrintError(format!("Printer failed to {stage}. {error}"))),
    }
}

pub(super) fn print(crop: &RenderedCrop) -> Result<PrintOutcome, PrintError> {
    let mut dialog = Dialog(PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        Flags: PD_RETURNDC
            | PD_NOSELECTION
            | PD_NOPAGENUMS
            | PD_HIDEPRINTTOFILE
            | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        nMinPage: 1,
        nMaxPage: 1,
        nFromPage: 1,
        nToPage: 1,
        ..Default::default()
    });
    // SAFETY: Synchronous dialog with a live, initialized descriptor. No hooks.
    if unsafe { PrintDlgW(&mut dialog.0) } == 0 {
        return match unsafe { CommDlgExtendedError() } {
            0 => Ok(PrintOutcome::Cancelled),
            code => Err(PrintError(format!(
                "Cannot open the print dialog (0x{code:X}). Check your installed printers."
            ))),
        };
    }
    let dc = dialog.0.hDC;
    if dc.is_null() {
        return Err(PrintError("The selected printer is unavailable.".into()));
    }
    // The device origin is the top left of the printable area, excluding hard margins.
    let caps = |index: u32| unsafe { GetDeviceCaps(dc, index as i32) };
    let target = placement(
        crop.pixels.dimensions(),
        [caps(HORZRES), caps(VERTRES)],
        [caps(LOGPIXELSX), caps(LOGPIXELSY)],
    )?;
    let (bitmap, data) = dib(crop)?;
    spool(dc, target, &bitmap, &data)
}

fn dib(crop: &RenderedCrop) -> Result<(BITMAPINFO, Vec<u8>), PrintError> {
    let (width, height) = crop.pixels.dimensions();
    let mut data = Vec::new();
    data.try_reserve_exact(crop.pixels.len())
        .map_err(|_| PrintError("Insufficient memory to print this selection.".into()))?;
    data.extend_from_slice(crop.pixels.as_raw());
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2); // 32-bit BI_RGB is BGRX in memory.
    }
    let bitmap = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    Ok((bitmap, data))
}

fn placement(size: (u32, u32), page: [i32; 2], dpi: [i32; 2]) -> Result<[i32; 4], PrintError> {
    let [dx, dy] = dpi.map(f64::from);
    let rect = fit(size, f64::from(page[0]) / dx, f64::from(page[1]) / dy)?;
    let width = ((rect.width * dx).round() as i32).max(1);
    let height = ((rect.height * dy).round() as i32).max(1);
    Ok([(page[0] - width) / 2, (page[1] - height) / 2, width, height])
}

fn spool(
    dc: HDC,
    target: [i32; 4],
    bitmap: &BITMAPINFO,
    data: &[u8],
) -> Result<PrintOutcome, PrintError> {
    let doc = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: w!("MangoSnip"),
        ..Default::default()
    };
    // SAFETY: Dialog keeps the printer DC alive. The 4-byte aligned rows match
    // the DIB header and the backing store outlives the synchronous GDI calls.
    unsafe {
        SetLastError(0);
        if StartDocW(dc, &doc) <= 0 {
            return failure("start the job");
        }
        let failed = |stage| {
            let result = failure(stage);
            AbortDoc(dc);
            result
        };
        if StartPage(dc) <= 0 {
            return failed("start the page");
        }
        if !draw(dc, target, bitmap, data) {
            return failed("draw the selection");
        }
        if EndPage(dc) <= 0 || EndDoc(dc) <= 0 {
            return failed("finish the job");
        }
    }
    Ok(PrintOutcome::Printed)
}

// The caller supplies a live device context and matching bitmap and data from dib().
unsafe fn draw(dc: HDC, [x, y, w, h]: [i32; 4], bitmap: &BITMAPINFO, data: &[u8]) -> bool {
    unsafe {
        if SetStretchBltMode(dc, HALFTONE) != 0 {
            SetBrushOrgEx(dc, 0, 0, null_mut());
        }
        SetLastError(0);
        StretchDIBits(
            dc,
            x,
            y,
            w,
            h,
            0,
            0,
            bitmap.bmiHeader.biWidth,
            -bitmap.bmiHeader.biHeight,
            data.as_ptr().cast(),
            bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_per_inch_and_hairline_crops() {
        assert_eq!(
            placement((500, 500), [3600, 2400], [600, 300]).unwrap(),
            [0, 300, 3600, 1800]
        );
        assert_eq!(
            placement((1, 20000), [1000, 500], [300, 300]).unwrap(),
            [499, 0, 1, 500]
        );
        assert!(placement((1, 1), [1000, 500], [0, 300]).is_err());
    }

    #[test]
    fn gdi_draws_the_crop_upright_with_correct_red_and_blue_channels() {
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteObject, GetPixel, SelectObject,
        };
        let crop = RenderedCrop {
            pixels: image::RgbaImage::from_raw(1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap(),
        };
        let (bitmap, data) = dib(&crop).unwrap();
        // SAFETY: An in-memory DIB with no display reads, printer handles or job.
        let (drawn, top, bottom) = unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let mut bits = null_mut();
            let dest = CreateDIBSection(dc, &bitmap, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!dest.is_null());
            let previous = SelectObject(dc, dest);
            let ok = draw(dc, [0, 0, 1, 2], &bitmap, &data);
            let values = (ok, GetPixel(dc, 0, 0), GetPixel(dc, 0, 1));
            SelectObject(dc, previous);
            DeleteObject(dest);
            DeleteDC(dc);
            values
        };
        assert!(drawn);
        assert_eq!((top, bottom), (0x0000ff, 0xff0000)); // COLORREF uses 0xBBGGRR.
    }
}
