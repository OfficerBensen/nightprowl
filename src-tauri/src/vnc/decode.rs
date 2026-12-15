//! The client-side framebuffer and the RFB encodings we accept (RFC 6143 7.7):
//! Raw, CopyRect, RRE, Hextile and ZRLE, plus the Cursor pseudo-encoding.
//!
//! The pixel format is fixed by `rfb::PIXEL_FORMAT`: 32 bits per pixel, little-endian,
//! red/green/blue shifts 0/8/16, so a pixel on the wire is the bytes R, G, B, x and
//! ZRLE's compressed pixel (CPIXEL) is R, G, B.
//!
//! Everything read from the server is bounds-checked: a rect outside the framebuffer,
//! a run past the end of a tile or an oversized compressed block ends the session with
//! a protocol error instead of panicking or allocating without limit.

use flate2::{Decompress, FlushDecompress, Status};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::rdp::frames::{FrameView, Rect};
use crate::ssh::client::SessionError;

/// Largest framebuffer side accepted from a server.
pub const MAX_DIM: u16 = 8192;
/// Largest ZRLE block (compressed) accepted in one rect.
const MAX_ZRLE_BYTES: usize = 64 << 20;
/// Largest cursor shape accepted.
const MAX_CURSOR: u16 = 512;

pub fn protocol(msg: impl Into<String>) -> SessionError {
    SessionError::new("protocol", msg)
}

/// Reads big-endian RFB values, mapping I/O errors to session errors.
pub struct Wire<R> {
    pub inner: R,
}

fn lost(e: &std::io::Error) -> SessionError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        SessionError::new("network", "the server closed the connection")
    } else {
        SessionError::new("network", format!("connection lost: {e}"))
    }
}

impl<R: AsyncRead + Unpin> Wire<R> {
    pub async fn u8(&mut self) -> Result<u8, SessionError> {
        self.inner.read_u8().await.map_err(|e| lost(&e))
    }
    pub async fn u16(&mut self) -> Result<u16, SessionError> {
        self.inner.read_u16().await.map_err(|e| lost(&e))
    }
    pub async fn u32(&mut self) -> Result<u32, SessionError> {
        self.inner.read_u32().await.map_err(|e| lost(&e))
    }
    pub async fn i32(&mut self) -> Result<i32, SessionError> {
        self.inner.read_i32().await.map_err(|e| lost(&e))
    }
    pub async fn fill(&mut self, buf: &mut [u8]) -> Result<(), SessionError> {
        self.inner
            .read_exact(buf)
            .await
            .map(|_| ())
            .map_err(|e| lost(&e))
    }
    pub async fn bytes(&mut self, n: usize) -> Result<Vec<u8>, SessionError> {
        let mut buf = vec![0; n];
        self.fill(&mut buf).await?;
        Ok(buf)
    }
    /// Reads and drops `n` bytes in chunks, without allocating `n` at once.
    pub async fn skip(&mut self, mut n: usize) -> Result<(), SessionError> {
        let mut chunk = [0u8; 4096];
        while n > 0 {
            let k = n.min(chunk.len());
            self.fill(&mut chunk[..k]).await?;
            n -= k;
        }
        Ok(())
    }
    async fn pixel(&mut self) -> Result<[u8; 3], SessionError> {
        let mut p = [0u8; 4];
        self.fill(&mut p).await?;
        Ok([p[0], p[1], p[2]])
    }
}

