//! Single-page printing. Only the flattened selection crosses the native boundary.
use editor::RenderedCrop;

#[cfg(target_os = "linux")]
mod gtk;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(test, target_os = "linux"))]
mod pdf;
#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrintOutcome {
    /// The print system accepted the job. Physical delivery is asynchronous.
    Printed,
    Cancelled,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PrintError(String);

/// Run on the main thread. The dialog owns no editor state and may be cancelled.
pub fn print(crop: &RenderedCrop) -> Result<PrintOutcome, PrintError> {
    if crop.pixels.width() == 0 || crop.pixels.height() == 0 {
        return Err(PrintError("Select an area before printing.".into()));
    }
    // The native APIs use signed 32-bit dimensions and byte strides.
    if crop.pixels.width() > i32::MAX as u32 / 4 || crop.pixels.height() > i32::MAX as u32 {
        return Err(PrintError("This selection is too large to print.".into()));
    }
    #[cfg(windows)]
    return windows::print(crop);
    #[cfg(target_os = "linux")]
    return linux::print(crop);
    #[cfg(target_os = "macos")]
    return macos::print(crop);
}

#[derive(Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Use physical units on both axes to preserve aspect on non-square printer dots.
fn fit((w, h): (u32, u32), width: f64, height: f64) -> Result<Rect, PrintError> {
    if w == 0
        || h == 0
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return Err(PrintError(
            "No printable area. Check paper size and margins.".into(),
        ));
    }
    let scale = (width / f64::from(w)).min(height / f64::from(h));
    let (w, h) = (f64::from(w) * scale, f64::from(h) * scale);
    Ok(Rect {
        x: (width - w) * 0.5,
        y: (height - h) * 0.5,
        width: w,
        height: h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_orientations_fit_centered_on_one_printable_page() {
        assert_eq!(
            fit((1600, 900), 560.0, 720.0).unwrap(),
            Rect {
                x: 0.0,
                y: 202.5,
                width: 560.0,
                height: 315.0
            }
        );
        assert_eq!(
            fit((900, 1600), 720.0, 560.0).unwrap(),
            Rect {
                x: 202.5,
                y: 0.0,
                width: 315.0,
                height: 560.0
            }
        );
    }

    #[test]
    fn invalid_geometry_is_rejected_before_spooling() {
        for side in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(fit((100, 100), side, 400.0).is_err());
            assert!(fit((100, 100), 400.0, side).is_err());
        }
        assert!(fit((0, 100), 400.0, 400.0).is_err());
        assert!(fit((100, 0), 400.0, 400.0).is_err());
    }
}
