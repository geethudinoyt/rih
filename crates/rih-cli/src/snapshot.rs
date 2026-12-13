//! Small dependency-free renderer and PNG encoder for the built-in CLI snapshot.

const WIDTH: usize = 480;
const HEIGHT: usize = 320;

struct Canvas {
    pixels: Vec<u8>,
}

impl Canvas {
    fn new() -> Self {
        let mut canvas = Self {
            pixels: vec![0; WIDTH * HEIGHT * 3],
        };
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let shade = (x * 9 + y * 5) / (WIDTH + HEIGHT);
                canvas.set(x as i32, y as i32, [10 + shade as u8, 15, 29 + shade as u8]);
            }
        }
        canvas
    }

    fn set(&mut self, x: i32, y: i32, color: [u8; 3]) {
        if x < 0 || y < 0 || x >= WIDTH as i32 || y >= HEIGHT as i32 {
            return;
        }
        let index = (y as usize * WIDTH + x as usize) * 3;
        self.pixels[index..index + 3].copy_from_slice(&color);
    }

    fn blend(&mut self, x: i32, y: i32, color: [u8; 3], alpha: u8) {
        if x < 0 || y < 0 || x >= WIDTH as i32 || y >= HEIGHT as i32 {
            return;
        }
        let index = (y as usize * WIDTH + x as usize) * 3;
        let inverse = 255 - alpha as u16;
        for (channel, source) in color.iter().enumerate() {
            let destination = self.pixels[index + channel] as u16;
            self.pixels[index + channel] =
                ((*source as u16 * alpha as u16 + destination * inverse + 127) / 255) as u8;
        }
    }

    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: [u8; 3]) {
        for py in y.max(0)..(y + height).min(HEIGHT as i32) {
            for px in x.max(0)..(x + width).min(WIDTH as i32) {
                self.set(px, py, color);
            }
        }
    }

    fn rounded_rect(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        radius: i32,
        color: [u8; 3],
    ) {
        let right = x + width - 1;
        let bottom = y + height - 1;
        let r = radius.max(0).min(width / 2).min(height / 2);
        let r2 = r * r;
        for py in y.max(0)..(y + height).min(HEIGHT as i32) {
            for px in x.max(0)..(x + width).min(WIDTH as i32) {
                let cx = px.clamp(x + r, right - r);
                let cy = py.clamp(y + r, bottom - r);
                let dx = px - cx;
                let dy = py - cy;
                if dx * dx + dy * dy <= r2 {
                    self.set(px, py, color);
                }
            }
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, radius: i32, color: [u8; 3]) {
        let radius2 = radius * radius;
        for y in (cy - radius).max(0)..(cy + radius + 1).min(HEIGHT as i32) {
            for x in (cx - radius).max(0)..(cx + radius + 1).min(WIDTH as i32) {
                let dx = x - cx;
                let dy = y - cy;
                if dx * dx + dy * dy <= radius2 {
                    self.set(x, y, color);
                }
            }
        }
    }

    fn line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            self.circle(x0, y0, 2, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x0 += sx;
            }
            if twice <= dx {
                error += dx;
                y0 += sy;
            }
        }
    }

    fn translucent_rect(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        color: [u8; 3],
        alpha: u8,
    ) {
        for py in y.max(0)..(y + height).min(HEIGHT as i32) {
            for px in x.max(0)..(x + width).min(WIDTH as i32) {
                self.blend(px, py, color, alpha);
            }
        }
    }
}