/// RGBx, 4 bytes per pixel, rows packed.
pub struct Framebuffer {
    pub width: u16,
    pub height: u16,
    pub data: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u16, height: u16) -> Self {
        Framebuffer {
            width,
            height,
            data: vec![0; usize::from(width) * usize::from(height) * 4],
        }
    }

    pub fn view(&self) -> FrameView<'_> {
        FrameView {
            data: &self.data,
            width: self.width,
            height: self.height,
            stride: usize::from(self.width) * 4,
        }
    }

    /// The rect, if it lies inside the framebuffer.
    pub fn rect(&self, x: u16, y: u16, w: u16, h: u16) -> Result<Rect, SessionError> {
        let (x1, y1) = (u32::from(x) + u32::from(w), u32::from(y) + u32::from(h));
        if x1 > u32::from(self.width) || y1 > u32::from(self.height) {
            return Err(protocol(format!(
                "the server sent a rectangle outside the desktop ({w}x{h} at {x},{y})"
            )));
        }
        Ok(Rect {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
        })
    }

    fn offset(&self, x: u16, y: u16) -> usize {
        (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4
    }

    pub fn fill(&mut self, r: Rect, px: [u8; 3]) {
        for y in r.y0..r.y1 {
            let start = self.offset(r.x0, y);
            let end = start + usize::from(r.x1 - r.x0) * 4;
            if let Some(row) = self.data.get_mut(start..end) {
                for p in row.as_chunks_mut::<4>().0 {
                    p[..3].copy_from_slice(&px);
                }
            }
        }
    }

    fn set(&mut self, x: u16, y: u16, px: [u8; 3]) {
        let o = self.offset(x, y);
        if let Some(p) = self.data.get_mut(o..o + 3) {
            p.copy_from_slice(&px);
        }
    }

    /// Copies `src` (rows of 4-byte pixels, exactly the rect's size) into the rect.
    fn put(&mut self, r: Rect, src: &[u8]) {
        let row_len = usize::from(r.x1 - r.x0) * 4;
        for (i, y) in (r.y0..r.y1).enumerate() {
            let start = self.offset(r.x0, y);
            if let (Some(dst), Some(s)) = (
                self.data.get_mut(start..start + row_len),
                src.get(i * row_len..(i + 1) * row_len),
            ) {
                dst.copy_from_slice(s);
            }
        }
    }

    /// CopyRect: `r` gets the pixels at (sx, sy). Overlap is handled by row order.
    fn copy_from(&mut self, r: Rect, sx: u16, sy: u16) {
        let row_len = usize::from(r.x1 - r.x0) * 4;
        let h = r.y1 - r.y0;
        let rows: Box<dyn Iterator<Item = u16>> = if sy < r.y0 {
            Box::new((0..h).rev())
        } else {
            Box::new(0..h)
        };
        for i in rows {
            let src = self.offset(sx, sy + i);
            let dst = self.offset(r.x0, r.y0 + i);
            if src + row_len <= self.data.len() && dst + row_len <= self.data.len() {
                self.data.copy_within(src..src + row_len, dst);
            }
        }
    }
}

pub async fn raw<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    r: Rect,
) -> Result<(), SessionError> {
    let len = usize::from(r.x1 - r.x0) * usize::from(r.y1 - r.y0) * 4;
    let buf = wire.bytes(len).await?;
    fb.put(r, &buf);
    Ok(())
}

pub async fn copy_rect<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    r: Rect,
) -> Result<(), SessionError> {
    let sx = wire.u16().await?;
    let sy = wire.u16().await?;
    // The source must lie inside the framebuffer too.
    fb.rect(sx, sy, r.x1 - r.x0, r.y1 - r.y0)?;
    fb.copy_from(r, sx, sy);
    Ok(())
}

/// A subrect relative to `r`, checked to lie inside it.
fn sub(r: Rect, x: u16, y: u16, w: u16, h: u16) -> Result<Rect, SessionError> {
    let (x0, y0) = (
        u32::from(r.x0) + u32::from(x),
        u32::from(r.y0) + u32::from(y),
    );
    let (x1, y1) = (x0 + u32::from(w), y0 + u32::from(h));
    if x1 > u32::from(r.x1) || y1 > u32::from(r.y1) {
        return Err(protocol(
            "the server sent a subrectangle outside its rectangle",
        ));
    }
    // All four fit in u16 because they are within r.
    Ok(Rect {
        x0: x0 as u16,
        y0: y0 as u16,
        x1: x1 as u16,
        y1: y1 as u16,
    })
}

pub async fn rre<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    r: Rect,
) -> Result<(), SessionError> {
    let count = wire.u32().await?;
    let area = u32::from(r.x1 - r.x0) * u32::from(r.y1 - r.y0);
    if count > area {
        return Err(protocol("the server sent too many RRE subrectangles"));
    }
    let bg = wire.pixel().await?;
    fb.fill(r, bg);
    for _ in 0..count {
        let px = wire.pixel().await?;
        let (x, y, w, h) = (
            wire.u16().await?,
            wire.u16().await?,
            wire.u16().await?,
            wire.u16().await?,
        );
        fb.fill(sub(r, x, y, w, h)?, px);
    }
    Ok(())
}

