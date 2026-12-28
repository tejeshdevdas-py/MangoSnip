use crate::CaptureError;
use editor::{Frame, FrameSet, Rect};
use image::RgbaImage;
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        ErrorKind,
        randr::{self, ConnectionExt as _},
        xproto::{ConnectionExt as _, Format, ImageFormat, ImageOrder, Screen, VisualClass},
    },
};

fn x_error(error: impl Into<ReplyError>) -> CaptureError {
    let error = error.into();
    if let ReplyError::X11Error(ref reply) = error {
        match reply.error_kind {
            ErrorKind::Access => return CaptureError::Denied,
            ErrorKind::Match => return CaptureError::Cancelled, // root resized mid-request
            _ => {}
        }
    }
    CaptureError::Failed(format!("Could not capture the X11 desktop. {error}"))
}

pub(crate) fn capture() -> Result<FrameSet, CaptureError> {
    let (conn, index) = x11rb::connect(None)
        .map_err(|e| CaptureError::Unavailable(format!("Cannot open the X11 display. {e}")))?;
    let setup = conn.setup();
    let screen = &setup.roots[index];
    let size = (screen.width_in_pixels, screen.height_in_pixels);
    if u64::from(size.0) * u64::from(size.1) > 512 * 1024 * 1024 / 4 {
        return Err(editor::CropError::TooLarge.into());
    }
    let monitors = displays(&conn, screen)?;

    // Freeze the root once so moving windows cannot tear across a monitor boundary.
    let reply = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            screen.root,
            0,
            0,
            size.0,
            size.1,
            u32::MAX,
        )
        .map_err(x_error)?
        .reply()
        .map_err(x_error)?;
    if monitors != displays(&conn, screen)? {
        return Err(CaptureError::Cancelled);
    }

    let format = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == reply.depth)
        .ok_or_else(unsupported)?;
    let visual = screen
        .allowed_depths
        .iter()
        .filter(|d| d.depth == reply.depth)
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual_id == reply.visual && v.class == VisualClass::TRUE_COLOR)
        .ok_or_else(unsupported)?;
    let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
    let root = ZPixmap::new(size, *format, setup.image_byte_order, masks, &reply.data)?;

    let mut frames = Vec::with_capacity(monitors.len());
    for monitor in monitors {
        frames.push(Frame::new(monitor.bounds(), root.read(monitor)?)?);
    }
    Ok(FrameSet::new(frames)?)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Area {
    x: i16,
    y: i16,
    width: u16,
    height: u16,
}

impl Area {
    fn new(x: i16, y: i16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn bounds(self) -> Rect {
        let (x, y) = (i32::from(self.x), i32::from(self.y));
        Rect::new(x, y, x + i32::from(self.width), y + i32::from(self.height))
    }
}

fn displays(conn: &impl Connection, screen: &Screen) -> Result<Vec<Area>, CaptureError> {
    let version = if conn
        .extension_information(randr::X11_EXTENSION_NAME)
        .map_err(x_error)?
        .is_some()
    {
        let v = conn
            .randr_query_version(1, 5)
            .map_err(x_error)?
            .reply()
            .map_err(x_error)?;
        (v.major_version, v.minor_version)
    } else {
        (0, 0)
    };
    let mut areas = Vec::new();
    if version >= (1, 5) {
        let layout = conn
            .randr_get_monitors(screen.root, true)
            .map_err(x_error)?
            .reply()
            .map_err(x_error)?;
        for m in layout.monitors {
            areas.push(Area::new(m.x, m.y, m.width, m.height));
        }
    } else if version >= (1, 2) {
        let layout = conn
            .randr_get_screen_resources(screen.root)
            .map_err(x_error)?
            .reply()
            .map_err(x_error)?;
        for id in layout.crtcs {
            let crtc = conn
                .randr_get_crtc_info(id, layout.config_timestamp)
                .map_err(x_error)?
                .reply()
                .map_err(x_error)?;
            if crtc.status != randr::SetConfig::SUCCESS {
                return Err(CaptureError::Cancelled);
            }
            if crtc.mode != 0 && !crtc.outputs.is_empty() {
                areas.push(Area::new(crtc.x, crtc.y, crtc.width, crtc.height));
            }
        }
    } else {
        areas.push(Area::new(
            0,
            0,
            screen.width_in_pixels,
            screen.height_in_pixels,
        ));
    }
    if areas.is_empty() {
        return Err(CaptureError::Cancelled);
    }
    areas.sort_unstable();
    areas.dedup(); // mirrored outputs share one region
    Ok(areas)
}

fn unsupported() -> CaptureError {
    CaptureError::Unavailable(
        "Unsupported X11 desktop format. A TrueColor display is required.".into(),
    )
}

struct ZPixmap<'a> {
    size: (u16, u16),
    bytes_per_pixel: usize,
    stride: usize,
    order: ImageOrder,
    masks: [u32; 3],
    data: &'a [u8],
}

