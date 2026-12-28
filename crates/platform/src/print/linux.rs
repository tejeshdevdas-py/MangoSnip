use super::{PrintError, PrintOutcome, RenderedCrop, pdf::Page};
use ashpd::{
    Error, PortalError,
    desktop::{
        ResponseError,
        print::{Orientation, PageSetup, PreparePrint, PrintProxy, Settings},
    },
};
use std::{io::Seek, time::Duration};
use tokio::time::timeout;

const TITLE: &str = "LumenShot";

async fn prepare() -> ashpd::Result<(PrintProxy<'static>, PreparePrint)> {
    let proxy = PrintProxy::new().await?;
    let job = proxy
        .prepare_print(
            None,
            TITLE,
            Settings::default(),
            PageSetup::default(),
            None,
            true,
        )
        .await?
        .response()?;
    Ok((proxy, job))
}

fn layout(crop: &RenderedCrop, job: &PreparePrint) -> Result<Page, PrintError> {
    let page = &job.page_setup;
    let settings = &job.settings;
    let dimension = |mm: Option<f64>, fallback: &Option<String>| {
        mm.or_else(|| fallback.as_deref()?.parse().ok())
            .ok_or_else(|| PrintError("The printer did not provide a paper size.".into()))
    };
    let turns = match page.orientation.or(settings.orientation) {
        Some(Orientation::Landscape) => 1,
        Some(Orientation::ReversePortrait) => 2,
        Some(Orientation::ReverseLandscape) => 3,
        _ => 0,
    };
    // Keep an inset when the portal omits a margin. Honour explicit zeroes.
    let margins = [
        page.margin_left,
        page.margin_bottom,
        page.margin_right,
        page.margin_top,
    ]
    .map(|margin| margin.unwrap_or(12.7));
    Page::from_mm(
        crop.pixels.dimensions(),
        [
            dimension(page.width, &settings.paper_width)?,
            dimension(page.height, &settings.paper_height)?,
        ],
        margins,
        turns,
    )
}

fn portal_error(error: Error) -> Result<PrintOutcome, PrintError> {
    match error {
        Error::Response(ResponseError::Cancelled)
        | Error::Portal(PortalError::Cancelled(_) | PortalError::WindowDestroyed(_)) => {
            Ok(PrintOutcome::Cancelled)
        }
        Error::Portal(PortalError::NotAllowed(_)) => {
            Err(PrintError("Printing is disabled by the desktop.".into()))
        }
        _ => Err(PrintError(format!("The print portal failed. {error}"))),
    }
}

pub(super) fn print(crop: &RenderedCrop) -> Result<PrintOutcome, PrintError> {
    let Ok(runtime) = crate::wayland::runtime() else {
        return super::gtk::print(crop);
    };
    let prepared = runtime.block_on(async { timeout(Duration::from_secs(300), prepare()).await });
    let (proxy, job) = match prepared {
        Ok(Ok(response)) => response,
        Ok(Err(
            Error::PortalNotFound(_)
            | Error::RequiresVersion(..)
            | Error::Zbus(_)
            | Error::Portal(PortalError::ZBus(_) | PortalError::NotFound(_)),
        )) => {
            return super::gtk::print(crop);
        }
        Ok(Err(error)) => return portal_error(error),
        Err(_) => return Err(PrintError("The print dialog timed out.".into())),
    };
    let page = layout(crop, &job)?;
    let io_error = |error| PrintError(format!("Cannot prepare a PDF for printing. {error}"));
    // Unnamed file, closed on every return path. No persistent copy or shell command.
    let mut file = tempfile::tempfile().map_err(io_error)?;
    page.write(&mut file, crop).map_err(io_error)?;
    file.rewind().map_err(io_error)?;
    // Never retry through GTK after handing off the job. A lost response could
    // otherwise trigger a second print.
    runtime.block_on(async {
        let submit = proxy.print(None, TITLE, &file, Some(job.token), true);
        match timeout(Duration::from_secs(120), submit).await {
            Err(_) => Err(PrintError(
                "No confirmation from the printer. Check the queue before retrying.".into(),
            )),
            Ok(response) => match response.and_then(|request| request.response()) {
                Ok(()) => Ok(PrintOutcome::Printed),
                Err(error) => portal_error(error),
            },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_and_denial_are_distinct() {
        assert_eq!(
            portal_error(Error::Response(ResponseError::Cancelled)).unwrap(),
            PrintOutcome::Cancelled
        );
        assert!(portal_error(Error::Portal(PortalError::NotAllowed(String::new()))).is_err());
        assert!(portal_error(Error::NoResponse).is_err());
    }
}