const HEXTILE_RAW: u8 = 1;
const HEXTILE_BACKGROUND: u8 = 2;
const HEXTILE_FOREGROUND: u8 = 4;
const HEXTILE_ANY_SUBRECTS: u8 = 8;
const HEXTILE_SUBRECTS_COLOURED: u8 = 16;

pub async fn hextile<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    r: Rect,
) -> Result<(), SessionError> {
    // Background and foreground carry over from tile to tile within the rect.
    let mut bg = [0u8; 3];
    let mut fg = [0u8; 3];
    let mut ty = r.y0;
    while ty < r.y1 {
        let th = (r.y1 - ty).min(16);
        let mut tx = r.x0;
        while tx < r.x1 {
            let tw = (r.x1 - tx).min(16);
            let tile = Rect {
                x0: tx,
                y0: ty,
                x1: tx + tw,
                y1: ty + th,
            };
            let mask = wire.u8().await?;
            if mask & HEXTILE_RAW != 0 {
                raw(wire, fb, tile).await?;
            } else {
                if mask & HEXTILE_BACKGROUND != 0 {
                    bg = wire.pixel().await?;
                }
                fb.fill(tile, bg);
                if mask & HEXTILE_FOREGROUND != 0 {
                    fg = wire.pixel().await?;
                }
                if mask & HEXTILE_ANY_SUBRECTS != 0 {
                    let n = wire.u8().await?;
                    for _ in 0..n {
                        let px = if mask & HEXTILE_SUBRECTS_COLOURED != 0 {
                            wire.pixel().await?
                        } else {
                            fg
                        };
                        let xy = wire.u8().await?;
                        let wh = wire.u8().await?;
                        let s = sub(
                            tile,
                            u16::from(xy >> 4),
                            u16::from(xy & 15),
                            u16::from(wh >> 4) + 1,
                            u16::from(wh & 15) + 1,
                        )?;
                        fb.fill(s, px);
                    }
                }
            }
            tx += tw;
        }
        ty += th;
    }
    Ok(())
}

/// ZRLE keeps one zlib stream for the whole connection.
pub struct Zrle {
    inflater: Decompress,
    out: Vec<u8>,
}

impl Default for Zrle {
    fn default() -> Self {
        Zrle {
            inflater: Decompress::new(true),
            out: Vec::new(),
        }
    }
}

impl Zrle {
    /// Inflates `input` (all of it), refusing to produce more than `limit` bytes.
    fn inflate(&mut self, input: &[u8], limit: usize) -> Result<&[u8], SessionError> {
        self.out.clear();
        let mut consumed = 0usize;
        loop {
            if self.out.capacity() - self.out.len() < 16 * 1024 {
                self.out.reserve(64 * 1024);
            }
            let (in_before, out_before) = (self.inflater.total_in(), self.out.len());
            let status = self
                .inflater
                .decompress_vec(&input[consumed..], &mut self.out, FlushDecompress::Sync)
                .map_err(|e| protocol(format!("ZRLE data is corrupt: {e}")))?;
            let used = usize::try_from(self.inflater.total_in() - in_before).unwrap_or(usize::MAX);
            consumed = consumed.saturating_add(used);
            let produced = self.out.len() - out_before;
            if self.out.len() > limit {
                return Err(protocol("ZRLE data expands beyond the rectangle"));
            }
            if status == Status::StreamEnd {
                break;
            }
            // Done once all input is used and nothing more is pending (the output had
            // room left, or another call produced nothing).
            if consumed >= input.len() && (self.out.len() < self.out.capacity() || produced == 0) {
                break;
            }
            if used == 0 && produced == 0 {
                return Err(protocol("ZRLE data is corrupt"));
            }
        }
        Ok(&self.out)
    }
}

