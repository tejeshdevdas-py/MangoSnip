//! One ScreenCaptureKit still per desktop display, requested together on macOS 14+.
use crate::{Cancellation, CaptureError};
use block2::RcBlock;
use editor::{Frame, FrameSet, Rect};
use image::RgbaImage;
use objc2::{AnyThread, available, rc::autoreleasepool};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize, Type};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDirectDisplayID, CGDisplayBounds,
    CGDisplayIsActive, CGDisplayMirrorsDisplay, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
    SCStreamErrorCode, SCStreamErrorDomain,
};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

const MAX_PIXELS: usize = 128 * 1024 * 1024; // 512 MiB of RGBA across the desktop.

struct Pending {
    display: CGDirectDisplayID,
    layout: CGRect,
    bounds: Rect,
    image: mpsc::Receiver<Result<CFRetained<CGImage>, CaptureError>>,
}

pub(crate) fn capture(token: &Cancellation) -> Result<FrameSet, CaptureError> {
    if !available!(macos = 14.0) {
        return Err(CaptureError::Unavailable(
            "Screen capture requires macOS 14 or later".into(),
        ));
    }
    autoreleasepool(|_| {
        token.authorize(|| CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess())?;

        // Prompt time doesn't count against the framework's deadline. A late enumeration
        // must never start taking screenshots after this worker has returned.
        let deadline = Instant::now() + Duration::from_secs(30);
        let (tx, rx) = mpsc::channel();
        let owner = Arc::new(tx);
        let sender = Arc::downgrade(&owner);
        let callback_token = token.clone();
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                let Some(tx) = sender.upgrade() else { return };
                // SAFETY: ScreenCaptureKit lends both nullable objects during this callback.
                let result = unsafe { reply(content.as_ref(), error.as_ref()) };
                let _ = tx.send(result.and_then(|content| {
                    callback_token.check()?;
                    request_displays(content, &callback_token, deadline)
                }));
            },
        );
        // SAFETY: The escaping block owns its thread-safe captures. Objective-C objects
        // stay on the callback thread, apart from immutable, retained CGImages.
        token.check()?;
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
        let requests = receive(&rx, deadline)?;
        let mut remaining = MAX_PIXELS;
        let frames = requests
            .iter()
            .map(|request| {
                let image = receive(&request.image, deadline)?;
                token.check()?;
                Ok(Frame::new(request.bounds, rgba(&image, &mut remaining)?)?)
            })
            .collect::<Result<Vec<_>, CaptureError>>();
        // A disappearing display can fail its callback. Prefer cancellation on
        // that path as well, so an unplug never leaves a partial overlay.
        if requests.iter().any(|r| {
            !CGDisplayIsActive(r.display)
                || CGDisplayMirrorsDisplay(r.display) != 0
                || CGDisplayBounds(r.display) != r.layout
        }) {
            return Err(CaptureError::Cancelled);
        }
        Ok(FrameSet::new(frames?)?)
    })
}

fn receive<T>(
    rx: &mpsc::Receiver<Result<T, CaptureError>>,
    deadline: Instant,
) -> Result<T, CaptureError> {
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|error| CaptureError::Failed(format!("ScreenCaptureKit: {error}")))?
}

fn reply<'a, T>(value: Option<&'a T>, error: Option<&NSError>) -> Result<&'a T, CaptureError> {
    if let Some(error) = error {
        return Err(failure(error));
    }
    value.ok_or_else(|| CaptureError::Failed("ScreenCaptureKit returned no content".into()))
}

fn failure(error: &NSError) -> CaptureError {
    // SAFETY: This immutable framework constant is available on macOS 14.
    if &*error.domain() == unsafe { SCStreamErrorDomain } {
        match SCStreamErrorCode(error.code()) {
            SCStreamErrorCode::UserDeclined => return CaptureError::Denied,
            SCStreamErrorCode::UserStopped
            | SCStreamErrorCode::NoCaptureSource
            | SCStreamErrorCode::SystemStoppedStream => return CaptureError::Cancelled,
            SCStreamErrorCode::MissingEntitlements => {
                return CaptureError::Unavailable(error.localizedDescription().to_string());
            }
            _ => {}
        }
    }
    CaptureError::Failed(error.localizedDescription().to_string())
}