/// Render a fixed geometric dashboard and encode it as a deterministic PNG.
pub(super) fn render_demo_png() -> Vec<u8> {
    let mut canvas = Canvas::new();

    canvas.rounded_rect(12, 12, 456, 296, 18, [25, 34, 53]);
    canvas.rect(12, 32, 456, 1, [42, 53, 74]);
    canvas.rect(98, 33, 1, 275, [42, 53, 74]);
    canvas.rounded_rect(26, 25, 12, 12, 4, [73, 151, 255]);
    canvas.rect(45, 27, 35, 4, [175, 191, 218]);
    canvas.rect(45, 34, 23, 3, [93, 111, 145]);

    for (index, y) in [56, 85, 114, 143, 172].iter().enumerate() {
        let color = if index == 1 {
            [55, 79, 117]
        } else {
            [35, 47, 68]
        };
        canvas.rounded_rect(22, *y, 68, 21, 6, color);
        canvas.circle(32, *y + 10, 3, [93, 160, 255]);
        canvas.rect(41, *y + 8, 33, 3, [126, 144, 174]);
    }

    canvas.rect(118, 52, 98, 5, [194, 207, 229]);
    canvas.rect(118, 62, 61, 3, [94, 112, 143]);
    canvas.circle(432, 57, 8, [48, 64, 91]);
    canvas.circle(432, 57, 3, [108, 177, 255]);

    let cards = [
        (116, [56, 130, 232]),
        (226, [50, 190, 160]),
        (336, [167, 115, 245]),
    ];
    for (x, accent) in cards {
        canvas.rounded_rect(x, 77, 100, 58, 9, [33, 45, 66]);
        canvas.rounded_rect(x + 10, 88, 10, 10, 3, accent);
        canvas.rect(x + 10, 108, 49, 5, [194, 207, 229]);
        canvas.rect(x + 10, 119, 68, 3, [82, 100, 130]);
    }

    canvas.rounded_rect(116, 147, 220, 143, 10, [31, 43, 63]);
    canvas.rect(128, 160, 74, 4, [180, 195, 220]);
    canvas.rect(128, 169, 42, 3, [91, 108, 138]);
    for y in [195, 220, 245, 270] {
        canvas.translucent_rect(130, y, 191, 1, [111, 130, 163], 60);
    }
    let points = [
        (132, 251),
        (158, 242),
        (183, 248),
        (209, 220),
        (235, 229),
        (260, 199),
        (286, 208),
        (314, 183),
    ];
    for pair in points.windows(2) {
        canvas.line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, [93, 172, 255]);
    }
    canvas.circle(314, 183, 5, [210, 231, 255]);

    canvas.rounded_rect(346, 147, 108, 143, 10, [31, 43, 63]);
    canvas.rect(358, 160, 58, 4, [180, 195, 220]);
    canvas.circle(400, 211, 29, [45, 62, 88]);
    canvas.circle(400, 211, 20, [51, 133, 222]);
    canvas.circle(400, 211, 11, [31, 43, 63]);
    canvas.rounded_rect(361, 255, 77, 5, 2, [54, 69, 95]);
    canvas.rounded_rect(361, 255, 51, 5, 2, [79, 194, 165]);

    encode_png(WIDTH as u32, HEIGHT as u32, &canvas.pixels)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let mut signed = Vec::with_capacity(4 + payload.len());
    signed.extend_from_slice(kind);
    signed.extend_from_slice(payload);
    out.extend_from_slice(&signed);
    out.extend_from_slice(&crc32(&signed).to_be_bytes());
}

/// Encode opaque RGB pixels using PNG filter zero and stored DEFLATE blocks.
fn encode_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row_bytes = width as usize * 3;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in rgb.chunks_exact(row_bytes) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        let length = block.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &header);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_u32(bytes: &[u8]) -> u32 {
        u32::from_be_bytes(bytes.try_into().unwrap())
    }

    fn decode_stored_png(png: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let mut width = 0;
        let mut height = 0;
        let mut zlib = Vec::new();
        let mut offset = 8;
        while offset < png.len() {
            let length = read_u32(&png[offset..offset + 4]) as usize;
            let kind = &png[offset + 4..offset + 8];
            let data = &png[offset + 8..offset + 8 + length];
            match kind {
                b"IHDR" => {
                    width = read_u32(&data[..4]);
                    height = read_u32(&data[4..8]);
                    assert_eq!(&data[8..13], &[8, 2, 0, 0, 0]);
                }
                b"IDAT" => zlib.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
            offset += 12 + length;
        }

        assert_eq!(&zlib[..2], &[0x78, 0x01]);
        let mut decoded = Vec::new();
        let mut cursor = 2;
        loop {
            let header = zlib[cursor];
            cursor += 1;
            let final_block = header & 1 != 0;
            assert_eq!(header & 0xFE, 0);
            let length = u16::from_le_bytes([zlib[cursor], zlib[cursor + 1]]);
            let inverse = u16::from_le_bytes([zlib[cursor + 2], zlib[cursor + 3]]);
            assert_eq!(length, !inverse);
            cursor += 4;
            decoded.extend_from_slice(&zlib[cursor..cursor + length as usize]);
            cursor += length as usize;
            if final_block {
                break;
            }
        }
        assert_eq!(read_u32(&zlib[cursor..cursor + 4]), adler32(&decoded));
        (width, height, decoded)
    }

    #[test]
    fn png_signature_and_decoded_dimensions_are_valid() {
        let png = render_demo_png();
        let (width, height, decoded) = decode_stored_png(&png);
        assert_eq!((width, height), (WIDTH as u32, HEIGHT as u32));
        assert_eq!(decoded.len(), HEIGHT * (1 + WIDTH * 3));
        let stride = WIDTH * 3 + 1;
        assert!(decoded.chunks(stride).all(|row| row[0] == 0));
    }

    #[test]
    fn repeated_renders_are_byte_identical() {
        assert_eq!(render_demo_png(), render_demo_png());
    }
}