/// Bounds-checked reader over inflated ZRLE data.
struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Result<u8, SessionError> {
        let b = *self
            .buf
            .get(self.pos)
            .ok_or_else(|| protocol("ZRLE data ends early"))?;
        self.pos += 1;
        Ok(b)
    }
    fn take(&mut self, n: usize) -> Result<&[u8], SessionError> {
        let s = self
            .buf
            .get(self.pos..self.pos + n)
            .ok_or_else(|| protocol("ZRLE data ends early"))?;
        self.pos += n;
        Ok(s)
    }
    fn cpixel(&mut self) -> Result<[u8; 3], SessionError> {
        let s = self.take(3)?;
        Ok([s[0], s[1], s[2]])
    }
    /// A run length: bytes of 255 add up, the last byte ends it; plus one.
    fn run(&mut self) -> Result<usize, SessionError> {
        let mut n = 1usize;
        loop {
            let b = self.u8()?;
            n += usize::from(b);
            if b != 255 {
                return Ok(n);
            }
        }
    }
}

pub async fn zrle<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    fb: &mut Framebuffer,
    state: &mut Zrle,
    r: Rect,
) -> Result<(), SessionError> {
    let len = usize::try_from(wire.u32().await?).unwrap_or(usize::MAX);
    if len > MAX_ZRLE_BYTES {
        return Err(protocol("the server sent an oversized ZRLE block"));
    }
    let input = wire.bytes(len).await?;
    let (w, h) = (usize::from(r.x1 - r.x0), usize::from(r.y1 - r.y0));
    // Worst case per tile: a 1-byte header plus, per pixel, a CPIXEL and a run byte;
    // palette RLE adds up to 127 CPIXELs. Anything beyond that is not valid ZRLE.
    let tiles = w.div_ceil(64) * h.div_ceil(64);
    let limit = w * h * 4 + tiles * (1 + 127 * 3) + 1024;
    let data = state.inflate(&input, limit)?;
    let mut c = Cursor { buf: data, pos: 0 };

    let mut ty = r.y0;
    while ty < r.y1 {
        let th = (r.y1 - ty).min(64);
        let mut tx = r.x0;
        while tx < r.x1 {
            let tw = (r.x1 - tx).min(64);
            zrle_tile(
                &mut c,
                fb,
                Rect {
                    x0: tx,
                    y0: ty,
                    x1: tx + tw,
                    y1: ty + th,
                },
            )?;
            tx += tw;
        }
        ty += th;
    }
    Ok(())
}

fn zrle_tile(c: &mut Cursor<'_>, fb: &mut Framebuffer, t: Rect) -> Result<(), SessionError> {
    let tw = usize::from(t.x1 - t.x0);
    let count = tw * usize::from(t.y1 - t.y0);
    let at = |i: usize| (t.x0 + (i % tw) as u16, t.y0 + (i / tw) as u16);
    let sub = c.u8()?;
    match sub {
        0 => {
            for i in 0..count {
                let (x, y) = at(i);
                let px = c.cpixel()?;
                fb.set(x, y, px);
            }
        }
        1 => {
            let px = c.cpixel()?;
            fb.fill(t, px);
        }
        2..=16 => {
            let palette: Vec<[u8; 3]> = (0..sub).map(|_| c.cpixel()).collect::<Result<_, _>>()?;
            let bits = match sub {
                2 => 1,
                3 | 4 => 2,
                _ => 4,
            };
            let row_bytes = (tw * bits).div_ceil(8);
            let rows = usize::from(t.y1 - t.y0);
            let packed = c.take(row_bytes * rows)?;
            for row in 0..rows {
                for col in 0..tw {
                    let bit = col * bits;
                    let byte = packed[row * row_bytes + bit / 8];
                    let idx = usize::from((byte >> (8 - bits - bit % 8)) & ((1 << bits) - 1));
                    let px = *palette
                        .get(idx)
                        .ok_or_else(|| protocol("ZRLE palette index out of range"))?;
                    fb.set(t.x0 + col as u16, t.y0 + row as u16, px);
                }
            }
        }
        128 => {
            let mut i = 0;
            while i < count {
                let px = c.cpixel()?;
                let n = c.run()?;
                if n > count - i {
                    return Err(protocol("ZRLE run goes past its tile"));
                }
                for k in i..i + n {
                    let (x, y) = at(k);
                    fb.set(x, y, px);
                }
                i += n;
            }
        }
        130..=255 => {
            let palette: Vec<[u8; 3]> = (0..sub - 128)
                .map(|_| c.cpixel())
                .collect::<Result<_, _>>()?;
            let mut i = 0;
            while i < count {
                let b = c.u8()?;
                let px = *palette
                    .get(usize::from(b & 0x7F))
                    .ok_or_else(|| protocol("ZRLE palette index out of range"))?;
                let n = if b & 0x80 != 0 { c.run()? } else { 1 };
                if n > count - i {
                    return Err(protocol("ZRLE run goes past its tile"));
                }
                for k in i..i + n {
                    let (x, y) = at(k);
                    fb.set(x, y, px);
                }
                i += n;
            }
        }
        _ => return Err(protocol(format!("unknown ZRLE tile type {sub}"))),
    }
    Ok(())
}

