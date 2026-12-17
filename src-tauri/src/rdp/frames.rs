//! Binary messages on a session's frame channel (a Tauri `Channel` of raw bytes), used
//! by RDP and VNC desktops alike.
//! All integers are little-endian u16. Byte 0 is the message type, byte 1 is zero.
//!
//! - 1 `Rects`:   count, then per rect x, y, w, h and w*h*4 bytes of RGBA
//! - 2 `Size`:    width, height (the desktop was resized; a full redraw follows)
//! - 3 `Pointer`: w, h, hotspot x, hotspot y, then w*h*4 bytes of straight-alpha RGBA
//! - 4 `PointerDefault`, 5 `PointerHidden`: no payload
//!
//! Frames are screen contents; they are forwarded only, never logged.

use ironrdp::graphics::pointer::DecodedPointer;
use ironrdp::pdu::geometry::InclusiveRectangle;
use ironrdp::session::image::DecodedImage;

use super::FrameSink;

const RECTS: u8 = 1;
const SIZE: u8 = 2;
const POINTER: u8 = 3;
pub const POINTER_DEFAULT: u8 = 4;
pub const POINTER_HIDDEN: u8 = 5;

/// Above this many separate dirty rects they are sent as their bounding box.
const MAX_RECTS: usize = 24;

/// Half-open rectangle in desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: u16,
    pub y0: u16,
    pub x1: u16,
    pub y1: u16,
}

impl Rect {
    fn from_inclusive(r: &InclusiveRectangle) -> Self {
        Rect {
            x0: r.left,
            y0: r.top,
            x1: r.right.saturating_add(1),
            y1: r.bottom.saturating_add(1),
        }
    }

    fn clamp(self, width: u16, height: u16) -> Option<Self> {
        let r = Rect {
            x0: self.x0.min(width),
            y0: self.y0.min(height),
            x1: self.x1.min(width),
            y1: self.y1.min(height),
        };
        (r.x0 < r.x1 && r.y0 < r.y1).then_some(r)
    }

    /// Overlapping or touching.
    fn near(&self, o: &Rect) -> bool {
        self.x0 <= o.x1 && o.x0 <= self.x1 && self.y0 <= o.y1 && o.y0 <= self.y1
    }

    fn union(&self, o: &Rect) -> Rect {
        Rect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
}

/// Damaged regions waiting to be sent, merged as they arrive.
#[derive(Debug, Default)]
pub struct DirtyRegion {
    rects: Vec<Rect>,
}

impl DirtyRegion {
    pub fn add(&mut self, r: &InclusiveRectangle) {
        self.add_rect(Rect::from_inclusive(r));
    }

    pub fn add_rect(&mut self, mut r: Rect) {
        // Merge with anything it touches until nothing else does.
        while let Some(i) = self.rects.iter().position(|o| o.near(&r)) {
            r = r.union(&self.rects.swap_remove(i));
        }
        self.rects.push(r);
        if self.rects.len() > MAX_RECTS
            && let Some(all) = self.rects.iter().copied().reduce(|a, b| a.union(&b))
        {
            self.rects = vec![all];
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }

    /// Encodes the pending rects from `image` and clears them. `None` if nothing is left
    /// after clipping to the desktop.
    pub fn take_message(&mut self, image: &DecodedImage) -> Option<Vec<u8>> {
        self.take_message_from(&FrameView {
            data: image.data(),
            width: image.width(),
            height: image.height(),
            stride: image.stride(),
        })
    }

    /// Like `take_message`, from any 4-bytes-per-pixel RGBx framebuffer.
    pub fn take_message_from(&mut self, image: &FrameView<'_>) -> Option<Vec<u8>> {
        let (w, h) = (image.width, image.height);
        let rects: Vec<Rect> = self.rects.drain(..).filter_map(|r| r.clamp(w, h)).collect();
        if rects.is_empty() {
            return None;
        }
        let pixels: usize = rects
            .iter()
            .map(|r| usize::from(r.x1 - r.x0) * usize::from(r.y1 - r.y0))
            .sum();
        let mut out = Vec::with_capacity(4 + rects.len() * 8 + pixels * 4);
        out.extend_from_slice(&[RECTS, 0]);
        push_u16(&mut out, u16::try_from(rects.len()).unwrap_or(u16::MAX));
        let data = image.data;
        let stride = image.stride;
        let bpp = 4;
        for r in &rects {
            for v in [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0] {
                push_u16(&mut out, v);
            }
            for y in r.y0..r.y1 {
                let start = usize::from(y) * stride + usize::from(r.x0) * bpp;
                let end = start + usize::from(r.x1 - r.x0) * bpp;
                let Some(row) = data.get(start..end) else {
                    break;
                };
                // The framebuffer's alpha byte is not meaningful; the desktop is opaque.
                for px in row.as_chunks::<4>().0 {
                    out.extend_from_slice(&[px[0], px[1], px[2], 0xFF]);
                }
            }
        }
        Some(out)
    }
}

/// A framebuffer with 4 bytes per pixel in R, G, B, x order.
pub struct FrameView<'a> {
    pub data: &'a [u8],
    pub width: u16,
    pub height: u16,
    /// Bytes per row.
    pub stride: usize,
}

/// A running session's frame sink, swappable when its desktop moves to another window
/// (a pop-out). It remembers the last size and pointer messages, so that a new sink starts
/// with the current desktop size and cursor.
pub struct SharedFrames {
    inner: std::sync::Mutex<Shared>,
}

struct Shared {
    sink: FrameSink,
    size: Option<Vec<u8>>,
    pointer: Option<Vec<u8>>,
}

impl SharedFrames {
    pub fn new(sink: FrameSink) -> Self {
        Self {
            inner: std::sync::Mutex::new(Shared {
                sink,
                size: None,
                pointer: None,
            }),
        }
    }

