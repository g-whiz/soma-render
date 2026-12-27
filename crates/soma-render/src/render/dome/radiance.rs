use std::ops::RangeInclusive;

use super::decode::{Attempt, Problem};
use crate::render::grid::round;
use crate::scene::check::to_index;

const MARKER: [u8; 3] = [1, 1, 1];
const MOST_MARKERS: u32 = 2;
const WIDTHS_WITH_SEPARATE_COMPONENTS: RangeInclusive<usize> = 8..=32_767;
const LONGEST_COPY: u8 = 128;
const EXPONENT_OF_ONE: i32 = 136;

type Pixel = [u8; 4];

struct Scanlines<'a> {
    bytes: &'a [u8],
}

pub(super) fn read_pixels(bytes: &[u8], [width, height]: [u32; 2]) -> Attempt<Vec<[f32; 4]>> {
    let scales = scales();
    let mut scanlines = Scanlines { bytes };
    let mut line = vec![[0; 4]; to_index(width)];
    let mut texels = Vec::with_capacity(line.len() * to_index(height));
    for _ in 0..height {
        scanlines.read(&mut line)?;
        texels.extend(line.iter().map(|&[red, green, blue, exponent]| {
            let scale = scales[usize::from(exponent)];
            let [red, green, blue] = [red, green, blue].map(|value| f32::from(value) * scale);
            [red, green, blue, 0.0]
        }));
    }
    Ok(texels)
}

fn scales() -> [f32; 256] {
    let mut exponent = -EXPONENT_OF_ONE;
    let mut scales = [0.0; 256];
    for scale in &mut scales[1..] {
        exponent += 1;
        *scale = round(2.0_f64.powi(exponent));
    }
    scales
}

fn damaged_run() -> Problem {
    "has a damaged run of pixels".into()
}

impl Scanlines<'_> {
    fn take<const N: usize>(&mut self) -> Attempt<[u8; N]> {
        let (first, rest) = self
            .bytes
            .split_first_chunk()
            .ok_or("ends before its last pixel")?;
        self.bytes = rest;
        Ok(*first)
    }

    fn read(&mut self, line: &mut [Pixel]) -> Attempt<()> {
        let first = self.take()?;
        match first {
            [2, 2, high @ 0..=127, low]
                if WIDTHS_WITH_SEPARATE_COMPONENTS.contains(&line.len()) =>
            {
                if usize::from(u16::from_be_bytes([high, low])) != line.len() {
                    return Err(damaged_run());
                }
                (0..first.len()).try_for_each(|component| self.read_component(line, component))
            }
            _ => self.read_whole_pixels(first, line),
        }
    }

    fn read_component(&mut self, line: &mut [Pixel], component: usize) -> Attempt<()> {
        let mut rest = line;
        while !rest.is_empty() {
            let [code] = self.take()?;
            let length = if code > LONGEST_COPY {
                code - LONGEST_COPY
            } else {
                code
            };
            let (pixels, later) = rest
                .split_at_mut_checked(usize::from(length))
                .filter(|(pixels, _)| !pixels.is_empty())
                .ok_or_else(damaged_run)?;
            if code > LONGEST_COPY {
                let [value] = self.take()?;
                for pixel in pixels {
                    pixel[component] = value;
                }
            } else {
                for pixel in pixels {
                    [pixel[component]] = self.take()?;
                }
            }
            rest = later;
        }
        Ok(())
    }

    fn read_whole_pixels(&mut self, first: Pixel, line: &mut [Pixel]) -> Attempt<()> {
        let mut filled = 0;
        let mut markers = 0;
        let mut last = None;
        let mut next = first;
        loop {
            let [red, green, blue, length] = next;
            let (pixel, count) = if [red, green, blue] == MARKER {
                if markers == MOST_MARKERS {
                    return Err(damaged_run());
                }
                let count = usize::from(length) << (8 * markers);
                markers += 1;
                (last.ok_or_else(damaged_run)?, count)
            } else {
                markers = 0;
                (next, 1)
            };
            let end = filled + count;
            line.get_mut(filled..end)
                .ok_or_else(damaged_run)?
                .fill(pixel);
            filled = end;
            last = Some(pixel);
            if filled == line.len() {
                return Ok(());
            }
            next = self.take()?;
        }
    }
}
