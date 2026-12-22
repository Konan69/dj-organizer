use std::fs;

use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages,
};
use zeno::{Command, Mask, PathBuilder};

use crate::{Frame, GLYPHS, LYRICS};

const WIDTH: usize = 1792;
const HEIGHT: usize = 384;

pub struct Lettering {
    pub texture: Texture,
    fonts: [Vec<u8>; 4],
    lines: [Vec<u32>; 2],
}

impl Lettering {
    pub fn new(device: &Device) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("lyric coverage and glyph index"),
            size: Extent3d {
                width: WIDTH as u32,
                height: (HEIGHT + 2) as u32,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rg8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let fonts = [
            ["arialbd.ttf", "DejaVuSans-Bold.ttf"],
            ["georgiai.ttf", "DejaVuSerif-Italic.ttf"],
            ["georgiaz.ttf", "DejaVuSerif-BoldItalic.ttf"],
            ["impact.ttf", "DejaVuSansCondensed-Bold.ttf"],
        ]
        .map(|[win, linux]| {
            let dir = std::env::var_os("WINDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_default();
            fs::read(dir.join("Fonts").join(win))
                .or_else(|_| {
                    fs::read(std::path::Path::new("/usr/share/fonts/truetype/dejavu").join(linux))
                })
                .unwrap_or_default()
        });
        Self {
            texture,
            fonts,
            lines: Default::default(),
        }
    }

    pub fn set(&mut self, queue: &Queue, frame: &Frame) {
        for (deck, line) in self.lines.iter_mut().enumerate() {
            let at = LYRICS + deck * (GLYPHS + 1);
            let [_, _, count, style] = frame[at];
            if count == 0. {
                continue;
            }
            let letters = &frame[at + 1..at + 1 + count as usize];
            if line
                .iter()
                .copied()
                .eq(std::iter::once(style as u32).chain(letters.iter().map(|c| c[0] as u32)))
            {
                continue;
            }
            line.clear();
            line.push(style as u32);
            line.extend(letters.iter().map(|c| c[0] as u32));
            let mut pixels = vec![0; WIDTH * (HEIGHT + 2) * 2];
            if let Ok(font) = FontRef::from_index(&self.fonts[style as usize], 0) {
                print_line(font, &line[1..], &mut pixels);
            }
            // Use the same ink for the legible line and the debris it leaves.
            // Two final rows hold the little-endian x and y of each seed.
            let (mask, seeds) = pixels.split_at_mut(WIDTH * HEIGHT * 2);
            let points: Vec<_> = mask
                .chunks_exact(2)
                .enumerate()
                .filter_map(|(i, c)| (c[0] > 100).then_some(i))
                .collect();
            if !points.is_empty() {
                for j in 0..WIDTH {
                    let at = points[j * points.len() / WIDTH];
                    for (row, value) in [at % WIDTH, at / WIDTH].into_iter().enumerate() {
                        let p = 2 * (row * WIDTH + j);
                        seeds[p..p + 2].copy_from_slice(&(value as u16).to_le_bytes());
                    }
                }
            }
            let mut dst = self.texture.as_image_copy();
            dst.origin = Origin3d {
                x: 0,
                y: 0,
                z: deck as u32,
            };
            queue.write_texture(
                dst,
                &pixels,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH as u32 * 2),
                    rows_per_image: None,
                },
                Extent3d {
                    width: WIDTH as u32,
                    height: (HEIGHT + 2) as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

struct Pen(Vec<Command>);
impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to([x, -y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to([x, -y]);
    }
    fn quad_to(&mut self, x: f32, y: f32, a: f32, b: f32) {
        self.0.quad_to([x, -y], [a, -b]);
    }
    fn curve_to(&mut self, x: f32, y: f32, a: f32, b: f32, c: f32, d: f32) {
        self.0.curve_to([x, -y], [a, -b], [c, -d]);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

// The atlas only changes at a line boundary. Timing stays in song space so
// a loop or a seek can reveal earlier words without laying out the line again.
fn print_line(font: FontRef<'_>, letters: &[u32], pixels: &mut [u8]) {
    let map = font.charmap();
    let outlines = font.outline_glyphs();
    let location = LocationRef::default();
    let metrics = font.glyph_metrics(Size::new(100.), location);
    let layout: Vec<_> = letters
        .iter()
        .map(|&c| {
            let id = map.map(c).unwrap_or_default();
            let width = metrics.advance_width(id).unwrap_or(50.) * 0.01;
            (id, width)
        })
        .collect();
    let width = |a: usize, b: usize| layout[a..b].iter().map(|g| g.1).sum::<f32>();
    let n = letters.len();
    let split = if width(0, n) > 14. {
        (1..n - 1)
            .filter(|&j| letters[j] == 32)
            .min_by_key(|&j| j.abs_diff(n / 2))
            .unwrap_or(n)
    } else {
        n
    };
    let mut pen = Pen(Vec::new());
    for (start, end, cy) in if split == n {
        [(0, n, 0.5), (n, n, 0.)]
    } else {
        [(0, split, 0.26), (split + 1, n, 0.74)]
    } {
        if start == end {
            continue;
        }
        let span = width(start, end);
        let size = (WIDTH as f32 * 0.91 / span.max(1.)).min(if split == n { 318. } else { 163. });
        let mut x = (WIDTH as f32 - span * size) * 0.5;
        let baseline = HEIGHT as f32 * cy + size * 0.29;
        for (i, &(id, advance)) in layout[start..end].iter().enumerate() {
            pen.0.clear();
            if let Some(g) = outlines.get(id)
                && g.draw(DrawSettings::unhinted(Size::new(size), location), &mut pen)
                    .is_ok()
                && !pen.0.is_empty()
            {
                let (mask, rect) = Mask::new(&pen.0[..]).render();
                for (k, alpha) in mask.into_iter().enumerate() {
                    if alpha == 0 {
                        continue;
                    }
                    let px = x.round() as i32 + rect.left + (k as u32 % rect.width) as i32;
                    let py = baseline.round() as i32 + rect.top + (k as u32 / rect.width) as i32;
                    if (0..WIDTH as i32).contains(&px) && (0..HEIGHT as i32).contains(&py) {
                        let offset = (py as usize * WIDTH + px as usize) * 2;
                        pixels[offset] = alpha;
                        pixels[offset + 1] = (start + i) as u8;
                    }
                }
            }
            x += size * advance;
        }
    }
}
