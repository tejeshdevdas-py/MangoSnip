use std::{
    io::{BufRead, BufReader, Seek},
    path::PathBuf,
    sync::OnceLock,
    time::Duration,
};

use ashpd::{
    Error, PortalError,
    desktop::{ResponseError, screenshot::Screenshot},
    url::Url,
};
use editor::FrameSet;
use image::ImageReader;
use tokio::runtime::{Builder, Runtime};

use crate::CaptureError;

// ashpd caches its session bus connection. Keep its I/O driver alive between
// attempts, including when a previous request was denied or cancelled.
pub(crate) fn runtime() -> Result<&'static Runtime, CaptureError> {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    if let Some(rt) = RUNTIME.get() {
        return Ok(rt);
    }
    let rt = Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("desktop-portal")
        .enable_all()
        .build()
        .map_err(|e| CaptureError::Unavailable(format!("Cannot start the desktop portal. {e}")))?;
    Ok(RUNTIME.get_or_init(|| rt))
}

pub(crate) fn capture() -> Result<FrameSet, CaptureError> {
    let screenshot = runtime()?.block_on(async {
        let request = Screenshot::request().interactive(true).send();
        tokio::time::timeout(Duration::from_secs(300), request)
            .await
            .map_err(|_| portal_error(Error::NoResponse))?
            .and_then(|request| request.response())
            .map_err(portal_error)
    })?;
    // The portal may give us a document grant, a temporary image or a file
    // owned by the user. Read it in place and never unlink the returned path.
    let path = local_path(screenshot.uri())?;
    if !path.is_file() {
        return Err(CaptureError::Failed(
            "The screenshot file is unavailable.".into(),
        ));
    }
    let file = std::fs::File::open(path).map_err(read_error)?;
    decode(BufReader::new(file))
}

fn local_path(uri: &Url) -> Result<PathBuf, CaptureError> {
    let invalid =
        || CaptureError::Failed("The portal did not return a local screenshot file.".into());
    if uri.scheme() != "file"
        || uri.host().is_some()
        || uri.query().is_some()
        || uri.fragment().is_some()
    {
        return Err(invalid());
    }
    let path = uri.to_file_path().map_err(|_| invalid())?;
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(invalid());
    }
    Ok(path)
}

fn decode(reader: impl BufRead + Seek) -> Result<FrameSet, CaptureError> {
    // The portal returns no monitor layout. Preserve exactly the returned pixels.
    let image = ImageReader::new(reader)
        .with_guessed_format()
        .map_err(read_error)?
        .decode()
        .map_err(|e| CaptureError::Failed(format!("Cannot decode the portal screenshot. {e}")))?;
    if u64::from(image.width()) * u64::from(image.height()) > 512 * 1024 * 1024 / 4 {
        return Err(editor::CropError::TooLarge.into());
    }
    Ok(FrameSet::single(image.into_rgba8())?)
}

fn read_error(error: std::io::Error) -> CaptureError {
    CaptureError::Failed(format!("Cannot read the portal screenshot. {error}"))
}

fn portal_error(error: Error) -> CaptureError {
    match error {
        Error::Response(ResponseError::Cancelled)
        | Error::Portal(PortalError::Cancelled(_) | PortalError::WindowDestroyed(_)) => CaptureError::Cancelled,
        Error::Portal(PortalError::NotAllowed(_)) => CaptureError::Denied,
        Error::NoResponse | Error::PortalNotFound(_) | Error::Zbus(_) | Error::RequiresVersion(_, _)
        | Error::Portal(PortalError::ZBus(_) | PortalError::NotFound(_)) => CaptureError::Unavailable(
            "The screenshot portal is unavailable. Check your desktop portal or import an OS screenshot.".into(),
        ),
        _ => CaptureError::Failed(format!("The desktop could not take a screenshot. {error}")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_image_is_one_native_size_surface() {
        let pixels = image::RgbaImage::from_pixel(7, 3, image::Rgba([1, 2, 3, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.set_position(0);
        let frames = decode(png).unwrap();
        assert_eq!(frames.frames().len(), 1);
        assert_eq!(frames.bounds(), editor::Rect::new(0, 0, 7, 3));
        assert_eq!(frames.frames()[0].pixels(), &pixels);
    }

    #[test]
    fn local_uri_decodes_exactly_once() {
        let url = Url::parse("file:///run/user/1000/doc/abc/cap%20%23%2520.png").unwrap();
        assert_eq!(
            local_path(&url).unwrap(),
            PathBuf::from("/run/user/1000/doc/abc/cap #%20.png")
        );
        for uri in [
            "https://example.org/cap.png",
            "file://example.org/cap.png",
            "file:///tmp/one.png?two",
            "file:///tmp/one%00.png",
        ] {
            assert!(local_path(&Url::parse(uri).unwrap()).is_err());
        }
    }

    #[test]
    fn cancellation_and_denial_are_distinct() {
        assert!(matches!(
            portal_error(Error::Response(ResponseError::Cancelled)),
            CaptureError::Cancelled
        ));
        assert!(matches!(
            portal_error(Error::Portal(PortalError::NotAllowed(String::new()))),
            CaptureError::Denied
        ));
        assert!(matches!(
            portal_error(Error::NoResponse),
            CaptureError::Unavailable(_)
        ));
    }
}