impl<'a> ZPixmap<'a> {
    fn new(
        size: (u16, u16),
        format: Format,
        order: ImageOrder,
        masks: [u32; 3],
        data: &'a [u8],
    ) -> Result<Self, CaptureError> {
        if size.0 == 0
            || size.1 == 0
            || !matches!(format.bits_per_pixel, 8 | 16 | 24 | 32)
            || !matches!(format.scanline_pad, 8 | 16 | 32)
            || !matches!(order, ImageOrder::LSB_FIRST | ImageOrder::MSB_FIRST)
            || format.depth > format.bits_per_pixel
        {
            return Err(unsupported());
        }
        let mut occupied = 0u32;
        for mask in masks {
            if mask == 0
                || mask & occupied != 0
                || mask.ilog2() >= u32::from(format.bits_per_pixel)
                || (mask >> mask.trailing_zeros()).trailing_ones() != mask.count_ones()
            {
                return Err(unsupported());
            }
            occupied |= mask;
        }
        if occupied.count_ones() > u32::from(format.depth) {
            return Err(unsupported());
        }

        let bytes_per_pixel = usize::from(format.bits_per_pixel / 8);
        let pad = usize::from(format.scanline_pad / 8);
        let stride = (usize::from(size.0) * bytes_per_pixel).next_multiple_of(pad);
        let length = stride
            .checked_mul(usize::from(size.1))
            .ok_or_else(unsupported)?;
        // GetImage pads the complete reply to a four-byte boundary.
        if data.len() < length || data.len() - length > 3 {
            return Err(CaptureError::Failed(
                "Invalid X11 screenshot length.".into(),
            ));
        }
        Ok(Self {
            size,
            bytes_per_pixel,
            stride,
            order,
            masks,
            data,
        })
    }

