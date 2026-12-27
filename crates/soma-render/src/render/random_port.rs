use super::SampleId;

const SETS_OF_A_DEPTH: u32 = 3;

pub(super) const SOBOL_DIRECTIONS: [[u32; 4]; 32] = [
    [0x0000_0001, 0x0000_0001, 0x0000_0001, 0x0000_0001],
    [0x0000_0002, 0x0000_0003, 0x0000_0003, 0x0000_0003],
    [0x0000_0004, 0x0000_0005, 0x0000_0006, 0x0000_0004],
    [0x0000_0008, 0x0000_000f, 0x0000_0009, 0x0000_000a],
    [0x0000_0010, 0x0000_0011, 0x0000_0017, 0x0000_001f],
    [0x0000_0020, 0x0000_0033, 0x0000_003a, 0x0000_002e],
    [0x0000_0040, 0x0000_0055, 0x0000_0071, 0x0000_0045],
    [0x0000_0080, 0x0000_00ff, 0x0000_00a3, 0x0000_00c9],
    [0x0000_0100, 0x0000_0101, 0x0000_0116, 0x0000_011b],
    [0x0000_0200, 0x0000_0303, 0x0000_0339, 0x0000_02a4],
    [0x0000_0400, 0x0000_0505, 0x0000_0677, 0x0000_079a],
    [0x0000_0800, 0x0000_0f0f, 0x0000_09aa, 0x0000_0b67],
    [0x0000_1000, 0x0000_1111, 0x0000_1601, 0x0000_101e],
    [0x0000_2000, 0x0000_3333, 0x0000_3903, 0x0000_302d],
    [0x0000_4000, 0x0000_5555, 0x0000_7706, 0x0000_4041],
    [0x0000_8000, 0x0000_ffff, 0x0000_aa09, 0x0000_a0c3],
    [0x0001_0000, 0x0001_0001, 0x0001_0117, 0x0001_f104],
    [0x0002_0000, 0x0003_0003, 0x0003_033a, 0x0002_e28a],
    [0x0004_0000, 0x0005_0005, 0x0006_0671, 0x0004_57df],
    [0x0008_0000, 0x000f_000f, 0x0009_09a3, 0x000c_9bae],
    [0x0010_0000, 0x0011_0011, 0x0017_1616, 0x0011_a105],
    [0x0020_0000, 0x0033_0033, 0x003a_3939, 0x002a_7289],
    [0x0040_0000, 0x0055_0055, 0x0071_7777, 0x0079_e7db],
    [0x0080_0000, 0x00ff_00ff, 0x00a3_aaaa, 0x00b6_dba4],
    [0x0100_0000, 0x0101_0101, 0x0117_0001, 0x0100_011a],
    [0x0200_0000, 0x0303_0303, 0x033a_0003, 0x0300_02a7],
    [0x0400_0000, 0x0505_0505, 0x0671_0006, 0x0400_079e],
    [0x0800_0000, 0x0f0f_0f0f, 0x09a3_0009, 0x0a00_0b6d],
    [0x1000_0000, 0x1111_1111, 0x1616_0017, 0x1f00_1001],
    [0x2000_0000, 0x3333_3333, 0x3939_003a, 0x2e00_3003],
    [0x4000_0000, 0x5555_5555, 0x7777_0071, 0x4500_4004],
    [0x8000_0000, 0xffff_ffff, 0xaaaa_00a3, 0xc900_a00a],
];

#[derive(Clone, Copy, Debug)]
pub(super) enum RandomSet {
    Camera,
    Direction,
    Light,
    Roulette,
}

impl RandomSet {
    pub(super) fn number(self, depth: u32) -> u32 {
        let first = match self {
            Self::Camera => 0,
            Self::Direction => 1,
            Self::Light => 2,
            Self::Roulette => 3,
        };
        SETS_OF_A_DEPTH * depth + first
    }
}

pub(super) fn random_bits(pixel: u32, sample: SampleId, set: RandomSet, depth: u32) -> [u32; 4] {
    let number = set.number(depth);
    let seeds = mixed_seeds([pixel, number, sample.seed, 2 * sample.sequence]);
    let [order_seed, ..] = mixed_seeds([pixel, number, sample.seed, 2 * sample.sequence + 1]);
    let index = scramble_reversed(sample.index.reverse_bits(), order_seed);
    let point = reversed_sobol_point(index);
    std::array::from_fn(|axis| scramble_reversed(point[axis], seeds[axis]).reverse_bits())
}

pub(super) fn choose_index(count: u32, random: u32) -> [u32; 2] {
    let carry = ((random & 0xffff) * count) >> 16;
    let index = ((random >> 16) * count + carry) >> 16;
    [index, random.wrapping_mul(count)]
}

pub(super) fn unit_number(bits: u32) -> f64 {
    f64::from(bits >> 8) / 16_777_216.0
}

fn pcg4d(value: [u32; 4]) -> [u32; 4] {
    let mix = |[mut x, mut y, mut z, mut w]: [u32; 4]| {
        x = x.wrapping_add(y.wrapping_mul(w));
        y = y.wrapping_add(z.wrapping_mul(x));
        z = z.wrapping_add(x.wrapping_mul(y));
        w = w.wrapping_add(y.wrapping_mul(z));
        [x, y, z, w]
    };
    let value = value.map(|it| it.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    mix(mix(value).map(|it| it ^ (it >> 16)))
}

pub(super) fn mixed_seeds(value: [u32; 4]) -> [u32; 4] {
    pcg4d(value).map(|seed| seed ^ (seed >> 16))
}

fn scramble_reversed(mut reversed: u32, seed: u32) -> u32 {
    reversed ^= reversed.wrapping_mul(0x3d20_adea);
    reversed = reversed.wrapping_add(seed);
    reversed = reversed.wrapping_mul((seed >> 16) | 1);
    reversed ^= reversed.wrapping_mul(0x0552_6c56);
    reversed ^ reversed.wrapping_mul(0x53a2_2864)
}

fn reversed_sobol_point(reversed_index: u32) -> [u32; 4] {
    let mut point = [0; 4];
    for (place, directions) in SOBOL_DIRECTIONS.iter().enumerate() {
        if (reversed_index << place) >> 31 == 1 {
            for (value, direction) in point.iter_mut().zip(directions) {
                *value ^= direction;
            }
        }
    }
    point
}