/// Cursor pseudo-encoding: the shape as straight-alpha RGBA, for a pointer message.
/// `None` for an empty (hidden) cursor.
pub async fn cursor<R: AsyncRead + Unpin>(
    wire: &mut Wire<R>,
    w: u16,
    h: u16,
) -> Result<Option<Vec<u8>>, SessionError> {
    if w > MAX_CURSOR || h > MAX_CURSOR {
        return Err(protocol("the server sent an oversized cursor"));
    }
    let (wu, hu) = (usize::from(w), usize::from(h));
    let pixels = wire.bytes(wu * hu * 4).await?;
    let mask_row = wu.div_ceil(8);
    let mask = wire.bytes(mask_row * hu).await?;
    if w == 0 || h == 0 {
        return Ok(None);
    }
    Ok(Some(cursor_rgba(&pixels, &mask, wu, hu)))
}

fn cursor_rgba(pixels: &[u8], mask: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mask_row = w.div_ceil(8);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let p = &pixels[(y * w + x) * 4..(y * w + x) * 4 + 3];
            let visible = mask[y * mask_row + x / 8] & (0x80 >> (x % 8)) != 0;
            out.extend_from_slice(&[p[0], p[1], p[2], if visible { 0xFF } else { 0 }]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    fn wire(bytes: Vec<u8>) -> Wire<std::io::Cursor<Vec<u8>>> {
        Wire {
            inner: std::io::Cursor::new(bytes),
        }
    }

    fn px(fb: &Framebuffer, x: u16, y: u16) -> [u8; 3] {
        let o = fb.offset(x, y);
        [fb.data[o], fb.data[o + 1], fb.data[o + 2]]
    }

    #[tokio::test]
    async fn raw_and_copy_rect() {
        let mut fb = Framebuffer::new(4, 4);
        let r = fb.rect(0, 0, 2, 1).unwrap();
        raw(&mut wire(vec![1, 2, 3, 0, 4, 5, 6, 0]), &mut fb, r)
            .await
            .unwrap();
        assert_eq!(px(&fb, 1, 0), [4, 5, 6]);
        let r = fb.rect(2, 3, 2, 1).unwrap();
        copy_rect(&mut wire(vec![0, 0, 0, 0]), &mut fb, r)
            .await
            .unwrap();
        assert_eq!(px(&fb, 3, 3), [4, 5, 6]);
        // Source outside the framebuffer.
        assert!(
            copy_rect(&mut wire(vec![0, 3, 0, 0]), &mut fb, r)
                .await
                .is_err()
        );
    }

    #[test]
    fn rects_outside_the_framebuffer_are_rejected() {
        let fb = Framebuffer::new(10, 10);
        assert!(fb.rect(5, 5, 5, 5).is_ok());
        assert!(fb.rect(5, 5, 6, 5).is_err());
        assert!(fb.rect(u16::MAX, 0, 2, 1).is_err());
    }

    #[tokio::test]
    async fn rre_fills_background_and_subrects() {
        let mut fb = Framebuffer::new(4, 4);
        let r = fb.rect(0, 0, 4, 4).unwrap();
        let mut b = vec![0, 0, 0, 1, 9, 9, 9, 0, 1, 1, 1, 0];
        b.extend_from_slice(&[0, 1, 0, 1, 0, 2, 0, 2]);
        rre(&mut wire(b), &mut fb, r).await.unwrap();
        assert_eq!(px(&fb, 0, 0), [9, 9, 9]);
        assert_eq!(px(&fb, 2, 2), [1, 1, 1]);
        assert_eq!(px(&fb, 3, 3), [9, 9, 9]);
    }

    #[tokio::test]
    async fn hextile_subrects() {
        let mut fb = Framebuffer::new(20, 16);
        let r = fb.rect(0, 0, 20, 16).unwrap();
        let b = vec![
            // Tile 1 (16x16): background, foreground, one 2x2 subrect at 1,1.
            HEXTILE_BACKGROUND | HEXTILE_FOREGROUND | HEXTILE_ANY_SUBRECTS,
            10,
            10,
            10,
            0,
            20,
            20,
            20,
            0,
            1,
            0x11,
            0x11,
            // Tile 2 (4x16): same background, nothing else.
            0,
        ];
        hextile(&mut wire(b), &mut fb, r).await.unwrap();
        assert_eq!(px(&fb, 0, 0), [10, 10, 10]);
        assert_eq!(px(&fb, 2, 2), [20, 20, 20]);
        assert_eq!(px(&fb, 19, 15), [10, 10, 10]);
    }

    fn zlib(data: &[u8], enc: &mut ZlibEncoder<Vec<u8>>) -> Vec<u8> {
        enc.write_all(data).unwrap();
        enc.flush().unwrap();
        std::mem::take(enc.get_mut())
    }

    #[tokio::test]
    async fn zrle_tiles_share_one_stream() {
        let mut fb = Framebuffer::new(70, 2);
        let mut state = Zrle::default();
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());

        // Rect 70x2: tile 1 (64x2) solid, tile 2 (6x2) packed palette of 2 colours.
        let mut t = vec![1, 7, 7, 7];
        t.extend_from_slice(&[2, 1, 1, 1, 2, 2, 2]);
        // 6 pixels per row at 1 bit: 0b101010 then padding; second row all ones.
        t.extend_from_slice(&[0b1010_1000, 0b1111_1100]);
        let z = zlib(&t, &mut enc);
        let mut b = (z.len() as u32).to_be_bytes().to_vec();
        b.extend_from_slice(&z);
        let r = fb.rect(0, 0, 70, 2).unwrap();
        zrle(&mut wire(b), &mut fb, &mut state, r).await.unwrap();
        assert_eq!(px(&fb, 63, 1), [7, 7, 7]);
        assert_eq!(px(&fb, 64, 0), [2, 2, 2]);
        assert_eq!(px(&fb, 65, 0), [1, 1, 1]);
        assert_eq!(px(&fb, 69, 1), [2, 2, 2]);

        // A second rect continues the same zlib stream: plain RLE (runs of 3 and 1).
        let z = zlib(&[128, 5, 5, 5, 2, 9, 9, 9, 0], &mut enc);
        let mut b = (z.len() as u32).to_be_bytes().to_vec();
        b.extend_from_slice(&z);
        let r = fb.rect(0, 0, 2, 2).unwrap();
        zrle(&mut wire(b), &mut fb, &mut state, r).await.unwrap();
        assert_eq!(px(&fb, 0, 1), [5, 5, 5]);
        assert_eq!(px(&fb, 1, 1), [9, 9, 9]);

        // Palette RLE: index 1 with a run of 2, then index 0 once.
        let z = zlib(&[130, 1, 0, 0, 2, 0, 0, 0x81, 1, 0x00], &mut enc);
        let mut b = (z.len() as u32).to_be_bytes().to_vec();
        b.extend_from_slice(&z);
        let r = fb.rect(0, 0, 3, 1).unwrap();
        zrle(&mut wire(b), &mut fb, &mut state, r).await.unwrap();
        assert_eq!(px(&fb, 1, 0), [2, 0, 0]);
        assert_eq!(px(&fb, 2, 0), [1, 0, 0]);
    }

    #[tokio::test]
    async fn zrle_rejects_runs_past_the_tile() {
        let mut fb = Framebuffer::new(2, 2);
        let mut state = Zrle::default();
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        let z = zlib(&[128, 5, 5, 5, 10], &mut enc);
        let mut b = (z.len() as u32).to_be_bytes().to_vec();
        b.extend_from_slice(&z);
        let r = fb.rect(0, 0, 2, 2).unwrap();
        assert!(zrle(&mut wire(b), &mut fb, &mut state, r).await.is_err());
    }

    #[test]
    fn cursor_mask_becomes_alpha() {
        let pixels = [1, 2, 3, 0, 4, 5, 6, 0];
        let out = cursor_rgba(&pixels, &[0b1000_0000], 2, 1);
        assert_eq!(out, vec![1, 2, 3, 255, 4, 5, 6, 0]);
    }
}