fn request_displays(
    content: &SCShareableContent,
    token: &Cancellation,
    deadline: Instant,
) -> Result<Vec<Pending>, CaptureError> {
    let mut requests = Vec::new();
    let mut remaining = MAX_PIXELS;
    // SAFETY: The shareable content and the retained array are live throughout enumeration.
    for screen in unsafe { content.displays() }.iter() {
        token.check()?;
        let display = unsafe { screen.displayID() };
        if CGDisplayMirrorsDisplay(display) != 0 {
            continue;
        }
        if !CGDisplayIsActive(display) {
            return Err(CaptureError::Cancelled);
        }
        // Quartz uses a top-left origin in desktop points, including negative origins.
        let layout = CGDisplayBounds(display);
        // SAFETY: The display came from the current enumeration. The empty exclusion
        // array requests the complete display, including the menu bar and wallpaper.
        let filter = unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &screen,
                &NSArray::new(),
            )
        };
        let (bounds, width, height) = geometry(layout, unsafe { filter.pointPixelScale() })?;
        reserve_pixels(&mut remaining, width, height)?;
        let (tx, image) = mpsc::channel();
        let callback_token = token.clone();
        let handler = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
            // SAFETY: Borrow only for this invocation. Retain the image before the
            // callback returns so the worker can convert it independently.
            let result = unsafe { reply(image.as_ref(), error.as_ref()) };
            let _ = tx.send(result.and_then(|image| {
                callback_token.check()?;
                Ok(image.retain())
            }));
        });
        // SAFETY: Validated pixel dimensions, a display filter and a heap block
        // with an owned sender can all be used by the asynchronous capture API.
        unsafe {
            let config = SCStreamConfiguration::new();
            config.setWidth(width);
            config.setHeight(height);
            config.setShowsCursor(false);
            if Instant::now() >= deadline {
                return Err(CaptureError::Cancelled);
            }
            token.check()?;
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &config,
                Some(&handler),
            );
        }
        requests.push(Pending {
            display,
            layout,
            bounds,
            image,
        });
    }
    if requests.is_empty() {
        return Err(CaptureError::Unavailable(
            "No display is available to capture".into(),
        ));
    }
    Ok(requests)
}

fn geometry(layout: CGRect, scale: f32) -> Result<(Rect, usize, usize), CaptureError> {
    let edge = |value: f64| {
        let point = value.round();
        if (i32::MIN as f64..=i32::MAX as f64).contains(&point) {
            Ok(point as i32)
        } else {
            Err(CaptureError::Failed("Invalid display coordinates".into()))
        }
    };
    let (x, y) = (layout.origin.x, layout.origin.y);
    let (w, h) = (layout.size.width, layout.size.height);
    let (left, top, right, bottom) = (edge(x)?, edge(y)?, edge(x + w)?, edge(y + h)?);
    let pixels = |points: f64| (points * f64::from(scale)).round();
    let (width, height) = (pixels(w), pixels(h));
    if right <= left
        || bottom <= top
        || ![width, height]
            .iter()
            .all(|n| (1.0..=u32::MAX as f64).contains(n))
    {
        return Err(CaptureError::Failed("Invalid display size or scale".into()));
    }
    Ok((
        Rect::new(left, top, right, bottom),
        width as usize,
        height as usize,
    ))
}

// Check both the requested sizes and the actual image sizes before allocation.
fn reserve_pixels(
    remaining: &mut usize,
    width: usize,
    height: usize,
) -> Result<usize, CaptureError> {
    let count = width
        .checked_mul(height)
        .filter(|n| *n > 0 && *n <= *remaining)
        .ok_or(editor::CropError::TooLarge)?;
    *remaining -= count;
    Ok(count)
}

