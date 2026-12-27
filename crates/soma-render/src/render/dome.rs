use std::num::NonZeroUsize;
use std::panic::resume_unwind;
use std::sync::Arc;
use std::thread::{self, available_parallelism};

use slango::{Buffer, Call};

use super::light::TRANSLATE;
use super::spectrum::CoefficientTable;
use super::upload::{Memory, checked_u32};
use super::{ColorMode, Warning};
use crate::math::Rgb;
use crate::scene::Image;
use crate::{Error, ErrorKind, Result};

mod decode;
mod distribution;
mod radiance;

use decode::{Decoder, Pixels};
use distribution::Distribution;

const TEXEL_BYTES: u64 = 16;
const MAX_TEXELS: u64 = u32::MAX as u64 / TEXEL_BYTES;

pub(super) fn shader_constants() -> String {
    let unit = f64::from(distribution::TOTAL).recip();
    format!("public static const float DOME_UNIT = {unit:?};\n")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DomeImage {
    Black,
    Lit { index: u32, brightness: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Check,
    Render,
}

#[derive(Debug)]
pub(super) struct DomeTable {
    purpose: Purpose,
    most_texels: u64,
    texel_count: u64,
    read: Vec<(Arc<[u8]>, DomeImage)>,
    records: Vec<[u32; 4]>,
    texels: Vec<[f32; 4]>,
    distribution: Distribution,
    negative_values: u64,
    exposures: Vec<Warning>,
}

pub(super) struct DomeBuffers {
    records: Buffer<[u32; 4]>,
    texels: Buffer<[f32; 4]>,
    rows: Buffer<u32>,
    columns: Buffer<u32>,
}

impl DomeTable {
    pub(super) fn new(purpose: Purpose) -> Self {
        Self {
            purpose,
            most_texels: MAX_TEXELS,
            texel_count: 0,
            read: Vec::new(),
            records: Vec::new(),
            texels: Vec::new(),
            distribution: Distribution::default(),
            negative_values: 0,
            exposures: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, light: &str, image: &Image) -> Result<DomeImage> {
        let known = |(bytes, _): &&(Arc<[u8]>, DomeImage)| Arc::ptr_eq(bytes, &image.bytes);
        if let Some(&(_, dome)) = self.read.iter().find(known) {
            return Ok(dome);
        }
        let decoder = Decoder::new(light, image)?;
        let texel_count = self.texel_count + decoder.texel_count();
        if texel_count > self.most_texels {
            let limit = self.most_texels;
            let detail =
                format!("the images of the dome lights have more than {limit} pixels together");
            return Err(Error::new(ErrorKind::SceneTooLarge, TRANSLATE, detail));
        }
        if let Some(exposure) = decoder.ignored_exposure {
            self.exposures.push(Warning::IgnoredExposure {
                image: image.name.clone(),
                exposure,
            });
        }
        let pixels = decoder.decode()?;
        self.negative_values += pixels.negative_values;
        let largest = pixels
            .texels
            .as_flattened()
            .iter()
            .fold(0.0_f32, |largest, &value| largest.max(value));
        let dome = if largest > 0.0 {
            self.texel_count = texel_count;
            DomeImage::Lit {
                index: self.store(pixels),
                brightness: 2.0 * largest,
            }
        } else {
            DomeImage::Black
        };
        self.read.push((Arc::clone(&image.bytes), dome));
        Ok(dome)
    }

    fn store(&mut self, pixels: Pixels) -> u32 {
        let index = checked_u32(self.records.len());
        if self.purpose == Purpose::Render {
            let Pixels {
                size: [width, height],
                texels,
                ..
            } = pixels;
            let first_texel = checked_u32(self.texels.len());
            let first_row = self.distribution.add([width, height], &texels);
            self.records.push([first_texel, first_row, width, height]);
            if self.texels.is_empty() {
                self.texels = texels;
            } else {
                self.texels.extend(texels);
            }
        }
        index
    }

    pub(super) fn warnings(&self) -> Vec<Warning> {
        let count = self.negative_values;
        let negative = (count > 0).then_some(Warning::NegativeDomeValues { count });
        self.exposures.iter().cloned().chain(negative).collect()
    }

    pub(super) fn convert(&mut self, color: ColorMode) -> Result<()> {
        if color == ColorMode::Rgb || self.texels.is_empty() {
            return Ok(());
        }
        let table = CoefficientTable::shared();
        let threads = available_parallelism().map_or(1, NonZeroUsize::get);
        let share = self.texels.len().div_ceil(threads);
        thread::scope(|scope| {
            let workers: Vec<_> = self
                .texels
                .chunks_mut(share)
                .map(|texels| scope.spawn(|| to_spectra(table, texels)))
                .collect();
            workers
                .into_iter()
                .try_for_each(|worker| worker.join().unwrap_or_else(|panic| resume_unwind(panic)))
        })
    }

    pub(super) fn byte_count(&self) -> u64 {
        [
            size_of_val(self.records.as_slice()),
            size_of_val(self.texels.as_slice()),
            size_of_val(self.distribution.rows.as_slice()),
            size_of_val(self.distribution.columns.as_slice()),
        ]
        .into_iter()
        .map(|bytes| u64::from(checked_u32(bytes)))
        .sum()
    }

    pub(super) fn upload(&self, memory: &Memory<'_>) -> Result<DomeBuffers> {
        Ok(DomeBuffers {
            records: memory.geometry(&self.records)?,
            texels: memory.geometry(&self.texels)?,
            rows: memory.geometry(&self.distribution.rows)?,
            columns: memory.geometry(&self.distribution.columns)?,
        })
    }
}

fn to_spectra(table: &CoefficientTable, texels: &mut [[f32; 4]]) -> Result<()> {
    for texel in texels {
        let [r, g, b, _] = *texel;
        *texel = table.emission(Rgb { r, g, b })?.elements();
    }
    Ok(())
}

impl DomeBuffers {
    pub(super) fn bind<'call>(&'call self, call: &mut Call<'call>) {
        call.bind("inputs.lights.domes", &self.records)
            .bind("inputs.lights.domeTexels", &self.texels)
            .bind("inputs.lights.domeRows", &self.rows)
            .bind("inputs.lights.domeColumns", &self.columns);
    }
}

#[cfg(test)]
mod tests {
    use super::{DomeImage, DomeTable, MAX_TEXELS, Purpose};
    use crate::ErrorKind;
    use crate::math::Rgb;
    use crate::render::material::grey;
    use crate::render::spectrum::CoefficientTable;
    use crate::render::testing::{sky_image, spectral};
    use crate::render::{ColorMode, Warning};
    use crate::scene::Image;

    #[test]
    fn add_stores_an_image_once_and_places_the_next_behind_it() {
        let first = sky_image([3, 2], |_, _| grey(4.0));
        let black = sky_image([5, 5], |_, _| grey(-1.0));
        let second = sky_image([2, 4], |_, row| grey(if row == 3 { 0.25 } else { 0.0 }));
        let mut table = DomeTable::new(Purpose::Render);
        let mut add = |image| table.add("dome", image).unwrap();
        let lit = |index, brightness| DomeImage::Lit { index, brightness };
        for _ in 0..2 {
            assert_eq!(add(&first), lit(0, 8.0));
            assert_eq!(add(&black), DomeImage::Black);
            assert_eq!(add(&second), lit(1, 0.5));
        }
        assert_eq!(table.records, [[0, 0, 3, 2], [6, 2, 2, 4]]);
        assert_eq!(table.negative_values, 75);
        assert_eq!(table.texels.len(), 14);
        assert_eq!(table.distribution.rows.len(), 6);
        assert_eq!(table.distribution.columns.len(), 14);
        assert_eq!(table.byte_count(), 2 * 16 + 14 * 16 + 6 * 4 + 14 * 4);
    }

    #[test]
    fn add_keeps_no_pixels_for_a_check() {
        let [first, second] = [4.0, 0.25].map(|value| sky_image([3, 2], |_, _| grey(value)));
        let tables = [Purpose::Check, Purpose::Render].map(|purpose| {
            let mut table = DomeTable::new(purpose);
            for (image, expected) in [(&first, 8.0), (&second, 0.5)] {
                let DomeImage::Lit { brightness, .. } = table.add("dome", image).unwrap() else {
                    panic!("the image is black");
                };
                assert_eq!(brightness, expected);
            }
            assert_eq!(table.texel_count, 12);
            table
        });
        assert_eq!(tables.map(|table| table.byte_count() > 0), [false, true]);
    }

    #[test]
    fn add_rejects_too_many_pixels_before_it_decodes_them() {
        let image = sky_image([3, 2], |_, _| grey(4.0));
        let header_only = |size: &str| Image {
            name: "sky".into(),
            bytes: format!("#?RADIANCE\n\n{size}\n").into_bytes().into(),
        };
        let mut table = DomeTable::new(Purpose::Check);
        assert_eq!(table.most_texels, MAX_TEXELS);
        table.most_texels = 10;
        table.add("dome", &image).unwrap();
        table.add("dome", &image).unwrap();
        for (size, kind) in [
            ("-Y 1 +X 4", ErrorKind::InvalidImage),
            ("-Y 1 +X 5", ErrorKind::SceneTooLarge),
        ] {
            let error = table.add("dome", &header_only(size)).unwrap_err();
            assert_eq!(error.kind(), kind, "{size}");
        }
    }

    #[test]
    fn convert_gives_each_texel_the_spectrum_of_its_color() {
        let colors = |column: usize| match column {
            0 => Rgb {
                r: 0.0,
                g: 0.5,
                b: 0.25,
            },
            99 => grey(3.0),
            _ => Rgb {
                r: 1.0,
                ..Rgb::default()
            },
        };
        let mut table = DomeTable::new(Purpose::Render);
        let image = sky_image([100, 1], |column, _| colors(column));
        table.add("dome", &image).unwrap();
        table.convert(ColorMode::Rgb).unwrap();
        for (column, texel) in table.texels.iter().enumerate() {
            let Rgb { r, g, b } = colors(column);
            assert_eq!(*texel, [r, g, b, 0.0]);
        }
        table.convert(spectral(4)).unwrap();
        assert_eq!(
            [0, 1, 99].map(|column| table.texels[column][3]),
            [1.0, 2.0, 6.0]
        );
        let shared = CoefficientTable::shared();
        for (column, texel) in table.texels.iter().enumerate() {
            let expected = shared.emission(colors(column)).unwrap().elements();
            assert_eq!(*texel, expected, "{column}");
        }
    }

    #[test]
    fn warnings_name_each_exposure_once_and_count_all_negative_values() {
        let exposed = |name: &str, exposure: &str| Image {
            name: name.into(),
            bytes: format!("#?RADIANCE\nEXPOSURE={exposure}\n\n-Y 1 +X 1\n\u{1}\u{1}\u{2}\u{3}")
                .into_bytes()
                .into(),
        };
        let negative = sky_image([2, 1], |_, _| grey(-1.0));
        let first = exposed("first", "0.25");
        let images = [&first, &negative, &exposed("plain", "1"), &first];
        for purpose in [Purpose::Check, Purpose::Render] {
            let mut table = DomeTable::new(purpose);
            for image in images {
                table.add("dome", image).unwrap();
            }
            let expected = [
                Warning::IgnoredExposure {
                    image: "first".into(),
                    exposure: 0.25,
                },
                Warning::NegativeDomeValues { count: 6 },
            ];
            assert_eq!(table.warnings(), expected);
        }
    }
}
