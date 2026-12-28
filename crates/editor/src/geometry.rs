use image::RgbaImage;
use std::sync::OnceLock;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CropError {
    #[error("Select an area on a display.")]
    Empty,
    #[error("The capture is too large to render safely.")]
    TooLarge,
    #[error("The selected area is outside the desktop.")]
    Outside,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn from_points([x, y]: [i32; 2], [u, v]: [i32; 2]) -> Self {
        Self::new(x.min(u), y.min(v), x.max(u), y.max(v))
    }
    pub fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }
    pub fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }
    pub fn valid(self) -> bool {
        self.left < self.right && self.top < self.bottom
    }
    pub fn contains(self, [x, y]: [i32; 2]) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
    pub fn intersection(self, b: Self) -> Option<Self> {
        let r = Self::new(
            self.left.max(b.left),
            self.top.max(b.top),
            self.right.min(b.right),
            self.bottom.min(b.bottom),
        );
        r.valid().then_some(r)
    }
    pub fn union(self, b: Self) -> Self {
        Self::new(
            self.left.min(b.left),
            self.top.min(b.top),
            self.right.max(b.right),
            self.bottom.max(b.bottom),
        )
    }
    pub fn clamp(self, [x, y]: [i32; 2]) -> [i32; 2] {
        [
            x.clamp(self.left, self.right),
            y.clamp(self.top, self.bottom),
        ]
    }
}

#[derive(Debug)]
pub struct Frame {
    bounds: Rect,
    pixels: RgbaImage,
    opaque: OnceLock<bool>,
}
impl Frame {
    pub fn new(bounds: Rect, pixels: RgbaImage) -> Result<Self, CropError> {
        if !bounds.valid() || pixels.width() == 0 || pixels.height() == 0 {
            return Err(CropError::Empty);
        }
        if bounds.width() > 131072
            || bounds.height() > 131072
            || pixels.as_raw().len() > 512 * 1024 * 1024
        {
            return Err(CropError::TooLarge);
        }
        Ok(Self {
            bounds,
            pixels,
            opaque: OnceLock::new(),
        })
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    pub fn pixels(&self) -> &RgbaImage {
        &self.pixels
    }
    /// Reuse the same check for texture upload and every crop of this frozen frame.
    pub fn is_opaque(&self) -> bool {
        *self.opaque.get_or_init(|| {
            let len = self.pixels.width() as usize * self.pixels.height() as usize * 4;
            // AND whole words so the compiler can check several alpha bytes at once.
            let bits = self.pixels.as_raw()[..len]
                .as_chunks::<4>()
                .0
                .iter()
                .fold(u32::MAX, |bits, &pixel| bits & u32::from_ne_bytes(pixel));
            bits.to_ne_bytes()[3] == 255
        })
    }
    // A caller can crop a small area without ever uploading the whole texture.
    // In that case inspect only selected pixels when compositing.
    pub(crate) fn known_opaque(&self, area: Rect) -> bool {
        self.opaque
            .get()
            .copied()
            .unwrap_or_else(|| area == self.bounds && self.is_opaque())
    }
    pub fn scale(&self) -> [f64; 2] {
        [
            self.pixels.width() as f64 / self.bounds.width() as f64,
            self.pixels.height() as f64 / self.bounds.height() as f64,
        ]
    }
}

#[derive(Debug)]
pub struct FrameSet {
    frames: Vec<Frame>,
    bounds: Rect,
}
impl FrameSet {
    pub fn new(frames: Vec<Frame>) -> Result<Self, CropError> {
        let bounds = frames
            .iter()
            .map(Frame::bounds)
            .reduce(Rect::union)
            .ok_or(CropError::Empty)?;
        if bounds.width() > 131072 || bounds.height() > 131072 {
            return Err(CropError::TooLarge);
        }
        Ok(Self { frames, bounds })
    }
    pub fn single(pixels: RgbaImage) -> Result<Self, CropError> {
        let r = Rect::new(0, 0, pixels.width() as i32, pixels.height() as i32);
        Self::new(vec![Frame::new(r, pixels)?])
    }
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    pub fn monitor_at(&self, p: [i32; 2]) -> Rect {
        self.frames
            .iter()
            .find(|f| f.bounds.contains(p))
            .unwrap_or(&self.frames[0])
            .bounds
    }
}
#[derive(Debug)]
pub struct CropPlan {
    pub(crate) area: Rect,
    pub(crate) scale: [f64; 2],
    size: [u32; 2],
}
impl CropPlan {
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn area(&self) -> Rect {
        self.area
    }
    /// Map desktop edges to pixel edges, clipped to this crop.
    pub fn project(&self, r: Rect) -> [u32; 4] {
        let [sx, sy] = self.scale;
        let x = |n: i32| ((n - self.area.left) as f64 * sx).round() as u32;
        let y = |n: i32| ((n - self.area.top) as f64 * sy).round() as u32;
        let [left, top] = self.area.clamp([r.left, r.top]);
        let [right, bottom] = self.area.clamp([r.right, r.bottom]);
        [x(left), y(top), x(right), y(bottom)]
    }
}

pub fn plan_crop(frames: &FrameSet, area: Rect) -> Result<CropPlan, CropError> {
    if !area.valid() {
        return Err(CropError::Empty);
    }
    if frames.bounds.intersection(area) != Some(area) {
        return Err(CropError::Outside);
    }
    let mut scale = [0.0_f64; 2];
    for frame in frames
        .frames()
        .iter()
        .filter(|f| f.bounds.intersection(area).is_some())
    {
        let [sx, sy] = frame.scale();
        scale = [scale[0].max(sx), scale[1].max(sy)];
    }
    let mut size = [
        (area.width() as f64 * scale[0]).round() as u32,
        (area.height() as f64 * scale[1]).round() as u32,
    ];
    // On a single fractional-scale screen the origin can fall between two
    // native pixels. Use the same endpoints for sample bounds and output size.
    if let Some(frame) = frames
        .frames()
        .iter()
        .find(|f| f.bounds.intersection(area) == Some(area))
    {
        let [sx, sy] = frame.scale();
        let interval = |a: i32, b: i32, origin: i32, s: f64| {
            ((f64::from(b - origin) * s).round() - (f64::from(a - origin) * s).round()) as u32
        };
        size = [
            interval(area.left, area.right, frame.bounds.left, sx),
            interval(area.top, area.bottom, frame.bounds.top, sy),
        ];
        scale = [
            f64::from(size[0]) / f64::from(area.width()),
            f64::from(size[1]) / f64::from(area.height()),
        ];
    }
    if size.contains(&0) {
        return Err(CropError::Empty);
    }
    if size[0] as u64 * size[1] as u64 > 100_000_000 {
        return Err(CropError::TooLarge);
    }
    Ok(CropPlan { area, scale, size })
}