fn rgba(image: &CGImage, remaining: &mut usize) -> Result<RgbaImage, CaptureError> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let size_error = || CaptureError::Failed("Invalid screenshot dimensions".into());
    let len = reserve_pixels(remaining, w, h)? * 4;
    let width = u32::try_from(w).map_err(|_| size_error())?;
    let height = u32::try_from(h).map_err(|_| size_error())?;
    let mut data = Vec::<u8>::new();
    data.try_reserve_exact(len)
        .map_err(|_| CaptureError::Failed("Insufficient memory for screenshot".into()))?;
    data.resize(len, 0);
    // SAFETY: sRGB is a constant provided by Core Graphics on every supported version.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or_else(|| CaptureError::Failed("Could not create an sRGB color space".into()))?;
    // SAFETY: The checked allocation provides h tightly packed rows. The context
    // is dropped before we read, move or resize its backing storage.
    let context = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        )
    }
    .ok_or_else(|| CaptureError::Failed("Could not create a screenshot bitmap".into()))?;
    // Quartz handles source stride, channel order and color profiles. Composite
    // over opaque black so premultiplied sRGB bytes are also straight RGBA.
    let rect = CGRect::new(CGPoint::ZERO, CGSize::new(w as f64, h as f64));
    CGContext::set_rgb_fill_color(Some(&context), 0., 0., 0., 1.);
    CGContext::fill_rect(Some(&context), rect);
    CGContext::draw_image(Some(&context), rect, Some(image));
    drop(context);
    RgbaImage::from_raw(width, height, data).ok_or_else(size_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGBitmapContextCreateImage;

    #[test]
    fn retina_and_external_share_a_point_edge() {
        let above = CGRect::new(CGPoint::new(-200., -1080.), CGSize::new(1920., 1080.));
        let main = CGRect::new(CGPoint::new(0., 0.), CGSize::new(1440., 900.));
        assert_eq!(
            geometry(above, 1.).unwrap(),
            (Rect::new(-200, -1080, 1720, 0), 1920, 1080)
        );
        assert_eq!(
            geometry(main, 2.).unwrap(),
            (Rect::new(0, 0, 1440, 900), 2880, 1800)
        );
        assert!(geometry(main, f32::NAN).is_err());
        assert!(geometry(CGRect::ZERO, 1.).is_err());
    }

    #[test]
    fn vertical_seam_is_rendered_at_retina_resolution() {
        let screen = |x, y, scale, red| {
            let layout = CGRect::new(CGPoint::new(x, y), CGSize::new(8., 4.));
            let (bounds, w, h) = geometry(layout, scale).unwrap();
            let pixels = RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([red, 0, 0, 255]));
            Frame::new(bounds, pixels).unwrap()
        };
        let frames = FrameSet::new(vec![screen(-2., -4., 1., 3), screen(0., 0., 2., 9)]).unwrap();
        let plan = editor::plan_crop(&frames, Rect::new(0, -1, 4, 1)).unwrap();
        let crop = editor::flatten(&frames, &plan, &[]);
        assert_eq!(crop.pixels.dimensions(), (8, 4));
        for (_, y, pixel) in crop.pixels.enumerate_pixels() {
            assert_eq!(pixel[0], if y < 2 { 3 } else { 9 });
        }
    }

    #[test]
    fn aggregate_size_is_checked_before_allocating() {
        let mut budget = 100;
        assert_eq!(reserve_pixels(&mut budget, 10, 7).unwrap(), 70);
        assert!(reserve_pixels(&mut budget, 10, 4).is_err());
        assert!(reserve_pixels(&mut budget, usize::MAX, 2).is_err());
        assert_eq!(reserve_pixels(&mut budget, 10, 3).unwrap(), 30);
    }

    #[test]
    fn padded_bgra_preserves_row_order_and_opaque_colors() {
        let mut pixels = [0u8, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0];
        // SAFETY: The buffer has two 8-byte rows and outlives both Core Graphics objects.
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                1,
                2,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            )
        }
        .unwrap();
        let image = CGBitmapContextCreateImage(Some(&context)).unwrap();
        let mut budget = 2;
        assert_eq!(
            rgba(&image, &mut budget).unwrap().as_raw(),
            &[255, 0, 0, 255, 0, 0, 255, 255]
        );
    }

    #[test]
    fn permission_denial_and_user_stop_are_distinct() {
        // SAFETY: Both codes belong to the system ScreenCaptureKit domain.
        let error = |code: SCStreamErrorCode| unsafe {
            NSError::errorWithDomain_code_userInfo(SCStreamErrorDomain, code.0, None)
        };
        assert!(matches!(
            failure(&error(SCStreamErrorCode::UserDeclined)),
            CaptureError::Denied
        ));
        assert!(matches!(
            failure(&error(SCStreamErrorCode::UserStopped)),
            CaptureError::Cancelled
        ));
    }
}
