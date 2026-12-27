use std::f64::consts::PI;
use std::mem::swap;

use crate::render::upload::checked_u32;
use crate::scene::check::to_index;

pub(super) const TOTAL: u32 = 1 << 31;

const LUMINANCE: [f64; 3] = [0.2126, 0.7152, 0.0722];

const CENTRE_SHARE: f64 = 0.75;
const NEIGHBOUR_SHARE: f64 = 0.125;

#[derive(Debug, Default)]
pub(super) struct Distribution {
    pub(super) rows: Vec<u32>,
    pub(super) columns: Vec<u32>,
}

impl Distribution {
    pub(super) fn add(&mut self, [width, height]: [u32; 2], texels: &[[f32; 4]]) -> u32 {
        let first_row = checked_u32(self.rows.len());
        self.columns.reserve(texels.len());
        let width = to_index(width);
        let mut lines = texels.chunks_exact(width);
        let mut next: Vec<f64> = lines.next().into_iter().flatten().map(luminance).collect();
        let [mut above, mut centre] = [next.clone(), next.clone()];
        let mut across = Vec::with_capacity(width);
        let mut weights = Vec::with_capacity(width);
        let mut row_weights = Vec::with_capacity(to_index(height));
        for row in 0..height {
            swap(&mut above, &mut centre);
            swap(&mut centre, &mut next);
            next.clear();
            match lines.next() {
                Some(line) => next.extend(line.iter().map(luminance)),
                None => next.extend_from_slice(&centre),
            }
            across.clear();
            across.extend(
                (above.iter().zip(&centre).zip(&next))
                    .map(|((&above, &centre), &below)| blend(above, centre, below)),
            );
            weights.clear();
            weights.extend((0..width).map(|column| {
                let left = column.checked_sub(1).unwrap_or(width - 1);
                let right = (column + 1) % width;
                blend(across[left], across[column], across[right])
            }));
            row_weights.push(weights.iter().sum::<f64>() * solid_angle(row, height));
            append_shares(&mut self.columns, &weights);
        }
        append_shares(&mut self.rows, &row_weights);
        first_row
    }
}

fn luminance([red, green, blue, _]: &[f32; 4]) -> f64 {
    [red, green, blue]
        .into_iter()
        .zip(LUMINANCE)
        .map(|(&value, share)| share * f64::from(value))
        .sum()
}

fn blend(before: f64, centre: f64, after: f64) -> f64 {
    CENTRE_SHARE * centre + NEIGHBOUR_SHARE * (before + after)
}

fn solid_angle(row: u32, height: u32) -> f64 {
    let step = PI / f64::from(height);
    ((f64::from(row) + 0.5) * step).sin() * (0.5 * step).sin()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of the total is from zero to the total, which fits in a u32"
)]
fn append_shares(sums: &mut Vec<u32>, weights: &[f64]) {
    let total: f64 = weights.iter().sum();
    let positive = checked_u32(weights.iter().filter(|&&weight| weight > 0.0).count());
    let spare = f64::from(TOTAL - positive);
    let mut sum = 0.0;
    let mut seen = 0;
    sums.extend(weights.iter().map(|&weight| {
        if weight > 0.0 {
            sum += weight;
            seen += 1;
        }
        if seen == 0 {
            return 0;
        }
        (sum / total * spare) as u32 + seen
    }));
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::{Distribution, TOTAL, append_shares};

    fn shares(sums: &[u32]) -> Vec<u32> {
        let before = std::iter::once(0).chain(sums.iter().copied());
        sums.iter().zip(before).map(|(sum, it)| sum - it).collect()
    }

    #[test]
    fn append_shares_gives_every_positive_weight_a_share_and_no_other() {
        let tiny = f64::from(f32::from_bits(1));
        let huge = f64::from(f32::MAX);
        for weights in [
            vec![0.0, 1.0, 0.0, 3.0, 0.0],
            vec![tiny, huge, 0.0, tiny],
            vec![huge, tiny, tiny, 0.0],
            vec![tiny],
            [vec![1.0e-9; 16_384], vec![1.0e30], vec![0.1; 5]].concat(),
        ] {
            let mut sums = vec![7];
            append_shares(&mut sums, &weights);
            assert_eq!(sums.remove(0), 7);
            assert_eq!(sums.last(), Some(&TOTAL));
            for (share, weight) in shares(&sums).iter().zip(&weights) {
                assert_eq!(*share > 0, *weight > 0.0, "{share} for {weight}");
            }
        }
        let mut sums = Vec::new();
        append_shares(&mut sums, &[0.0; 3]);
        assert_eq!(sums, [0; 3]);
    }

    #[test]
    fn add_follows_the_filtered_luminance_and_the_solid_angle() {
        const WIDTH: usize = 5;
        const HEIGHT: usize = 4;
        const STEPS: u32 = 40;
        let texels: Vec<[f32; 4]> = (0..20_u8)
            .map(|index| {
                let value = f32::from(index * 7 % 5);
                [value, f32::from(index % 3), 0.5 * value, 0.0]
            })
            .collect();
        let filtered = |across: f64, down: f64| {
            let near = |place: f64, index: f64| (1.0 - (place - index).abs()).max(0.0);
            let mut sum = 0.0;
            for row in -1..=4_i8 {
                for column in -1..=5_i8 {
                    let weight = near(across - 0.5, column.into()) * near(down - 0.5, row.into());
                    let from_row = usize::try_from(row.clamp(0, 3)).unwrap();
                    let from_column = usize::try_from(column.rem_euclid(5)).unwrap();
                    let [red, green, blue, _] =
                        texels[WIDTH * from_row + from_column].map(f64::from);
                    sum += weight * (0.2126 * red + 0.7152 * green + 0.0722 * blue);
                }
            }
            sum
        };
        let place = |index: u32| (f64::from(index) + 0.5) / f64::from(STEPS);
        let mut expected = Vec::new();
        for row in 0..4_u8 {
            let [top, bottom] = [row, row + 1].map(|edge| (PI * f64::from(edge) / 4.0).cos());
            for column in 0..5_u8 {
                let sum: f64 = (0..STEPS * STEPS)
                    .map(|step| {
                        filtered(
                            f64::from(column) + place(step % STEPS),
                            f64::from(row) + place(step / STEPS),
                        )
                    })
                    .sum();
                expected.push(sum * (top - bottom));
            }
        }
        let total: f64 = expected.iter().sum();

        let mut distribution = Distribution::default();
        assert_eq!(distribution.add([5, 4], &texels), 0);
        assert_eq!(distribution.add([5, 4], &texels), 4);
        let Distribution { rows, columns } = distribution;
        assert_eq!(rows.len(), 2 * HEIGHT);
        assert_eq!(columns.len(), 2 * HEIGHT * WIDTH);
        assert_eq!(rows[..HEIGHT], rows[HEIGHT..]);
        let rows = shares(&rows[..HEIGHT]);
        for (row, line) in columns.chunks(WIDTH).take(HEIGHT).enumerate() {
            for (column, share) in shares(line).into_iter().enumerate() {
                let unit = f64::from(TOTAL);
                let found = f64::from(rows[row]) / unit * f64::from(share) / unit;
                let expected = expected[WIDTH * row + column] / total;
                assert!(
                    (found - expected).abs() < 1.0e-3 * expected,
                    "{row}, {column}: {found} for {expected}"
                );
            }
        }
    }
}
