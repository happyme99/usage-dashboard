pub const WIDTH: usize = 1104;
pub const HEIGHT: usize = 258;
pub const BACK: [u8; 3] = [18, 23, 32];

pub struct Raster {
    pub pixels: Vec<u8>,
    depth: Vec<f32>,
}
impl Raster {
    pub fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT * 3],
            depth: vec![f32::NEG_INFINITY; WIDTH * HEIGHT],
        }
    }
    pub fn clear(&mut self) {
        for pixel in self.pixels.as_chunks_mut::<3>().0 {
            pixel.copy_from_slice(&BACK);
        }
        self.depth.fill(f32::NEG_INFINITY);
    }
    fn blend(&mut self, x: usize, y: usize, color: [u8; 3], alpha: f64) {
        let pixel = &mut self.pixels[(y * WIDTH + x) * 3..][..3];
        for i in 0..3 {
            pixel[i] = (pixel[i] as f64 + (color[i] as f64 - pixel[i] as f64) * alpha) as u8;
        }
    }
    pub fn dot(&mut self, [x, y, z]: [f64; 3], radius: f64, color: [u8; 3], alpha: f64) {
        let extent = radius + 0.5;
        let left = (x - extent).floor().clamp(0.0, WIDTH as f64) as usize;
        let right = (x + extent).ceil().clamp(0.0, WIDTH as f64) as usize;
        let top = (y - extent).floor().clamp(0.0, HEIGHT as f64) as usize;
        let bottom = (y + extent).ceil().clamp(0.0, HEIGHT as f64) as usize;
        for py in top..bottom {
            for px in left..right {
                let coverage =
                    (extent - (px as f64 + 0.5 - x).hypot(py as f64 + 0.5 - y)).clamp(0.0, 1.0);
                let index = py * WIDTH + px;
                if coverage > 0.0 && z as f32 >= self.depth[index] {
                    self.blend(px, py, color, coverage * alpha.clamp(0.0, 1.0));
                    self.depth[index] = z as f32;
                }
            }
        }
    }
    pub fn line(&mut self, a: [f64; 3], b: [f64; 3], radius: f64, color: [u8; 3], alpha: f64) {
        let steps = ((a[0] - b[0]).hypot(a[1] - b[1]) * 1.5).ceil() as usize;
        for step in 0..=steps {
            let t = step as f64 / steps.max(1) as f64;
            self.dot(
                std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t),
                radius,
                color,
                alpha,
            );
        }
    }
    pub fn glow(&mut self, [x, y, _]: [f64; 3], strength: f64) {
        let radius = 24.0;
        for py in (y - radius).max(0.0) as usize..(y + radius).min(HEIGHT as f64) as usize {
            for px in (x - radius).max(0.0) as usize..(x + radius).min(WIDTH as f64) as usize {
                let distance = (px as f64 - x).hypot(py as f64 - y) / radius;
                self.blend(
                    px,
                    py,
                    [255, 214, 135],
                    (-distance * distance * 5.0).exp() * strength * 0.18,
                );
            }
        }
    }
    pub fn text(&mut self, x: usize, y: usize, text: &str, color: [u8; 3]) {
        const FONT: &[u8; 96 * 8 * 14] = include_bytes!("../assets/mono-8x14.bin");
        for (column, ch) in text.bytes().enumerate() {
            let Some(glyph) = ch.checked_sub(32).filter(|ch| *ch < 96) else {
                continue;
            };
            for dy in 0..14 {
                for dx in 0..8 {
                    let (px, py) = (x + column * 8 + dx, y + dy);
                    let alpha = FONT[glyph as usize * 112 + dy * 8 + dx];
                    if px < WIDTH && py < HEIGHT && alpha > 0 {
                        self.blend(px, py, color, alpha as f64 / 255.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drawing_is_clipped_antialiased_and_depth_tested() {
        let mut image = Raster::new();
        image.clear();
        image.dot([20.25, 20.25, 10.0], 2.0, [255, 0, 0], 1.0);
        let front = image.pixels.clone();
        image.dot([20.25, 20.25, -10.0], 2.0, [0, 255, 0], 1.0);
        assert_eq!(image.pixels, front, "rear dots must stay behind front dots");
        assert!(front
            .as_chunks::<3>()
            .0
            .iter()
            .any(|rgb| rgb[0] > BACK[0] && rgb[0] < 255));
        image.dot([-100.0, -100.0, 0.0], 2.0, [255; 3], 1.0);
        assert_eq!(image.pixels, front);
        image.line([0.0, 0.0, 20.0], [8.0, 8.0, 20.0], 0.5, [255; 3], 1.0);
        for i in 0..8 {
            assert!(image.pixels[(i * WIDTH + i) * 3] > BACK[0]);
        }
        image.text(WIDTH - 4, HEIGHT - 2, "CLIPPED", [255; 3]);
        image.clear();
        assert!(image
            .pixels
            .as_chunks::<3>()
            .0
            .iter()
            .all(|rgb| *rgb == BACK));
    }
}
