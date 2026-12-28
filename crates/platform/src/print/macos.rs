use super::{PrintError, PrintOutcome, RenderedCrop, fit};
use objc2::{AnyThread, MainThreadMarker, rc::autoreleasepool};
use objc2_app_kit::{
    NSImage, NSImageScaling, NSImageView, NSPrintCancelJob, NSPrintInfo, NSPrintOperation,
    NSPrintingPaginationMode,
};
use objc2_foundation::{NSCopying, NSData, NSSize, ns_string};

pub(super) fn print(crop: &RenderedCrop) -> Result<PrintOutcome, PrintError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| PrintError("Printing requires the main thread.".into()))?;
    autoreleasepool(|_| {
        if NSPrintOperation::currentOperation(mtm).is_some() {
            return Err(PrintError("Finish the current print job first.".into()));
        }
        let png = crop
            .png()
            .map_err(|e| PrintError(format!("Cannot prepare the image. {e}")))?;
        let data = NSData::from_vec(png.into_bytes());
        let image = NSImage::initWithData(NSImage::alloc(), &data)
            .ok_or_else(|| PrintError("AppKit could not load the selection.".into()))?;

        // Keep the user's global print settings intact. Fit pagination lets AppKit
        // recalculate scaling when the user changes printers or paper in the panel.
        let info = NSPrintInfo::sharedPrintInfo().copy();
        let paper = info.paperSize();
        let bounds = info.imageablePageBounds();
        info.setLeftMargin(info.leftMargin().max(bounds.origin.x));
        info.setBottomMargin(info.bottomMargin().max(bounds.origin.y));
        info.setRightMargin(
            info.rightMargin()
                .max(paper.width - bounds.origin.x - bounds.size.width),
        );
        info.setTopMargin(
            info.topMargin()
                .max(paper.height - bounds.origin.y - bounds.size.height),
        );
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Fit);
        info.setHorizontallyCentered(true);
        info.setVerticallyCentered(true);
        let target = fit(
            crop.pixels.dimensions(),
            paper.width - info.leftMargin() - info.rightMargin(),
            paper.height - info.bottomMargin() - info.topMargin(),
        )?;
        let view = NSImageView::imageViewWithImage(&image, mtm);
        view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        view.setFrameSize(NSSize::new(target.width, target.height));
        let operation = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
        operation.setJobTitle(Some(ns_string!("MangoSnip")));
        operation.setShowsPrintPanel(true);
        operation.setShowsProgressPanel(true);
        let completed = operation.runOperation();
        // SAFETY: AppKit publishes this immutable job disposition on every supported macOS.
        if &*operation.printInfo().jobDisposition() == unsafe { NSPrintCancelJob } {
            Ok(PrintOutcome::Cancelled)
        } else if completed {
            Ok(PrintOutcome::Printed)
        } else {
            Err(PrintError(
                "The print operation could not be completed.".into(),
            ))
        }
    })
}