    fn read(&self, area: Area) -> Result<RgbaImage, CaptureError> {
        let x = u16::try_from(area.x).map_err(|_| CaptureError::Cancelled)?;
        let y = u16::try_from(area.y).map_err(|_| CaptureError::Cancelled)?;
        if area.width == 0
            || area.height == 0
            || x.checked_add(area.width)
                .is_none_or(|end| end > self.size.0)
            || y.checked_add(area.height)
                .is_none_or(|end| end > self.size.1)
        {
            return Err(CaptureError::Cancelled);
        }
        let mut image = RgbaImage::new(area.width.into(), area.height.into());
        let start = usize::from(x) * self.bytes_per_pixel;
        let end = start + usize::from(area.width) * self.bytes_per_pixel;
        let rows = self.data.chunks_exact(self.stride).skip(usize::from(y));
        for (row, dst) in rows.zip(image.rows_mut()) {
            let pixels = row[start..end].chunks_exact(self.bytes_per_pixel);
            if self.order == ImageOrder::LSB_FIRST && self.masks == [0xff0000, 0xff00, 0xff] {
                for (src, pixel) in pixels.zip(dst) {
                    pixel.0 = [src[2], src[1], src[0], 255];
                }
            } else {
                for (src, pixel) in pixels.zip(dst) {
                    let mut buf = [0; 4];
                    let value = if self.order == ImageOrder::LSB_FIRST {
                        buf[..src.len()].copy_from_slice(src);
                        u32::from_le_bytes(buf)
                    } else {
                        buf[4 - src.len()..].copy_from_slice(src);
                        u32::from_be_bytes(buf)
                    };
                    let [r, g, b] = self.masks.map(|mask| {
                        let shift = mask.trailing_zeros();
                        let max = u64::from(mask >> shift);
                        let sample = u64::from((value & mask) >> shift);
                        ((sample * 255 + max / 2) / max) as u8
                    });
                    pixel.0 = [r, g, b, 255];
                }
            }
        }
        Ok(image)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const RGB: [u32; 3] = [0xff0000, 0xff00, 0xff];

    fn format(bits: u8) -> Format {
        Format {
            depth: bits.min(24),
            bits_per_pixel: bits,
            scanline_pad: 32,
        }
    }

    #[test]
    fn padded_bgr_rows_and_monitor_offsets() {
        let bytes = [1, 2, 3, 4, 5, 6, 201, 202, 7, 8, 9, 10, 11, 12, 203, 204];
        let view = ZPixmap::new((2, 2), format(24), ImageOrder::LSB_FIRST, RGB, &bytes).unwrap();
        let image = view.read(Area::new(1, 0, 1, 2)).unwrap();
        assert_eq!(image.as_raw(), &[6, 5, 4, 255, 12, 11, 10, 255]);
        assert!(view.read(Area::new(-1, 0, 1, 1)).is_err());
        assert!(view.read(Area::new(1, 1, 1, 2)).is_err());
    }

    #[test]
    fn xrgb_ignores_padding_and_respects_visual_masks() {
        let bytes = [12, 34, 56, 0];
        let standard =
            ZPixmap::new((1, 1), format(32), ImageOrder::LSB_FIRST, RGB, &bytes).unwrap();
        let reversed = ZPixmap::new(
            (1, 1),
            format(32),
            ImageOrder::LSB_FIRST,
            [0xff, 0xff00, 0xff0000],
            &bytes,
        )
        .unwrap();
        let pixel = Area::new(0, 0, 1, 1);
        assert_eq!(standard.read(pixel).unwrap().as_raw(), &[56, 34, 12, 255]);
        assert_eq!(reversed.read(pixel).unwrap().as_raw(), &[12, 34, 56, 255]);
    }

    #[test]
    fn big_endian_rgb565_scales_to_eight_bits() {
        let bytes = [0xfc, 0, 0, 0x1f];
        let view = ZPixmap::new(
            (2, 1),
            format(16),
            ImageOrder::MSB_FIRST,
            [0xf800, 0x07e0, 0x001f],
            &bytes,
        )
        .unwrap();
        assert_eq!(
            view.read(Area::new(0, 0, 2, 1)).unwrap().as_raw(),
            &[255, 130, 0, 255, 0, 0, 255, 255]
        );
    }

    #[test]
    fn malformed_layouts_are_rejected_before_indexing() {
        for masks in [
            [0, 0xff00, 0xff],
            [0xff, 0xff, 0xff00],
            [0x55, 0xff00, 0xff0000],
            [0xff, 0xff00, 0xff000000],
        ] {
            assert!(
                ZPixmap::new((1, 1), format(24), ImageOrder::LSB_FIRST, masks, &[0; 4]).is_err()
            );
        }
        let invalid = Format {
            scanline_pad: 0,
            ..format(32)
        };
        assert!(ZPixmap::new((1, 1), invalid, ImageOrder::LSB_FIRST, RGB, &[0; 4]).is_err());
        assert!(ZPixmap::new((2, 1), format(32), ImageOrder::LSB_FIRST, RGB, &[0; 7]).is_err());
    }
}