    /// Sends one message; false once the frontend's channel is gone.
    pub fn send(&self, msg: Vec<u8>) -> bool {
        let Ok(mut g) = self.inner.lock() else {
            return false;
        };
        match msg.first() {
            Some(&SIZE) => g.size = Some(msg.clone()),
            Some(&(POINTER | POINTER_DEFAULT | POINTER_HIDDEN)) => g.pointer = Some(msg.clone()),
            _ => {}
        }
        (g.sink)(msg)
    }

    /// Switches to `sink` and sends it the current size and pointer. The caller then sends
    /// (or asks the server for) the whole desktop.
    pub fn replace(&self, sink: FrameSink) -> bool {
        let Ok(mut g) = self.inner.lock() else {
            return false;
        };
        g.sink = sink;
        let replay: Vec<Vec<u8>> = [g.size.clone(), g.pointer.clone()]
            .into_iter()
            .flatten()
            .collect();
        replay.into_iter().all(|m| (g.sink)(m))
    }
}

/// The whole desktop as one `Rects` message (for a window that just took the session over).
pub fn full_image_message(image: &DecodedImage) -> Option<Vec<u8>> {
    let mut all = DirtyRegion::default();
    all.add_rect(Rect {
        x0: 0,
        y0: 0,
        x1: image.width(),
        y1: image.height(),
    });
    all.take_message(image)
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn size_message(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![SIZE, 0];
    push_u16(&mut out, width);
    push_u16(&mut out, height);
    out
}

pub fn simple_message(kind: u8) -> Vec<u8> {
    vec![kind, 0]
}

/// The pointer bitmap is straight-alpha RGBA (IronRDP's accelerated target, used because
/// the frontend draws the pointer as a CSS cursor).
pub fn pointer_message(p: &DecodedPointer) -> Vec<u8> {
    pointer_rgba_message(p.width, p.height, p.hotspot_x, p.hotspot_y, &p.bitmap_data)
}

/// A pointer shape from `width * height * 4` bytes of straight-alpha RGBA.
pub fn pointer_rgba_message(
    width: u16,
    height: u16,
    hotspot_x: u16,
    hotspot_y: u16,
    rgba: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + rgba.len());
    out.extend_from_slice(&[POINTER, 0]);
    for v in [width, height, hotspot_x, hotspot_y] {
        push_u16(&mut out, v);
    }
    out.extend_from_slice(rgba);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_frame_sink_starts_with_the_current_size_and_pointer() {
        use std::sync::{Arc, Mutex};
        let first: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let second: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let (a, b) = (first.clone(), second.clone());
        let shared = SharedFrames::new(Box::new(move |m| {
            a.lock().unwrap().push(m);
            true
        }));
        assert!(shared.send(size_message(800, 600)));
        assert!(shared.send(vec![RECTS, 0, 0, 0]));
        assert!(shared.send(simple_message(POINTER_HIDDEN)));
        assert!(shared.replace(Box::new(move |m| {
            b.lock().unwrap().push(m);
            true
        })));
        assert!(shared.send(vec![RECTS, 0, 0, 0]));
        assert_eq!(first.lock().unwrap().len(), 3);
        assert_eq!(
            *second.lock().unwrap(),
            vec![
                size_message(800, 600),
                simple_message(POINTER_HIDDEN),
                vec![RECTS, 0, 0, 0]
            ]
        );
    }
    use ironrdp::graphics::image_processing::PixelFormat;

    fn r(x0: u16, y0: u16, x1: u16, y1: u16) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    #[test]
    fn touching_rects_merge_and_distant_ones_do_not() {
        let mut d = DirtyRegion::default();
        d.add_rect(r(0, 0, 10, 10));
        d.add_rect(r(10, 0, 20, 10));
        d.add_rect(r(100, 100, 110, 110));
        assert_eq!(d.rects.len(), 2);
        assert!(d.rects.contains(&r(0, 0, 20, 10)));
        // A rect bridging both merges everything.
        d.add_rect(r(15, 5, 105, 105));
        assert_eq!(d.rects, vec![r(0, 0, 110, 110)]);
    }

    #[test]
    fn many_rects_collapse_to_bounding_box() {
        let mut d = DirtyRegion::default();
        for i in 0..30u16 {
            d.add_rect(r(i * 10, i * 10, i * 10 + 2, i * 10 + 2));
        }
        assert!(d.rects.len() <= MAX_RECTS);
    }

    #[test]
    fn rect_message_layout() {
        let image = DecodedImage::new(PixelFormat::RgbA32, 4, 4);
        let mut d = DirtyRegion::default();
        d.add_rect(r(1, 1, 3, 2));
        let msg = d.take_message(&image).unwrap();
        assert_eq!(&msg[..4], &[RECTS, 0, 1, 0]);
        assert_eq!(&msg[4..12], &[1, 0, 1, 0, 2, 0, 1, 0]);
        assert_eq!(msg.len(), 12 + 2 * 4);
        assert_eq!(msg[15], 0xFF);
        assert!(d.is_empty());

        // Clipped away entirely.
        d.add_rect(r(10, 10, 20, 20));
        assert!(d.take_message(&image).is_none());
    }

    #[test]
    fn pointer_message_layout() {
        let p = DecodedPointer {
            width: 1,
            height: 1,
            hotspot_x: 3,
            hotspot_y: 0,
            bitmap_data: vec![64, 0, 128, 128],
        };
        assert_eq!(
            pointer_message(&p),
            [POINTER, 0, 1, 0, 1, 0, 3, 0, 0, 0, 64, 0, 128, 128]
        );
    }
}
